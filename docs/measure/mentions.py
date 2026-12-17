"""Local-only worksheets and counts for docs/mentions.md. No registry or product calls."""
import argparse
import csv
import hashlib
import io
import math
import re
import statistics
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

FIELDS = "kind group where view key value owner list binary text offered ticked".split()
TRIAL = "phase machine program installer suite rules opId planMs".split()
BLIND_FIELDS = "where view key value owner list binary text".split()
INSTALLERS = ("nsis", "inno", "msi", "electron", "steam", "other")
LABELS = "OSWHULF"
PARTIAL = ("cut", "deadline", "notRun", "error", "dropped", "userSkipped", "tooDeep", "formsCut")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read_csv(path):
    return decode_csv(path.read_bytes())


def decode_csv(data):
    encoding = "utf-16" if data.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
    return list(csv.reader(io.StringIO(data.decode(encoding), newline=""), strict=True))


def export(path):
    data = path.read_bytes()
    table = decode_csv(data)
    require(table and table[0] == FIELDS, "expected a registry report with the current CSV header")
    meta, rows = {}, []
    for line, cells in enumerate(table[1:], 2):
        require(len(cells) == len(FIELDS), f"wrong column count on line {line}")
        row = dict(zip(FIELDS, cells))
        if row["kind"] == "meta":
            key = row["key"]
            require(key and key not in meta and not any(cells[1:4] + cells[6:]), f"bad metadata on line {line}")
            meta[key] = row["value"]
            continue
        require(not meta and row["kind"] == "mention", f"unexpected row on line {line}")
        require(row["group"] in ("program", "windows", "installer", "other")
                and row["where"] in ("keyName", "valueName", "data")
                and row["view"] in ("32", "64") and re.match(r"^HK(CU|LM)\\.", row["key"])
                and all(row[b] in ("true", "false") for b in ("list", "binary", "ticked")),
                f"bad registry row on line {line}")
        rows.append(cells)
    require(meta.get("review") == "1", "expected a real, current pre-apply review from the updated window or CLI")
    require(re.fullmatch(r"op-[0-9]{1,20}", meta.get("opId", "")), "invalid operation id")
    for field in ("planMs", "rows", "keys", "ms", "denied", "tooLong", "formsDropped", *PARTIAL):
        require(re.fullmatch(r"[0-9]{1,20}", meta.get(field, "")), f"missing or invalid {field}")
    require(int(meta["rows"]) == len(rows) and int(meta["planMs"]) and int(meta["keys"]), "incomplete export")
    for field in PARTIAL:
        require(int(meta[field]) == 0, f"partial or failed walk ({field})")
    return meta, rows, "sha256-" + hashlib.sha256(data).hexdigest()


def display(cell):
    # A CSV supplied from another machine is untrusted even if the application originally escaped it.
    clean = "".join(c for c in cell if unicodedata.category(c) not in ("Cc", "Cf"))
    return "'" + clean if clean.lstrip().startswith(("=", "+", "-", "@")) else clean


def worksheet(source):
    return source.with_suffix(".labels.csv")


def trial_info(values, meta):
    require(len(values) == len(TRIAL), "invalid trial header")
    info = dict(zip(TRIAL, values))
    require(info["opId"] == meta["opId"] and info["planMs"] == meta["planMs"], "wrong operation or plan")
    require(info["phase"] in ("2", "3") and info["suite"] in ("yes", "no")
            and info["installer"] in INSTALLERS, "invalid phase, installer or suite flag")
    for field in ("machine", "program", "rules"):
        require(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,79}", info[field]), f"use a short alias for {field}")
        info[field] = info[field].lower()
    return info


def sheet_cells(row, index, blind):
    if not blind:
        return list(map(display, row))
    values = dict(zip(FIELDS, row))
    return [str(index), *(display(values[f]) for f in BLIND_FIELDS)]


def prepare(source, phase, machine, program, installer, suite, rules, blind=False):
    require(source.suffix.lower() == ".csv" and not source.name.lower().endswith(".labels.csv"), "expected a raw .csv file")
    meta, rows, digest = export(source)
    values = [phase, machine, program, installer, "yes" if suite else "no", rules, meta["opId"], meta["planMs"]]
    trial_info(values, meta)
    with worksheet(source).open("x", encoding="utf-8-sig", newline="") as out:
        writer = csv.writer(out, quoting=csv.QUOTE_ALL)
        if blind:
            writer.writerows([[*TRIAL, "sourceHash"], [*values, digest], ["label", "row", *BLIND_FIELDS]])
        else:
            writer.writerows([TRIAL, values, ["label", *FIELDS]])
        for i, row in enumerate(rows, 1):
            writer.writerow(["", *sheet_cells(row, i, blind)])
    return len(rows)


def read_trial(source, *, allow_pending=False):
    meta, rows, digest = export(source)
    sheet = read_csv(worksheet(source))
    require(len(sheet) == len(rows) + 3, "worksheet headers or row count changed")
    blind = sheet[0] == [*TRIAL, "sourceHash"]
    if blind:
        require(sheet[2] == ["label", "row", *BLIND_FIELDS], "worksheet headers changed")
        require(sheet[1][-1:] == [digest], "original export changed or wrong worksheet")
        info = trial_info(sheet[1][:-1], meta)
    else:
        require(sheet[0] == TRIAL and sheet[2] == ["label", *FIELDS], "worksheet headers changed")
        info = trial_info(sheet[1], meta)
    labelled = []
    for line, (cells, raw) in enumerate(zip(sheet[3:], rows), 4):
        require(cells[1:] == sheet_cells(raw, line - 3, blind), f"edited or reordered data on line {line}")
        label = cells[0].strip().upper()
        if label or not allow_pending:
            require(len(label) == 1 and label in LABELS, f"expected one of {LABELS} on line {line}")
        labelled.append((dict(zip(FIELDS, raw)), label))
    return info, meta, labelled


def wilson(own, total):
    if not total:
        return 0.0
    z = statistics.NormalDist().inv_cdf(0.975)
    p = own / total
    return (p + z*z/(2*total) - z*math.sqrt((p*(1-p) + z*z/(4*total))/total)) / (1 + z*z/total)


def unit_counts(trials):
    units = defaultdict(set)
    for info, _, rows in trials:
        for row, label in rows:
            if row["group"] == "program":
                # Same key as the window. Hive plus the first three path components, separately per view.
                top = tuple(row["key"].casefold().split("\\", 4)[:4])
                units[info["program"], row["view"], top].add(label)
    worst = Counter(max(labels, key=LABELS.index) for labels in units.values())
    programs = Counter(program for program, _, _ in units)
    return worst, programs


def assess(trials):
    require(trials, "no trials")
    require(len({t[0]["opId"] for t in trials}) == len(trials), "repeated operation (including a rescan)")
    calibration = [t for t in trials if t[0]["phase"] == "2"]
    held = [t for t in trials if t[0]["phase"] == "3"]
    machines = {t[0]["machine"] for t in calibration}
    unseen = {t[0]["machine"] for t in held}
    require(not machines & unseen, "held-out machine was used in phase 2")
    frozen = {t[0]["rules"] for t in held}
    require(len(frozen) <= 1, "phase 3 mixes rule versions")
    # Keep earlier calibration trials in the coverage log. Never pool old rules into a frozen estimate.
    current = frozen or {t[0]["rules"] for t in calibration}
    require(len(current) == 1, "choose one rule version for estimation or add the held-out trials")
    scored = [t for t in trials if t[0]["rules"] in current]
    worst, programs = unit_counts(scored)
    total = sum(worst.values())
    lower = wilson(worst["O"], total)
    largest = max(programs.values(), default=0)
    median = statistics.median(int(t[1]["ms"]) for t in scored)
    coverage = {t[0]["installer"] for t in calibration}
    bad = [sum(label in "FLU" for t in batch for _, label in t[2]) for batch in (calibration, held)]
    missed = []
    if len(calibration) < 10 or len(machines) < 2:
        missed.append("phase 2 needs 10 uninstalls across at least two machines")
    if len(coverage) < 2 or not any(t[0]["suite"] == "yes" for t in calibration):
        missed.append("phase 2 needs different installers and a suite")
    if len(unseen) != 1 or len(held) < 5 or not any(t[0]["suite"] == "yes" for t in held):
        missed.append("phase 3 needs 5 uninstalls including a suite on a separate machine")
    held_worst, _ = unit_counts(held)
    if held_worst["F"] or held_worst["L"]:
        missed.append("F or L in the held-out program units")
    if any(label in "FLU" for t in calibration if t[0]["rules"] in frozen for _, label in t[2]):
        missed.append("resolve calibration F/L/U cases before freezing these rules")
    if len(programs) < 10:
        missed.append("fewer than 10 programs with program-group units")
    if largest * 5 > total:
        missed.append("a program supplies over 20% of the units")
    if lower < .90:
        missed.append("Wilson lower bound below 0.90")
    if median > 2000:
        missed.append("median over 2000 ms")
    lines = [
        f"Phase 2: {len(calibration)} trials, {len(machines)} machines, {', '.join(sorted(coverage))}, {bad[0]} F/L/U rows to investigate",
        f"Phase 3: {len(held)} trials, {len(unseen)} machines, {bad[1]} F/L/U rows, {sum(held_worst.values())} program units "
        f"(F={held_worst['F']}, L={held_worst['L']})",
        f"Rules {next(iter(current))}: {len(scored)} trials, {len(programs)} programs, {total} units, largest contribution {largest}",
        "Worst label per program unit: " + " ".join(f"{label}={worst[label]}" for label in LABELS),
        f"Wilson 95% lower bound {lower:.6f}, median {median:g} ms, denied keys {sum(int(t[1]['denied']) for t in scored)}",
    ]
    for field in ("tooLong", "formsDropped"):
        count = sum(int(t[1].get(field, "0")) for t in scored)
        if count:
            lines.append(f"Inspect {field} in raw data: {count}")
    return lines, missed


def read_pairs(directory, *, allow_pending=False):
    require(directory.is_dir(), "expected a directory with exports and worksheets")
    files = [p for p in directory.iterdir() if p.suffix.lower() == ".csv"]
    sources = sorted(p for p in files if not p.name.lower().endswith(".labels.csv"))
    require(set(files) == set(sources) | {worksheet(p) for p in sources}, "missing export or worksheet")
    require(sources, "no trials")
    trials = []
    for path in sources:
        try:
            trials.append(read_trial(path, allow_pending=allow_pending))
        except (ValueError, csv.Error) as e:
            raise ValueError(f"{display(path.name)}: {e}") from e
    return trials


def check(directory):
    return assess(read_pairs(directory))


def line_ranges(lines):
    ranges = []
    for n in lines:
        if ranges and n == ranges[-1][1] + 1:
            ranges[-1][1] = n
        else:
            ranges.append([n, n])
    return ",".join(str(a) if a == b else f"{a}-{b}" for a, b in ranges)


def progress(directory):
    # Only aliases and worksheet line numbers. No addresses, contents or predictions in the output.
    messages, pending = [], False
    for info, _, rows in read_pairs(directory, allow_pending=True):
        lines = defaultdict(list)
        for n, (_, label) in enumerate(rows, 4):
            lines[label].append(n)
        count = len(rows) - len(lines[""])
        pending |= count != len(rows)
        parts = [f"phase {info['phase']} {info['machine']} {info['program']} {info['opId']} {count}/{len(rows)}"]
        for code in ("", "F", "L", "U"):
            if lines[code]:
                parts.append(f"{code or 'pending'} {line_ranges(lines[code])}")
        messages.append(" | ".join(parts))
    return messages, pending


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__)
    sub = cli.add_subparsers(dest="action", required=True)
    prep = sub.add_parser("prepare", help="create a .labels.csv beside the untouched window or CLI export")
    prep.add_argument("source", type=Path)
    prep.add_argument("--phase", required=True, choices=["2", "3"])
    for field in ("machine", "program", "rules"):
        prep.add_argument("--" + field, required=True, help="stable alias using letters, digits, dot, underscore or dash")
    prep.add_argument("--installer", choices=INSTALLERS, required=True)
    prep.add_argument("--suite", action="store_true")
    prep.add_argument("--blind", action="store_true", help="omit predicted groups and decisions, bind the original export")
    sub.add_parser("status", help="show pending and F/L/U worksheet line numbers").add_argument("directory", type=Path)
    sub.add_parser("check", help="count every export and its labels").add_argument("directory", type=Path)
    args = vars(cli.parse_args(argv))
    try:
        action = args.pop("action")
        if action == "prepare":
            n = prepare(**args)
            print(f"{worksheet(args['source'])}: label {n} rows using {LABELS}.")
            return 0
        if action == "status":
            lines, pending = progress(**args)
            print(*lines, sep="\n")
            print("Worksheet line numbers only. Run check for the measurement criteria.")
            return int(pending)
        lines, missed = check(**args)
        print(*lines, sep="\n")
        for reason in missed:
            print("OPEN:", reason)
        print("Owner review required. These counts never authorize removal.")
        return int(bool(missed))
    except (ValueError, OSError, csv.Error) as e:
        print(f"Invalid trial: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
