"""Synthetic data only. Run with python -B docs/measure/test_mentions.py."""
import csv
import tempfile
import unittest
from pathlib import Path

import mentions as m


def row(key=r"HKCU\Software\Vendor\Product\Part", view="64", group="program"):
    return ["mention", group, "data", view, key, "Name", "", "false", "false", "C:\\Тест, проба", "yes", "true"]


def write(path, table, encoding="utf-8-sig"):
    with path.open("w", encoding=encoding, newline="") as out:
        csv.writer(out).writerows(table)


def sample(path, data, number=1, encoding="utf-8-sig", **changes):
    meta = dict.fromkeys(m.PARTIAL, 0)
    meta.update(review=1, opId=f"op-{number}", planMs=99, keys=1000, rows=len(data), ms=100,
                denied=5, tooLong=0, formsDropped=0)
    meta.update(changes)
    stats = [["meta", "", "", "", k, v, "", "", "", "", "", ""] for k, v in meta.items()]
    write(path, [m.FIELDS, *data, *stats], encoding)


def prep(path, **args):
    fields = dict(phase="2", machine="pc1", program="app", installer="nsis", suite=False, rules="v1")
    return m.prepare(path, **(fields | args))


def label(path, codes):
    sheet = m.read_csv(m.worksheet(path))
    for cells, code in zip(sheet[3:], codes):
        cells[0] = code
    write(m.worksheet(path), sheet)


def series(count=15):
    trials = []
    for i in range(count):
        info = dict(program=f"app{i}", machine=f"host{i % 2}" if i < 10 else "other", phase="2" if i < 10 else "3",
                    suite="yes" if i in (0, 10) else "no", installer=m.INSTALLERS[i % 5], rules="v1", opId=f"op-{i}")
        rows = [(dict(zip(m.FIELDS, row(r"HKCU\Software\Vendor" + f"\\Key{k}"))), "O") for k in range(3)]
        trials.append((info, dict(ms="2000", denied="5"), rows))
    return trials


class Worksheets(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.path = self.folder / "app.csv"

    def test_round_trip_unicode_and_formula_guard(self):
        data = row()
        data[5] = "\u202e  =1"
        sample(self.path, [data], encoding="utf-16")
        before = self.path.read_bytes()
        self.assertEqual(prep(self.path), 1)
        with self.assertRaises(FileExistsError):
            prep(self.path)
        self.assertEqual(before, self.path.read_bytes())
        cells = m.read_csv(m.worksheet(self.path))[-1]
        self.assertEqual(cells[6], "'  =1")
        self.assertEqual(cells[10], "C:\\Тест, проба")
        label(self.path, "o")
        self.assertEqual(m.read_trial(self.path)[2][0][1], "O")
        self.assertTrue(m.check(self.folder)[1])

    def test_preview_history_truncation_and_missing_counters(self):
        for bad in [{"review": 0}, {"planMs": 0}, {"opId": ""}, {"rows": 2}, {"keys": 0},
                    *({k: 1} for k in m.PARTIAL)]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                sample(self.path, [row()], **bad)
                prep(self.path)
        sample(self.path, [row()])
        write(self.path, m.read_csv(self.path)[:-1])
        with self.assertRaises(ValueError):
            prep(self.path)
        self.assertFalse(m.worksheet(self.path).exists())

    def test_missing_unknown_or_changed_labels_and_wrong_operation(self):
        sample(self.path, [row(), row(view="32")])
        prep(self.path)
        for codes in ("O", "O?", ["O", "OO"]):
            label(self.path, codes)
            with self.assertRaises(ValueError):
                m.read_trial(self.path)
        label(self.path, "OS")
        good = m.read_csv(m.worksheet(self.path))
        for bad in (good[:-1], [*good[:3], good[4], good[3]]):
            write(m.worksheet(self.path), bad)
            with self.assertRaises(ValueError):
                m.read_trial(self.path)
        write(m.worksheet(self.path), good)
        sample(self.path, [row(), row(view="32")], number=2)
        with self.assertRaisesRegex(ValueError, "operation"):
            m.read_trial(self.path)

    def test_no_hits_no_units_and_no_unpaired_files(self):
        sample(self.path, [])
        with self.assertRaisesRegex(ValueError, "missing"):
            m.check(self.folder)
        self.assertEqual(prep(self.path), 0)
        lines, missed = m.check(self.folder)
        self.assertIn("0 units", lines[2])
        self.assertTrue(missed)
        self.path.unlink()
        with self.assertRaisesRegex(ValueError, "missing"):
            m.check(self.folder)

    def test_counting_uses_program_hive_view_and_three_components(self):
        rows = [row(), row(r"HKCU\SOFTWARE\vendor\Product\Other"), row(view="32"),
                row(r"HKLM\Software\Vendor\Product\Other"), row(group="other"), row(group="windows")]
        sample(self.path, rows)
        prep(self.path)
        label(self.path, "OUOSFF")
        worst, programs = m.unit_counts([m.read_trial(self.path)] * 2)
        self.assertEqual(worst, {"O": 1, "U": 1, "S": 1})
        self.assertEqual(programs, {"app": 3})

    def test_check_paired_exports(self):
        for i, (info, _, rows) in enumerate(series()):
            path = self.folder / f"{i}.csv"
            sample(path, [list(r.values()) for r, _ in rows], i)
            prep(path, suite=info["suite"] == "yes", **{k: info[k] for k in ("program", "machine", "installer", "phase", "rules")})
            label(path, "OOO")
        self.assertFalse(m.check(self.folder)[1])


class Counts(unittest.TestCase):
    def test_wilson_uses_the_two_sided_95_percent_bound(self):
        self.assertEqual(m.wilson(0, 0), 0)
        self.assertAlmostEqual(m.wilson(5, 10), 0.23659309)
        self.assertLess(m.wilson(34, 34), .90)
        self.assertGreater(m.wilson(35, 35), .90)

    def test_op_reuse_holdout_leak_and_changed_rules(self):
        for change in (dict(opId="op-0"), dict(machine="host0"), dict(rules="v2")):
            trials = series()
            trials[-1][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                m.assess(trials)

    def test_rules_from_calibration_are_not_pooled(self):
        trials = series()
        for info, _, _ in trials[:10]:
            info["rules"] = "old"
        lines, missed = m.assess(trials)
        self.assertIn("5 trials, 5 programs, 15 units", lines[2])
        self.assertTrue(any("Wilson" in problem for problem in missed))

    def test_required_samples_and_median(self):
        self.assertFalse(m.assess(series())[1])
        self.assertTrue(m.assess(series(14))[1])
        trials = series()
        trials[10][0]["suite"] = "no"
        self.assertTrue(any("suite" in s for s in m.assess(trials)[1]))
        for _, meta, _ in trials[:8]:
            meta["ms"] = "2001"
        self.assertTrue(any("median" in s for s in m.assess(trials)[1]))

    def test_owner_checks_and_the_program_group_have_different_counts(self):
        trials = series()
        trials[-1][2].append((dict(zip(m.FIELDS, row(group="installer"))), "L"))
        lines, missed = m.assess(trials)
        self.assertIn("1 F/L/U rows", lines[1])
        self.assertIn("L=0", lines[1])
        self.assertFalse(any("F or L" in reason for reason in missed))
        trials[0][2].append((dict(zip(m.FIELDS, row())), "U"))
        self.assertTrue(any("calibration" in reason for reason in m.assess(trials)[1]))

    def test_exact_concentration_boundary_and_wrong_records(self):
        trials = series()
        for i in range(1, 3):
            trials[i][0]["program"] = "app0"
            for r, _ in trials[i][2]:
                r["key"] += str(i)
        self.assertFalse(m.assess(trials)[1])  # 9 of 45
        trials[0][2].append((dict(zip(m.FIELDS, row(r"HKCU\Extra"))), "O"))
        self.assertTrue(any("20%" in s for s in m.assess(trials)[1]))
        for label in "FLU":
            trials = series()
            rows = trials[-1][2]
            rows.append((rows[0][0], label))
            lines, missed = m.assess(trials)
            self.assertIn(f"{label}=1", lines[3])
            self.assertTrue(any("Wilson" in problem for problem in missed))
            self.assertEqual(any("F or L" in problem for problem in missed), label in "FL")


if __name__ == "__main__":
    unittest.main()
