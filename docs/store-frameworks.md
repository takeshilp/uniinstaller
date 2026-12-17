# Store frameworks installed side by side

[Store apps](store-apps.md) can depend on several builds of the same library. Showing hidden programs
may therefore reveal two architectures of one version or two versions of one architecture. Search by
architecture, version or full name. The list shows architecture and version before the publisher.
The card shows the folder, size and technical name for the selected build.

## Identity and permissions

- Single registrations and ordinary applications keep `msix:<PackageFamilyName>`. An operation still requires
  a valid family selector. Existing history retains its meaning.
- After validation, `msix::finish` counts memberships. A framework in a repeated family gets
  `msix:<PackageFullName>`. Use the ID from the latest list for `uni show` or `uni plan`.
- A full-name lookup validates all five parts, rereads the family and requires exactly one registered framework
  with that full name. A removed build, another architecture, an ordinary app or an entry staged only for new users
  cannot substitute for it. A family lookup refuses to choose between multiple registered versions.
- The [provisioned list](provisioned.md) attaches only a matching full name to a version-specific row.
  Family-level running processes, user data and provision actions stay out of the card for that row.
- The preview alone may inspect references to the selected framework folder. The strict family parser still
  rejects full-name selectors for package operations and deprovisioning. The framework block and batch
  exclusion remain in force. A package folder never becomes a removal anchor.

## Verification on 2026-12-17

The sandbox fixture in `crates/core/tests/msix.rs` installs three stand-ins across two architectures.
Only x86 is provisioned. The test removes registrations from the fixture one by one and checks that old
IDs cannot select the remaining builds or the provisioned-only row. The scan unit test also checks an
ordinary package and a mismatched full name. The [UI harness](ui-mocks.md) covers search, size, details,
selection, refresh and hidden badges.

Read-only checks on one machine found 156 visible programs and 491 including hidden programs. All IDs
were unique after the fix. For 33 registrations across 15 repeated families, `uni show` matched the listed
version, architecture, full name, family and installation path. Each returned `PKG_FRAMEWORK` with no
launch command. All 15 ambiguous family lookups were refused. See [reference coverage](references.md#reference-coverage).

Windows Sandbox run `20261217-122246` passed `msix-user` with three of three leftovers found, zero
false deletions and successful restore. `msix-provisioned` reported the same two known risks as in December 12's
[lab run](lab-scenarios-managers.md). The bundle name fell back to the package name and the guest had no
provisioned Windows-publisher family for the system-package block.
The [next run](provisioned.md#display-names-for-staged-packages) resolved the name. The missing system
family remains a guest limitation.
