# Reading older history

Evidence from 2026-12-27. The numbers below name development milestones. Only `v0.15.0` is used as a release tag here.
A readable record may still lack the evidence required to restore an item. Opening History does not migrate a store.

## Reader boundaries

| Source | Highest operation schema | File and old D2, schema 2 | Secondary slot, schema 5 | Future schema 99 | Other observations |
| --- | --- | --- | --- | --- | --- |
| `v0.15.0`, `7eef4c9` | 4 | Both listed | Broken | Broken | Original batch shape and startup change schema 1 |
| 0.17, `22b447d` | 4 | Both listed | Broken | Broken | Same four operation probes as 0.15 |
| 0.19, `873463b` | 5 | Both listed | Listed | Broken | Volume policy and secondary quarantine, optional payload identity |
| 0.21, `9724691` | 5 | Both listed | Listed | Broken | Optional queue identity, run receipt and continuation links |
| 0.22, `b1fbe8c` and preview correction `7ee6a5b` | 5 | Both listed | Readable, offline in this check | Broken | Optional startup binding. Missing information disables undo |

The [model](../crates/core/src/model.rs) keeps schema 2 for ordinary operations, 3 for package-manager operations and 4 for
provisioning. [Operation loading](../crates/core/src/ops.rs) decodes the JSON, matches the folder ID and refuses a newer schema.
The schema-1 example lives in [manifest-0.1.1.json](../crates/core/tests/fixtures/manifest-0.1.1.json). A decoder can also
reject a new enum variant within its schema limit. A maximum alone cannot establish compatibility.

Since 0.19, `volumePolicy` distinguishes the newer routing policy from legacy records. A secondary claim requires schema 5,
the policy flag and consistent identities. [Validation](../crates/core/src/volume.rs) rejects a mixed shape before preview.
A primary payload may have no `payloadId` in an old operation. Never manufacture an ID or reduce the schema to get a file to open.

Batch JSON has no numeric operation schema. Earlier items have `appId`, `name` and `launch`, with optional operation, status,
skip and manager information. The 0.21 model adds `identity` and `run` on an item, and `resumeOf`, `continuedBy` and `dismissed`
on the queue. An old reader may ignore new fields. Writing with that reader risks losing evidence. Startup changes retain
schema 1 across these samples. The current [startup reader](../crates/core/src/startup/history.rs) requires the entry
binding and checks the live state before it can offer undo.

## What the current reader permits

Each operation below is synthetic. The test visits both the user and protected sandbox stores, with a matching store
identity for secondary backups. The protected route uses the simulated helper availability flag. No administrator token
or installed application is involved.

| Input | Can open | What can be checked | Allowed next step |
| --- | --- | --- | --- |
| Old primary file and intact four-byte copy | Yes | Preview finds a valid destination and backup | Ready for the standard restore checks. A protected copy first needs its helper |
| Old D2 removal | Yes | Permanent count 1, no backup, item rejected by restore selection | Inspect only. There is no copy to restore |
| Bound secondary slot on an unused drive letter | Yes | The catalog preserves eight bytes of backup metadata. Preview returns `VolumeOffline` | Reconnect the original volume and check again. No local substitution |
| Same slot labelled schema 2 | Broken | Load and preview report `VOLUME_STORE_UNSAFE` | Preserve the record and investigate its origin |
| Future operation schema 99 | Broken with ID and store | Both load and preview refuse it | Use a compatible reader. Keep the original and the payload together |
| Interrupted batch with a missing operation, with and without a receipt | Yes | First item uncertain, second never started, continuation disabled | Inspect the installed state. A receipt cannot prove removal |
| Old startup record without binding | Yes | A matching live name still yields `Legacy` | Inspect only. Undo is unavailable |
| Future startup record beside the old record | Partial | Old row stays visible with `Incomplete`, no undo token | Keep both files and use a reader that understands them |
| Historical manual approval of a browser policy | Yes | The [browser regression](../crates/core/tests/browser.rs) checks preview and the writer separately | Blocked even if the policy is absent. Registry and saved copy stay unchanged |

Ready describes the instant of preview. The writer must repeat all checks at the time of action. Restoring leftovers cannot
reverse the vendor uninstaller, install a program or recreate permanently removed data. See [recovery](recovery.md),
[volume quarantine](volume-quarantine.md), [batch history](batch-recovery.md) and [startup](startup.md).

## Reproduce the checks

```powershell
cargo test --locked -p uni-core --test history_compat --test restore --test no_copy --test startup_history
cargo test --locked -p uni-core --test volume --test helper
cargo test --locked -p uni-core --test browser legacy_approval_cannot_write_a_missing_policy_during_restore -- --exact
```

[history_compat.rs](../crates/core/tests/history_compat.rs) reads the [fixed JSON samples](../crates/core/tests/fixtures/history_compat.json)
without serializing current Rust model types to invent the old records. Locations, target keys, live startup ID, store identity
and current-boot queue times are bound inside each fixture. One free drive letter from D through Z is required.
The test compares the sandbox snapshot and the original bytes before and after each reader. The browser test separately exercises
an attempted restore in its isolated fixture.

For the first four rows, separate source copies and their own lockfiles were used. A temporary integration test decoded the
operation, D2 item, batch and startup samples using each revision's own types. It decoded secondary metadata from 0.19 and
the run receipt on 0.21. A second probe used each revision's actual `ops::load` and `ops::history` in a clean `common::Fixture`.
To repeat it, put one sample at a time in `operations/op-150/manifest.json`, use the matching ID, and compare its bytes after
both reads. For schema 5 use the secondary item, `volumePolicy = true`, a fully qualified fixture path and that revision's
`ops::target_key`. A placeholder relative path is correctly rejected by 0.19. For schema 99 retain a decodable file item.
Check for exactly one row with the original ID, either readable or broken as shown above. The four probes covered 16
operation cases. They did not execute a historical application, installer, downgrade, restore or migration against real data.
