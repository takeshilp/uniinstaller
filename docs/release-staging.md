# Release staging decision

**Keep the private staging prototype disconnected from publication.** On 2026-12-27 the
[closed Windows trial](release-visibility-lab.md) showed that a valid offer can coexist
with a missing ZIP. The real service's visibility rules and duplicate handling have
not been demonstrated. The owner authorized local experiments only. No workflow,
permissions, external channel, tag or published package changed during this decision.

## Current behavior

The [release job](../.github/workflows/release.yml) starts on a pushed `v*` tag.
It checks the application crate version, runs the dependency audit and checks
[Windows CI](../.github/scripts/windows_ci.py). A missing or unconfirmed result
requires `cargo test --workspace --locked --no-fail-fast`. The job builds the CLI,
reads the release notes and invokes the Tauri action with an immediately public
release and updater metadata. The next step creates and checks the portable archive,
uploads it with replacement enabled and updates the description with its digest.

The updater may therefore see a release before the ZIP is retrievable. An upload
failure at this point can leave an incomplete public set. Tag spelling alone cannot
prove that the tag still refers to the same commit at the end of the job. A retry
cannot be treated as create-only while a step permits replacement. The current job
has `actions: read` and `contents: write`. Only the Tauri action receives signing
credentials. The local tools never receive them.

The [staging prototype](release-staging-prototype.md) rejects an existing destination,
creates a private inventory and marks completion only after a structural check.
The [checker](release-set.md) binds four names, sizes, digests and manifest targets.
Its simulated asset ID, stored hash and structural signature checks cannot prove a
real upload, a valid signature, a working installation or public visibility.

## Evidence checked

The workflow and three production Python helpers were unchanged between
`5d56993` and `ee208605cfba3181bc497ab444332edd4bb4b750`. The following checks used
local files, disposable fixtures and mocked API responses.

| Check | Observation |
| --- | --- |
| actionlint 1.7.12 on the CI and release workflows | No diagnostics |
| Workflow comparison against the pre-J/K baseline | Both files match. A local structural check rejected wider permissions, a weakened CI condition, a missing audit and an extra external step. |
| CI verifier, one positive control | A confirmed Windows run for the checked-out revision with the matching attempt and proof allowed reuse. |
| Eight negative CI cases | Unresolved lookup, API failure, run in progress, changed attempt, mismatched job SHA, different checkout, missing artifact and expired proof all required the full suite. |
| Staged fixture | An occupied staging destination was refused. Removing the ZIP or replacing the detached signature invalidated verification. |
| Local reader experiment | A suppressed feed returned no offer during preparation. A deliberately broken visible set still produced an offer on 0.15.0. |

SHA-256 of the UTF-8 workflow text normalized to LF follows.

- Release — `14f346d8ac901af391b29e10b7daaacc512b236522cfcb00fc9f38e40cb7e93e`.
- Windows CI — `aca3160ffb3004afa4593c7f5835c0d0fa76cd9a96b6695d3bf397fc3df1f79c`.

A separate in-memory rehearsal counted approval decisions. It had no publisher,
credentials or network client. Twelve independent refusals covered absent approval,
unknown visibility, failed signature verification, failed audit, unconfirmed upgrade,
no valid CI or replacement run, changed workflow, wrong initial tag target, different
checkout, occupied release, moved final tag and changed final inventory digest.
Truncating each of the four assets or the private inventory also stopped the model.
Two controls accepted a complete synthetic set with either proven CI or a full run.
A second attempt on the same ledger was rejected. This checks the proposed decision
order only. A real publisher would need durable exclusion and independent evidence
for each input.

## Conditions for a future change

1. Obtain the owner's decision on the external channel and release policy. Require an
   isolated experiment that measures private versus anonymous views, direct asset
   downloads, the client view, interruption, retries and cache behavior. Keep the
   current process in place until the result is conclusive.
2. Keep the existing permissions ceiling. Separate signing from untrusted input.
   Check the repository, exact commit and tree, tag target, all version fields,
   platform, toolchain and workflow revision. Keep the audit mandatory and the full
   fallback whenever CI evidence cannot be confirmed.
3. Build once. Independently validate the exact installer, updater signature, CLI,
   ZIP and metadata against the approved target. Bind both platform URLs to the
   verified installer asset. Test the actual signed upgrade pair, storage continuity,
   rollback of sample operations, manual recovery and a portable launch.
4. Stage privately. Reject extra or missing assets and all changed bytes. Record
   the complete set and its digest outside the mutable staging area. Recheck the
   tag target, approval, digest, permissions and durable ownership of the release
   immediately before the single visibility change. Any failed prerequisite stops
   the proposed process before that change.
5. On an ambiguous response, inspect the existing release and its identity before
   any retry. Never blindly replace assets or reuse an occupied tag. Independently
   fetch all four public files and compare the actual bytes and updater behavior.
   If a published set differs, stop distribution decisions and escalate to the owner.
   Keep the evidence and use a newly authorized version for a correction. Withdrawing
   a future workflow patch only affects later runs.

Removing this decision record changes no executable behavior. Preserve the existing
[development and release checks](development.md) for any separately approved release.
