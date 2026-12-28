# Uninstaller 0.24.0 candidate

- Owner approved candidate preparation on 2026-12-28 (UTC+05:00).
- Source baseline: `c4f382c7b9eb22fe8b08e2aa2af9fd9ccdc2aae3` (`Codex/mentions-rules`).
- Previous public release: `v0.15.0`. The 0.16–0.24 work items were local milestones, not prior public releases.
- Included: the accepted cleanup/recovery work, bounded list/history work, local NTFS quarantine, review and resume for queues, and update offer/review/progress/recovery. The Epic report is on demand and read only.
- Other launchers are research only. No game actions, account access, change to release channel, publication policy change or new announcement about Windows 10, ARM64 or unverified account configurations.
- K3-05 and K2-04 evidence on the baseline used disposable Windows guests and test signing. It is not proof for the final 0.24.0 artifacts.
- Before a stable release, freeze and verify exact source, confirm the x64 installed/portable package pair, rehearse signed upgrade and interruption recovery from the published 0.15.0 in isolation, verify the production-compatible updater metadata without changing the public feed, and obtain the separate permissions in Z2-02 and Z3-01. No production key, push or tag is used during preparation.

## Frozen inputs

The version commit `5353003c05980b0121aa7ac804ab4fee1442a6da` is the first local candidate.
The following revision changes the [display name and installer](windows-identity.md) at the same unpublished
version. Identify packages by the exact source commit, configuration and file hashes in the private inventory.
The earlier package and its test results remain attached to their own revision.

| Input | Commit | Direct inputs | Scope or evidence |
| --- | --- | --- | --- |
| Z1-01 | `5f4cc578541112b09e334aa7bc8504ca8c490cae` | — | [Existing histories](history-compatibility.md) |
| Z1-02 | `5fe04c28660dff9bb7a54b8488ea2ce136f4bbc3` | Z1-01 | [Support matrix](support-matrix.md) |
| R1-01 | `7ee6a5b693a371fa4948f03d7ddfaf08ddb4d486` | — | Browser policy preview correction |
| J2-05 | `0e62c749dfaf01547b0dc33b65faf9ec7ec400c5` | J2-04 | [Epic report](epic-report.md) |
| K1-03 | `7ad3a4b02c5a86151fb56332913b6697311c0d77` | K1-01, K1-02 | [Recheck the reviewed offer](update-offer.md) |
| K2-03 | `6dd10ee929933ce2c3034887f55f42c0f878765f` | K2-01, K2-02 | [Progress and retry](update-progress-view.md) |
| K3-01 | `c9fbf7961821b1610c94aae7e5e5156472e35e23` | — | [Release set check](release-set.md) |
| K3-04 | `685043cf5f62371f0062eda5125c997f7bf044e1` | K3-03 | [Publication conditions](release-staging.md) |
| K2-04 | `1953e6841b917083b37e769f66050c9c6d2170fd` | K2-03, K3-02 | [Historical repair tests](update-repair-lab.md) |
| K3-05 | `c4f382c7b9eb22fe8b08e2aa2af9fd9ccdc2aae3` | K2-03, K3-02 | [Historical handoff tests](update-compatibility-lab.md) |

The owner allowed a closed test with a separate updater key and a disposable Windows guest.
The test configuration uses a loopback endpoint. A stock 0.15.0 installation trusts the production verifier.
Only a rebuilt sender with the test verifier can consume the private packages.

Before approving the release, check the exact new pair, both senders, interruption and repair, storage and
Explorer behavior, the full lab, and the owner observations in the support matrix. Repeat affected checks
on the final public bytes if the tag triggers a rebuild. A private signature grants no publication rights.
