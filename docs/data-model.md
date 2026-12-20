# Data model

The data model section of the architecture (split from `docs/architecture.md` on 2026-12-16, which was past 33 KB). Crates, the pipeline, storage and statuses are in `docs/architecture.md`.

## Data model
Shortcuts round 3 (U1): `AppDetails.uninstaller_gone` (JSON `uninstallerGone`, skipped when None, display only: the uninstaller's file the core judged gone, docs/force.md),
`NativeRun.uninstaller_missing` (JSON `uninstallerMissing`, skipped when false, stored in the manifest: the operation never ran an uninstaller; set only by
`ops::begin_leftovers` before the first save, cleared from a client's run by `record_native`) and `OpSummary.uninstaller_missing` (History pill). Downgrade: an older build
reads such an operation as one whose uninstaller ran and exited with no code.
Rust sends codes (EvidenceCode, BlockCode, ItemStatus, OpStatus, Group); `ui/strings.js` maps them to Russian. Candidate ids are
`target_key(target)`: `path:<norm>`, `key:<hive><view>:<lower path>`, `value:<same>|<lower name>`, stable across rescans.
Schema 2 (stage 2) adds `Target::RegRevert { key, name, previous }` (ids `revert:<hive><view>:<lower path>|<lower name>`), `Group::Revert`,
`ItemStatus::Reverted`, `EvidenceCode::{TraceCreated, TraceModified}`, `Plan.trace` and `AppDetails.trace` (`TraceUse`, `serde(default)`), `AppDetails.pkg_non_removable` (JSON `pkgNonRemovable`, skipped when false, display only, not in any manifest: the warning for a package Windows most likely refuses to remove, docs/store-apps.md D3), and the
trace types `Print`, `Change`, `TraceChange`, `TraceJournal`, `TraceLink`, `TraceSummary`, `Distrust`. Schema-1 manifests (0.1.x) still load and restore
(a test keeps a real 0.1.1 manifest as a fixture); a manifest with a newer schema is refused. Downgrade: 0.1.x lists a schema-2 manifest that uses
the new variants as `Broken`. `Distrust::Altered` is additive; an older build lists an operation whose plan says `altered` as `Broken`.
`Candidate.needs_rights` (JSON `needsRights`, `serde(default, skip_serializing_if = Not::not)`, so plans of older builds read `false` and a plan without one is byte-identical) is set by `scan::make` for a path row (blocked ones too, unless `NonCanonicalPath` or `OtherVolume`) outside the user's profile that `paths::delete_denied` finds undeletable for the scanning process (docs/elevation.md). The helper's requests carry ids and picked paths only, never a `Candidate` or a `Plan`, so the field is not in a pipe type.
Look-alike removal (docs/lookalike-names.md, switched off) adds `Group::Lookalike` and `EvidenceCode::Lookalike`, appended last with no `serde(other)`, SCHEMA stays 2: an older build lists an operation that holds one `Broken` (no real-system plan has one while `OFFER` is false). `Plan.lookalikes` (docs/lookalike-names.md) is the same kind of additive report-only field (`serde(default, skip_serializing_if = "Vec::is_empty")`, its rule enum has `serde(other) Unknown`): older builds ignore it, other plans stay byte-identical. `Plan.saves` now also lists a non-Steam program's Documents places (docs/launchers.md).
Restart-time file deletions (docs/locked.md) add `NativeRun.pendingRenames` and `NativeRun.restartFinishes`, both skipped when empty or 0.
Integrated registry review in the seeded sandbox (docs/mentions.md) adds two optional fields without changing the schema.
`Plan.mention_ids` (JSON `mentionIds`) lists the extra candidate IDs. An empty array indicates the section ran.
`Plan.mentions_cut` (`mentionsCut`) carries an incomplete-search reason. Both fields are omitted when absent.
An Environment list edit uses `Group::Registry`, `Target::RegRevert` with the retained text as `previous`, the original
`Ident::Value` in the backup and `ItemStatus::Reverted`. Restore can merge later additions. Older builds can drop the
new fields and refuse these targets. Keep the matching version for recovery.

Launcher games (docs/launchers.md) add `Launch.launcher` (`LauncherGame`), `NativeRun.launcher_gone_ms` and `Plan.saves`, all `serde(default, skip_serializing_if)`: other programs' manifests stay byte-identical and `SCHEMA` stays 2. Downgrade: an older build ignores the fields and drops them at its next save; it then reads the emptied Steam key as `Present` ("still installed"), which fails closed.
`InstalledApp.hidden` (`HiddenReason`, `serde(default, skip_serializing_if = "Option::is_none")`) marks an entry Apps & Features hides; visible
programs serialize byte-identically, so there is no schema bump and 0.2.0 ignores the field. `HiddenReason::NoRemove` (appended, docs/hidden-programs.md): a non-zero `NoRemove` DWORD hides the entry like `SystemComponent`; an older build lists such an operation as `Broken`.
`InstalledApp.shared_component` (`serde(default, skip_serializing_if = "std::ops::Not::not")`, JSON `sharedComponent`, docs/hidden-programs.md) is the name-based "looks like a shared component" hint: absent when false, so manifests, batch records and `uni list|show --json` of other programs stay byte-identical; the shared-log export does not embed `InstalledApp`, its format is unchanged; an older build ignores the field.
`Operation.forced` (`Forced { picked, folder, search_names }`, `serde(default, skip_serializing_if = "Option::is_none")`) marks a forced removal; normal manifests stay
byte-identical, there is no schema bump and no new `OpStatus` (0.2.0 and the hidden-apps build ignore the field, list the operation as a normal one and can restore it).
Downgrade: 0.2.0 lists a forced operation as a normal one and can restore it, but a rescan there treats the folder as corroborated (the found uninstaller sits in it)
Provisioned packages (docs/provisioned.md): `PROVISION_SCHEMA = 4` (after `MANAGER_SCHEMA = 3`), synthetic app id `provision:<family>`, `Operation.provision: Option<Provision>` (`Provision`, `ProvOutcome`, `ProvFacts`; no SID or account name is stored, only a count and `nobody`/`unknown` flags), `PackageInfo.provisioned: Option<ProvisionedInfo>` and `HiddenReason::ProvisionedOnly` (appended); the transients `ProvisionFacts`, `CanReturn` and `ProvisionOptions`; `OpSummary.provision`. Downgrade: an older build refuses schema 4 and lists the operation as `Broken`, never saving over it; a real-system provision operation exists only in the protected store (an elevated GUI or the helper), so builds that never read that store never see one. Code: `ops/provision.rs` (the operation, statuses, reconcile, `provision.lock`), `msix/provisioned.rs` (the read side and the write side with the sandbox stand-in `Env.provisioned`), `ops::load_generic` (every non-provision flow refuses a provision operation with `PROV_OP`).
and preselects shortcuts and Run values; do not rescan forced operations in an older version.
`Operation.msi` (`MsiManifest`) and `EvidenceCode::MsiComponent`: docs/msi.md. `Operation.inno` (`InnoManifest { appId, paths }`, additive, no schema bump) and `EvidenceCode::InnoLog`: docs/inno.md (`inno.rs`; `scan_links` takes the manifest after the MSI one).
`Operation.backup_deleted` (`Option<u64>`, JSON `backupDeleted`) marks an operation whose backup was deleted (`ops::purge`, docs/backups.md) and `ItemRecord.size` (`Option<u64>`) is the scan size of a quarantined payload; both are additive (`serde(default, skip_serializing_if)`), no schema bump, older builds ignore them. `Operation.backup_bytes` is transient: the GUI sets it after loading, like `protected`, and it is never stored. `Operation.restore_point` (`Option<RestorePoint>`, JSON `restorePoint`: outcome, seq, atMs, askedMs, code, endCode, comCode, reused) records the Windows restore point asked for before the uninstall (docs/restore-point.md); additive like the two above, display only, an older build drops it when it next saves the manifest; `PointOutcome` has `#[serde(other)] Unknown` so a later outcome still loads.
`Operation.continue_after_reboot` (`Option<u64>`, `serde(default, skip_serializing_if = "Option::is_none")`, JSON `continueAfterReboot`): when the operation started waiting for a restart. `run_native`
sets it when the uninstaller asked for one (`PendingReboot` with no items); "Повторить после перезагрузки" sets it on an operation with a `Locked` or `AccessDenied` item. Normal manifests stay byte-identical, there is
no schema bump, older builds ignore it. The transient `Holder`, `HolderKind`, `HolderBlock`, `ItemHolders` and `Closed` are answers of `ops::lock_holders` and `ops::close_and_retry`; they are never stored (docs/locked.md).
`Plan.other_users` (`OtherProfile`, `OtherItem`, `ProfileAccess`; `serde(default, skip_serializing_if = "Vec::is_empty")`) holds other users' report-only findings and `Hive::Hku` (`HKEY_USERS`, read only) exists for them; no schema bump, older builds ignore the field (docs/profiles.md).
`Plan.references` (`References`, `Reference`, `Unchecked`, `RefKind` with `serde(other)`; `serde(default, skip_serializing_if = "Option::is_none")`) holds report-only references into the program's folder; no schema bump, older builds ignore the field (docs/references.md).
`Block.path` (`Option<PathBuf>`, `serde(default, skip_serializing_if = "Option::is_none")`) names the one file of a "still there" block (usage traces, firewall rules, handler commands) and `Verify.rescan_may_find` (`u32`, JSON `rescanMayFind`, skipped when 0) counts the rows an apply freed (`ops::rescan_may_find`, docs/handlers.md "Rescan hint"); both additive, no schema bump, older builds ignore them and old manifests stay byte-identical.
`Group::Handlers` (JSON `handlers`, appended last) holds the dangling `shell` keys of file types (`Target::RegKey`, `Ident::Key`, no new evidence code; docs/handlers.md). No schema bump; manifests without such a candidate stay byte-identical. Downgrade: an older build lists an operation whose plan holds a handler candidate as `Broken` (as for services); do not open, rescan or restore it there.
`Candidate.no_copy` (`bool`, JSON `noCopy`, absent when false) and `ItemRecord.no_copy` (`Option<NoCopy { id: FileId, tomb: Option<String> }>`, JSON `noCopy`) belong to legacy deletion without a copy on another local NTFS volume (docs/no-copy.md); both are additive (`serde(default, skip_serializing_if)`), no schema bump. An older build reads such an item as `Removed` with no backup, which is right. `tomb` is `~uni<n>` and is validated by pattern on every read (`ops::tomb_name_ok`). Details: `DELETED_NO_COPY`, `PARTLY_DELETED`, `NO_COPY_UNSEEN`, `NOT_LOCAL_NTFS`, `DATA_VOLUME_UNKNOWN`; the operation detail `NO_COPY_LEFT`.

`ItemRecord.unblocked_ms` (`Option<u64>`, JSON `unblockedMs`, absent when none) is the `created_ms` of the plan whose blocked row the user lifted for this item; it is set only when a lift was accepted (every check passed, before the journal), makes the item restorable past `ProtectedPath`, `OutsideAllowedZone` and the registry shapes, and lets a retry of the same plan lift again without an explicit list (docs/safety.md "Lifting a block by hand"). `Env.sandbox_scope` (`Option<(root, base key)>`, set only by `Env::sandbox`) is the one folder and registry base a sandbox run may lift or delete without a copy outside of.
`ItemRecord.task_folder` (`Option<TaskFolder { path, sddl }>`, `serde(default, skip_serializing_if = "Option::is_none")`, JSON `taskFolder`): the emptied task folder a task's apply removed with it and the DACL it had (docs/services.md); a manifest without one stays byte-identical.
`ItemRecord.restore_ms` (`Option<u64>`, `serde(default, skip_serializing_if = "Option::is_none")`, JSON `restoreMs`): when the last restore of the item started; a manifest never restored stays byte-identical, there is no schema bump
and `SCHEMA` stays 2. Downgrade: an older build drops the field at its next save, so an interrupted restore is no longer marked there and its retention does not know the state (it may purge such an operation after 90 days);
harmless, because the item is either back (a restore compares first or says "was not moved") or its payload is still in `q`. `SeenItem { id, atMs }` (the request) and `RestoreLinks { needs, uses }` with `Link { from, to }` (the answer
of `restore_links`) are transient and never stored.
Statuses: ItemStatus InProgress, Removed, NotFound, Changed, Blocked, AccessDenied, Locked, Failed, Reverted; RestoreStatus Restored, Conflict,
Missing, Failed; OpStatus Running, AwaitingReview, Completed, CompletedWithWarnings, PendingReboot, PartiallyCompleted, Failed, Restored,
PartiallyRestored (`ops::overall_status`, a pure ordered rule list; InProgress counts as a problem). PendingReboot also covers an operation with the restart marker and a
`Locked` or `AccessDenied` item left; there is no per-item PendingReboot.
A mixed operation (some items restored, others still removed) is `PartiallyRestored` with the detail "some items were restored; the others are still removed" (`ops::SOME_RESTORED`, shown in Russian); the rule comes after the restart-marker
rule and before the apply rules. `PartiallyRestored` with "some items could not be restored" is unchanged and means that every item with a backup has an outcome. `ops::restore_done(op)` (every item with a backup has a `restore`
outcome, whatever it is) replaces the old "status is Restored or PartiallyRestored" test: it gates `close_and_retry` and `remind_after_reboot(on)` (docs/locked.md) and the GUI's locks strip and `loadLocks`. Downgrade: an older build lists
a mixed operation as `PartiallyRestored` with the English detail, and its "Восстановить всё" runs every item again (a restored path says "was not moved", or `Missing` if the user deleted it since).

Registry restore (`ops::restore_registry`, `registry::restore_value`) compares before it writes, so "restore all" is honest about what it did:
- A key that already equals its backup is `Restored` with no write; when the item's status is not `Removed` (apply ended `AccessDenied`, `Failed`...) the detail is
  "was not removed" (`ops::NOT_REMOVED`; the GUI shows "не удалялось"). Before this, a key that cannot be written without rights ended `Failed`.
- A key that exists with other or partial contents is merged (existing values are kept) and compared again: `Restored`, or `Conflict` "the key has other contents now".
- A value is written only into an existing key, and only when it is absent (`ValueRestore`: `Written`, `Equal`, `Differs`, `KeyGone`): an equal one is `Restored`, a
  different one is a `Conflict`, and a value whose key is gone (a Run key a later uninstall removed) is a `Conflict` "the key no longer exists; not recreated". The key is
  not recreated. HKU is refused first, then the key is opened read-only, and `KEY_SET_VALUE` is opened only to write.
- A handler shell whose file type is gone is a `Conflict` too (docs/handlers.md). A key whose parent is gone is still recreated with its parents (`registry::restore_node`;
  shortcut in `ops.rs`).

## Secondary-volume quarantine

[0.19](volume-quarantine.md) adds `VOLUME_SCHEMA = 5`. The format is promoted on the first scan
that evaluates a secondary quarantine route, before applying it. Promotion is sticky for the operation
even if a rescan no longer sees the original. A later plan may use the ordinary schema. Provision
operations remain schema 4. Operations without secondary routes retain the previous schema numbers.

- `Operation.volumePolicy` is true from creation for new non-provision operations. Missing means legacy
  D2, including on rescan. Schema 5 requires the flag. New operations cannot contain `noCopy`.
- `Candidate.volume` stores a verified source. It contains `volume` (GUID name and 64-bit serial),
  `object` and `parent` (file IDs). It grants no authority to a client. The core reopens the live drive.
- `ItemRecord.volumeBackup` contains `source`, `store` (primary data directory ID), `protected` (store kind),
  `vault` (directory ID) and `slot` (32 hex digits). `payloadId` must equal the source object.
  Only a committed purge may carry `purging: true`. No absolute destination is stored.
- The parser rejects mixed primary and secondary backup kinds, duplicate slots or object claims,
  inconsistent candidate IDs and invalid state combinations. An old reader that supports up to schema 4
  rejects a schema-5 manifest before writing. Older writers can ignore the additive policy flag on an
  unpromoted operation, so continue an operation with the version that started it or a newer one.
- `ops::export_plan` and `ops::export_op` strip secondary bindings and tokens. Operation reports
  retain the recovery counts. Local manifests and raw [CLI output](cli.md) contain private data.
