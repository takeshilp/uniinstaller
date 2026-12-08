# Firewall rules as leftovers (roadmap row 8)

A program's installer adds firewall rules that allow its exe; its uninstaller often leaves them. After the program is gone the rules stay in the
Windows Firewall list. This file describes how Uniinstaller finds them, removes exactly one rule at a time and puts it back.

## The unit: one rule, by its id
Rules live as one registry value each in `HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules`
(`env.firewall_rules`). The value name is the rule's id and equals the WMI `InstanceID`; the data is a rule string
`v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=C:\...\termius.exe|Name=termius.exe|Defer=User|`.
The unit is never "every rule named X": on the owner's machine 63 of 88 rule names were shared by rules of other programs. A candidate is
`Target::FirewallRule { id }` (id `firewall:<lowercase id>`), `Ident::Rule { text }` (the string as stored), group `firewall`, never preselected.

## What is offered (`scan.rs` K3, `firewall::evaluate`, scan and apply alike)
A reference record of kind `firewall` (docs/references.md) whose `App` file is gone becomes a candidate, one per rule id. It is blocked when:
the name or `EmbedCtxt` starts with `@` (a Windows rule group, `ProtectedRegistry`); the rule has no `App` (applies to every program,
`SharedWithOtherApp`); `App` is not a full local path (`OutsideAllowedZone`) or lies in a Windows component folder (`ProtectedPath`); the text has a
field outside the whitelist (`Unsupported`: `LUOwn`, `RMauth`, `LPort=RPC`, ...) or one the WMI create cannot set (several ports, any address or ICMP
type); `App` is outside the operation's confirmed folder (`OutsideAllowedZone`) or inside another program's folder (`SharedWithOtherApp`); the file is
still there (`AppStillInstalled`); on the real system when real removal is off (`Unsupported`) or the firewall service `mpssvc` is not running
(`Unverifiable`).

## Apply and restore (`firewall::remove`, `firewall::restore`)
Apply: the stored text must equal the judged text (else the item is `Changed`); the whole store is snapshotted (names and texts), the one rule is
deleted, and a second snapshot must equal the first minus exactly that value, else the item is `Failed` ("the firewall store changed beyond this rule")
and nothing is retried. Real system: WMI `DeleteInstance` of
`MSFT_NetFirewallRule.CreationClassName="MSFT|FW|FirewallRule|<id>",PolicyRuleName="",SystemCreationClassName="",SystemName=""` in `root\StandardCimv2`
with the context value `PolicyStore = PersistentStore`. Sandbox: the stand-in value of `env.firewall_rules` is deleted.

Restore, per item: the backup is judged again (a manifest is user-writable): it must parse, not be a Windows rule, name a file inside the operation's
confirmed folder (`blocked: ...` otherwise, nothing is created). An id that already holds an equal rule is `Restored`; one that holds another rule is
a `Conflict` ("a firewall rule with this id exists with other contents now; left untouched"); a free id gets a create: sandbox writes the value back,
the real system calls WMI `PutInstance` (create only) of `MSFT_NetFirewallRule` with `InstanceID` = the original id. The stored text is then read back and
must equal the backup in normalized form (version prefix and field order ignored), else `Conflict` ("the firewall stored the rule differently").

## The WMI create mapping (`firewall::create_plan`, measured read only)
Class properties: `ElementName` = `Name`, `Direction` (In 1, Out 2), `Action` (Allow 2, Block 4), `Enabled` (1, 2), `Profiles` (bitmask Domain 1, Private
2, Public 4, none 0), `EdgeTraversalPolicy` (`Defer=User` 2, `Defer=App` 3, `Edge=TRUE` 1, else 0), `Description`, `RuleGroup` = `EmbedCtxt`. Filters go
as context values, as the NetSecurity cdxml passes them: `Program`, `Service`, `Protocol` (`TCP`/`UDP` by name for 6 and 17), `LocalPort`, `RemotePort`.
`cargo test -p uni-core --test real_system_recall real_system_firewall_mapping -- --ignored --nocapture` reads the first 60 non-Windows rules of the real
store and the same rules from WMI (their own properties and the application, protocol-port and service filters) and compares: **2026-12-09, 60 of 60
equal** (662 rules in the store, 178 not parsed by the whitelist, 1 not settable by the create). The first run found two mapping errors, now fixed:
WMI reports the protocol by name (`TCP`), and `Defer=User` is `EdgeTraversalPolicy` 2 (not 3). The filter property of the application filter is
`AppPath`, not `Program`. Windows' own `@FirewallAPI.dll` rules read back with localized descriptions; they are never removable.

## The switch and the lab
`firewall::ENABLED` is `true` since 2026-12-09 (run 20261209-012122 below); with it `false` the candidates are `Unsupported` on the real system. `uni-lab` calls `firewall::allow_in_guest()` after its guest
check (token user `WDAGUtilityAccount` plus `UNIINSTALLER_LAB`), so Windows Sandbox tests the real path first. Scenario `nsis-machine-svc` (`SERVICE`
define in `lab/apps/app.nsi`): two rules of the Query User shape with fixed ids, one made by `netsh` (random id), one control rule with the same display
name `Lab Svc Tool` for `C:\LabControl\control.exe`. `lab/guest/inventory.ps1` `Add-LabRules` lists the rules that name `\lab vendor\` or `\labcontrol\`
as `firewall:<lowercase id>` with the hash of the normalized body; `lab/analyze.ps1` folds a pure-GUID id to `firewall:{random-guid}` and reports
"rule ids changed: N" after the restore (pass = 0). Pass: the three rules removed with the helper and `default+system`, the control rule intact, restore
puts all back with the same ids and equal bodies. If only the firewall part fails, `ENABLED` stays false and a second run follows the fix.
Runs 2026-12-09: 20261209-012001 FAIL only because the helper process had not enabled the guest path (docs/bugs-lab.md); after that fix
20261209-012122 PASS: 17 leftovers found of 17, 10 removed, the three rules removed and `restored` with the same ids and equal bodies ("rule ids
changed" 0), the control rule untouched, restore exact. `ENABLED` was flipped in its own commit after this run.

## Tests
`crates/core/tests/firewall.rs` (sandbox store, 11 tests), unit tests in `firewall.rs` (`parse_table`, `normalized_body_ignores_version_and_order`,
`create_plan_*`), `tests/ops.rs::new_variants_round_trip`; `tests/references.rs::only_dangling_records_become_candidates` and
`tests/scan.rs::sandbox_notes_plan` count the stand-in rules `{SANDBOX-NOTES-IN}` and `{SANDBOX-NOTES-OLD}` (the owner approved the change on 2026-12-09).
Shortcuts: docs/shortcuts-scan.md, "Firewall rules".

## GUI
Group `firewall` after `handlers` ("Правила брандмауэра"); the row name is the program, protocol and direction ("termius.exe, TCP, входящее"), the second
line the file the rule allows; the rows need administrator rights like services (`needsRights`). A per-user operation (user store, no rights) cannot
tick them.
