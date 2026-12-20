//! End-to-end evidence for two disposable NTFS images in a checked Windows Sandbox guest.
//! The caller has already checked the token, read-only lab marker, release build and RedirectionGuard.
use std::{fs, path::Path};
use serde_json::{Value, json};
use uni_core::{Error, Result, elevation, env::Env, model::*, ops, paths, store, volume};
use ops::restore_check::{Reason, State};

fn require(value: bool, why: &str) -> Result<()> {
    if !value { return Err(Error(why.into())); }
    Ok(())
}

fn inspect(env: &Env, op: &Operation) -> Result<(State, Reason)> {
    let i = &op.items[0];
    let choice = SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms };
    let other = store::Other { env: None, protected: !env.protected };
    let check = ops::restore_check::routed(env, &other, &op.id, env.protected, &[choice], false)?;
    let row = check.rows.first().ok_or_else(|| Error("empty recovery check".into()))?;
    Ok((row.state, row.reason))
}

// An isolated journal drive with the same store boundary as the real one. Only the guest-created,
// 256 MiB sibling VHD may hold the temporary reservation. Never pressure the OS or a mapped drive.
fn full_journal(env: &Env, spare: &Path, scanned: &Operation, candidate: &Candidate) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let Target::Path { path: original, .. } = &candidate.target else { return Err(Error("missing fixture path".into())); };
    let expected = paths::file_id(original)?;
    let spare_id = paths::file_id(spare)?;
    require(paths::local_ntfs_at(spare) && spare_id.volume != expected.volume && spare_id.volume != paths::file_id(&env.data_dir)?.volume,
        "journal image is not independent")?;
    let root: Vec<u16> = spare.as_os_str().encode_wide().chain(Some(0)).collect();
    let space = || -> Result<u64> {
        let (mut capacity, mut free) = (0, 0);
        // SAFETY: NUL-terminated drive root, live output integers.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut capacity), Some(&mut free))?; }
        require((200 << 20..=256 << 20).contains(&capacity) && free <= capacity, "unexpected size of journal image")?;
        Ok(free)
    };
    space()?;
    let sid = elevation::user_sid()?;
    let dir = spare.join(if env.protected { "FullProtected" } else { "FullUser" });
    let acl = if env.protected { store::user_sddl(&sid) }
        else { format!("O:{sid}D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})") };
    store::check_parent(&store::sd_report(spare)?)?;
    store::create_secured(&dir, &acl)?;
    if env.protected { store::check_dir(&dir, Some(&sid))?; }
    let mut scratch = env.clone();
    scratch.folders.protected_trees.push(dir.clone());
    scratch.data_dir = dir;
    ops::save(&scratch, scanned)?;
    let plan = scanned.plan.as_ref().ok_or_else(|| Error("missing pressure plan".into()))?;
    let file = fs::File::create_new(scratch.data_dir.join("reservation"))?;
    require(paths::file_id(&scratch.data_dir)?.volume == spare_id.volume, "journal drive changed")?;
    let mut size = 0u64;
    for block in [1 << 20, 65536, 4096] {
        let want = size + space()? / block * block;
        if want > size && want <= 256 << 20 {
            match file.set_len(want) {
                Ok(()) => size = want,
                Err(e) if matches!(e.raw_os_error(), Some(39 | 112)) => {
                    let smaller = want.saturating_sub(block);
                    if smaller > size && file.set_len(smaller).is_ok() { size = smaller; }
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
    let left = space()?;
    let refused = ops::apply_seen(&scratch, &scanned.id, plan.created_ms, std::slice::from_ref(&candidate.id));
    file.set_len(0)?;
    let why = refused.err().map(|e| e.0);
    require(why.as_deref() == Some(volume::NO_SPACE), &format!("full journal not refused: {why:?} free={left}"))?;
    require(paths::file_id(original)? == expected && ops::load(&scratch, &scanned.id)?.items.is_empty(), "moved despite disk full")?;
    Ok(())
}

// Deliberately invalidate the disposable guest fixture and check the product's actual readers and writers.
// All temporary names are in the private image. Nothing follows or recursively removes the test junction.
fn challenge(env: &Env, op: &Operation, vault: &Path, folder: &Path) -> Result<()> {
    let sid = elevation::user_sid()?;
    let held = folder.join("held");
    let refuses = || -> Result<()> {
        let state = inspect(env, op)?;
        require(state == (State::Unavailable, Reason::VolumeUnsafe)
            && ops::restore(env, &op.id).is_err() && ops::purge(env, &op.id).is_err(),
            &format!("unsafe root not refused: {state:?}"))?;
        require(serde_json::to_value(op)? == serde_json::to_value(ops::load(env, &op.id)?)?, "unsafe root changed journal")
    };
    fs::rename(vault, &held)?;
    store::create_secured(vault, &format!("O:{sid}D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})(A;;FR;;;AU)"))?;
    refuses()?;
    fs::remove_dir(vault)?;
    paths::make_mount_point(vault, &held)?;
    refuses()?;
    fs::remove_dir(vault)?;
    fs::rename(&held, vault)?;
    let mut invalid = op.clone();
    invalid.items.push(invalid.items[0].clone());
    ops::save(env, &invalid)?;
    require(ops::load(env, &op.id).is_err() && ops::purge(env, &op.id).is_err() && ops::restore(env, &op.id).is_err(),
        "duplicate slot accepted")?;
    ops::save(env, op)?;
    require(inspect(env, op)? == (State::Ready, Reason::Clear), "slot did not survive root challenges")?;
    if !env.protected {
        let system = folder.parent().unwrap().join(format!("Uniinstaller-Quarantine-P-{sid}"));
        require(fs::File::create_new(system.join("test-denied")).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied),
            "medium user could add to the protected vault")?;
    }
    Ok(())
}

fn seed(env: &Env, folder: &Path, name: &str, vault: &Path, spare: &Path) -> Result<Operation> {
    let sid = elevation::user_sid()?;
    store::create_secured(folder, &format!("O:{sid}D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"))?;
    let logs = folder.join("logs");
    fs::create_dir(&logs)?;
    fs::write(logs.join("sample.txt"), name)?;
    fs::write(folder.join("fixture.exe"), b"guest fixture; never run")?;
    let original = paths::file_id(&logs)?;
    require(paths::absent(vault), "vault present before scan")?;
    let started = ops::begin_forced(env, folder, name, None, None)?;
    let scanned = ops::scan_leftovers(env, &started.id)?;
    let plan = scanned.plan.as_ref().ok_or_else(|| Error("no plan".into()))?;
    let candidate = plan.candidates.iter().find(|c| matches!(&c.target,
        Target::Path { path, kind: PathKind::Dir } if paths::norm(path) == paths::norm(&logs)))
        .ok_or_else(|| Error(format!("missing logs candidate: {:?}", plan.candidates.iter().map(|c| &c.target).collect::<Vec<_>>())))?;
    if candidate.volume.is_none() || candidate.no_copy || !candidate.blocks.is_empty() {
        return Err(Error(format!("no safe secondary route: {candidate:?}")));
    }
    require(paths::absent(vault), "scan created the vault")?;
    full_journal(env, spare, &scanned, candidate)?;
    require(paths::file_id(&logs)? == original && fs::read_to_string(logs.join("sample.txt"))? == name, "full journal lost data")?;
    let moved = ops::apply_seen(env, &started.id, plan.created_ms, std::slice::from_ref(&candidate.id))?;
    require(moved.items.len() == 1, "unexpected item count")?;
    let item = &moved.items[0];
    require(moved.schema == VOLUME_SCHEMA && item.status == ItemStatus::Removed && item.volume_backup.is_some()
        && item.no_copy.is_none() && item.quarantine.is_none() && item.payload_id == Some(original)
        && paths::absent(&logs), &format!("failed move: {item:?}"))?;
    let sd = store::sd_report(vault)?;
    if env.protected {
        store::check_store_dir(&sd, Some(&sid))?;
    } else {
        require(sd.owner == sid && sd.protected, "unprotected user vault")?;
    }
    let slots = fs::read_dir(vault)?.collect::<std::io::Result<Vec<_>>>()?;
    require(slots.len() == 1 && paths::file_id(&slots[0].path())? == original
        && fs::read_to_string(slots[0].path().join("sample.txt"))? == name, "wrong vault payload")?;
    require(inspect(env, &moved)? == (State::Ready, Reason::Clear), "backup not ready")?;
    challenge(env, &moved, vault, folder)?;
    // Reproduce the last durable manifest if the process disappeared just after the rename.
    let mut pending = moved;
    pending.items[0].status = ItemStatus::InProgress;
    ops::save(env, &pending)?;
    Ok(pending)
}

fn exercise(env: &Env, phase: &str, drive: &Path, marker: &str, spare: &Path) -> Result<Value> {
    let side = if env.protected { "P" } else { "U" };
    let name = format!("Fixture Volume {side}");
    let folder = drive.join(&name);
    let vault = drive.join(format!("Uniinstaller-Quarantine-{side}-{}", elevation::user_sid()?));
    let state = env.data_dir.join("guest-volume-id.txt");
    if matches!(phase, "seed" | "return") {
        let tag = drive.join(marker);
        // A read-only marker needs no DELETE access (unlike paths::is_plain_dir_at).
        require(paths::look_link(&tag) == paths::Look::Dir && paths::is_canonical(&tag)
            && paths::local_ntfs_at(drive), "missing volume marker")?;
    }
    if phase == "seed" {
        require(paths::absent(&state), "not a fresh guest store")?;
        let op = seed(env, &folder, &name, &vault, spare)?;
        fs::write(&state, &op.id)?;
        return Ok(json!({"moved": true, "fullStopped": true, "wrongAcl": true, "junction": true, "duplicate": true, "sameObject": true, "acl": true, "readOnlyScan": true, "protected": env.protected}));
    }
    let id = fs::read_to_string(state)?;
    let op = ops::load(env, &id)?;
    require(op.items.len() == 1 && op.items[0].volume_backup.is_some() && op.backup_deleted.is_none(), "backup not retained")?;
    if phase == "return" {
        require(inspect(env, &op)? == (State::Ready, Reason::Clear), "not ready on reconnect")?;
        require(op.items[0].status == ItemStatus::InProgress, "lost interrupted move")?;
        let mut back = ops::restore(env, &id)?;
        require(back.items[0].status == ItemStatus::Removed, "unconfirmed move not recovered")?;
        let logs = folder.join("logs");
        require(back.items[0].restore == Some(RestoreStatus::Restored)
            && Some(paths::file_id(&logs)?) == op.items[0].payload_id
            && fs::read_to_string(logs.join("sample.txt"))? == name && fs::read_dir(&vault)?.next().is_none(), "restore changed the tree")?;
        // Replay the restore intent without its final result, then quarantine another file and purge only that slot.
        back.items[0].restore = None;
        ops::save(env, &back)?;
        let settled = ops::restore(env, &id)?;
        require(settled.items[0].restore_detail.as_deref() == Some(ops::RESTORE_RECOVERED), "restore replay not settled")?;
        let plan = settled.plan.as_ref().unwrap();
        let file = folder.join("fixture.exe");
        let row = plan.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if paths::norm(path) == paths::norm(&file)))
            .ok_or_else(|| Error("no second selection".into()))?;
        let fresh = ops::apply_seen(env, &id, plan.created_ms, std::slice::from_ref(&row.id))?;
        require(fresh.items.len() == 2 && fresh.items[1].volume_backup.is_some() && paths::absent(&file), "no second payload")?;
        let unrelated = vault.join("unrelated");
        fs::write(&unrelated, b"keep")?;
        let retired = ops::purge(env, &id)?;
        require(retired.backup_deleted.is_some() && !ops::has_backup(&retired)
            && fs::read_dir(&vault)?.count() == 1 && fs::read(&unrelated)? == b"keep"
            && Some(paths::file_id(&logs)?) == op.items[0].payload_id, "purge touched unrelated or restored data")?;
        return Ok(json!({"restored": true, "sameObject": true, "retired": true, "replayed": true, "protected": env.protected}));
    }
    let (why, error) = if phase == "offline" { (Reason::VolumeOffline, volume::OFFLINE) } else { (Reason::VolumeChanged, volume::DIFFERENT) };
    let result = inspect(env, &op)?;
    require(result == (State::Unavailable, why), &format!("unexpected check: {result:?}"))?;
    require(ops::restore(env, &id).is_err_and(|e| e.0 == error), "restore did not stop")?;
    require(ops::purge(env, &id).is_err_and(|e| e.0 == error), "purge did not stop")?;
    require(serde_json::to_value(&op)? == serde_json::to_value(ops::load(env, &id)?)?, "disconnected journal changed")?;
    Ok(json!({"refused": true, "retained": true, "reason": error, "protected": env.protected}))
}

pub(super) fn run(env: &Env, args: &[String]) -> Result<Value> {
    let child = args.len() == 7 && args[6] == "user";
    require((args.len() == 6 || child) && child != env.protected && env.protected == elevation::is_elevated(), "wrong volume fixture token")?;
    let (phase, letter, marker, other, tag) = (&args[1], &args[2], &args[3], &args[4], &args[5]);
    let valid_letter = |x: &str| x.len() == 1 && matches!(x.as_bytes()[0], b'D'..=b'Z');
    let valid_tag = |x: &str| x.len() == 15 && x.starts_with("uni") && x[3..].bytes().all(|b| b.is_ascii_hexdigit());
    require(matches!(phase.as_str(), "seed" | "offline" | "swap" | "return")
        && valid_letter(letter) && valid_letter(other) && other != letter && marker != tag && valid_tag(marker) && valid_tag(tag),
        "invalid guest volume arguments")?;
    let spare = std::path::PathBuf::from(format!("{other}:\\"));
    if phase == "seed" {
        let marker = spare.join(tag);
        require(paths::look_link(&marker) == paths::Look::Dir && paths::is_canonical(&marker), "not the spare image")?;
    }
    let base = Env::system()?.data_dir;
    let report = base.join(format!("volume-{phase}.json"));
    let drive = format!("{letter}:\\");
    if child {
        fs::create_dir_all(&base)?;
        let result = exercise(env, phase, Path::new(&drive), marker, &spare);
        let value = result.as_ref().map_or_else(|e| json!({"error": e.0}), Clone::clone);
        fs::write(report, serde_json::to_vec(&value)?)?;
        return result;
    }
    let admin = exercise(env, phase, Path::new(&drive), marker, &spare)?;
    let mut argv = args.to_vec();
    argv.push("user".into());
    require(paths::absent(&report), "stale medium result")?;
    let (_, exit, token) = super::spawn_medium(&std::env::current_exe()?, &argv, true, true, true).map_err(Error)?;
    let user: Value = serde_json::from_slice(&fs::read(report).map_err(|e| Error(format!("medium result: {e}; {exit:?}; {token}")))?)?;
    require(exit == Some(0) && token["elevated"] == false && token["integrity"] == 8192,
        &format!("medium run: {exit:?} {token} {user}"))?;
    Ok(json!({"phase": phase, "admin": admin, "user": user, "token": token}))
}
