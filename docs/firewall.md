# Firewall rules as leftovers (roadmap row 8)

A program's installer adds firewall rules that allow its exe; its uninstaller often leaves them. After the program is gone the rules stay in the
Windows Firewall list. This file describes how Uniinstaller finds them, removes exactly one rule at a time and puts it back.

## The unit: one rule, by its id
Rules live as one registry value each in `HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules`
(`env.firewall_rules`). The value name is the rule's id and equals the WMI `InstanceID`; the data is a rule string
`v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=C:\...\termius.exe|Name=termius.exe|Defer=User|`.
The unit is never "every rule named X": display names are not unique (the owner's machine has names carried by several rules, some for different programs), so a remove by name can hit another rule. That is also why the removal is WMI by id and not `INetFwPolicy2`: `INetFwRule` has no id property, `INetFwRules::Add` assigns a new id and `Remove` takes the display name only, so neither a delete by id nor a create with the original id is possible there. A candidate is
`Target::FirewallRule { id }` (id `firewall:<lowercase id>`), `Ident::Rule { text }` (the string as stored), group `firewall`, preselected like every unblocked row (D1; the apply asks first).

## What is offered (`scan.rs` K3, `firewall::evaluate`, scan and apply alike)
A reference record of kind `firewall` (docs/references.md) whose `App` file is gone becomes a candidate, one per rule id. It is blocked when:
the name or `EmbedCtxt` starts with `@` (a Windows rule group, `ProtectedRegistry`); the rule has no `App` (applies to every program,
`SharedWithOtherApp`); `App` is not a full local path (`OutsideAllowedZone`) or lies in a Windows component folder (`ProtectedPath`); the text has a
field outside the whitelist (`Unsupported`: `LUOwn`, `RMauth`, `LPort=RPC`, `RPort2_10`, `LPort2_20`, ...) or one the WMI create cannot set (several remote ports or a remote range, any address or ICMP
type), or longer than the size limits (4096 characters, 64 port values); `App` is outside the operation's confirmed folder (`OutsideAllowedZone`) or inside another program's folder (`SharedWithOtherApp`); the file is
still there (`AppStillInstalled`, with `Block.path` set to the file: after an apply that removes it the result screen offers the rescan first, docs/handlers.md "Rescan hint"); on the real system when real removal is off (`Unsupported`), when it has several local ports or a port range while `PORT_LISTS` is off (see "Local port lists and ranges") or the firewall service `mpssvc` is not running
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
must equal the backup in normalized form (version prefix and field order ignored). A rule that reads back differently (or not at all) is deleted again by its id (the id was free and the create was create-only, so it is ours) and the item is `Failed` with "the firewall stored the rule differently"; if that delete fails the detail adds "and could not be deleted again: <error>" and the rule stays under its id. A broader rule than the one removed must never stay. The sandbox writes the raw backup text back and never runs the create: its tests prove parse, judgement and backup, and `AFTER_CREATE` (a thread-local hook between the create and the read-back) plays a mismatch; the lab is the only proof of the real create.
An equal rule re-created under another id (the program was reinstalled) is not detected: the restore creates the old id too (`// shortcut:` in `restore`). Skipping would break exactness when one operation removed two equal rules, and a duplicate allow rule is harmless.

## Local port lists and ranges (Zoom's shapes)
`parse` folds `LPort2_10` (where mpssvc stores a range) into `lport`, so a rule reads the same wherever its ports were stored; ports are canonical (decimal, no leading zero, 1 to 65535, a range `lo-hi` with lo < hi, no duplicate value; an overlap stays allowed because Zoom's own `airhost.exe` rules hold `8888` next to `7200-17210`, measured 2026-12-12), and keywords (`LPort=RPC`, `LPort2_10=IPTLSIn`, `RPort2_10=...`, `LPort2_20`) stay refused. Limits: 4096 characters per rule (checked before any split; `read_rule` refuses a raw value over 2 x 4096 + 2 bytes before decoding) and 64 port values. `create_plan` sends the local ports as one option, always a string array (`InitVariantFromStringArray`; `LocalPort` and `RemotePort` are `string[]` properties, and the lab run 20261212-073710 showed a lone range as a plain BSTR failing to create while two lists as arrays passed); `wmi::get` reads arrays (`VariantGetElementCount`, `VariantGetStringElem`). Remote ports stay at most one value without a range (no rule on the measured machine needs more), addresses and ICMP stay refused (WMI has one `RemoteAddress` list for both address families, so `RA4=LocalSubnet` alone would come back as v4 and v6).
`PORT_LISTS` (`true` since 2026-12-12, after the lab run below; it was `false` until then, `ports_enabled() = PORT_LISTS || guest`) gates exactly the rules with more than one local port value or any port containing `-` (defined on the normalized rule): in `static_problem` (scan, apply and the restore re-judgement, real system only: "removing rules with port ranges or several ports is not enabled yet") and again in `wmi::create`. It is flipped in its own commit after the lab proves the three shapes.

## Group Policy and MDM rules
`env.firewall_policy` (HKLM 64 `SOFTWARE\Policies\Microsoft\WindowsFirewall\FirewallRules` and `SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\Mdm\FirewallRules`; the MDM path is unverified because the owner's machine has neither store, see shortcuts) is read after the local store by `references.rs` (so the scan, "who references" and the orphans report see those rules) and shown in the references card with the note "Правило задано групповой политикой...". `scan.rs` K3 offers only records whose key is `env.firewall_rules`: a policy rule is never a candidate. Sandbox stand-ins: `FirewallPolicyRules` and `FirewallMdmRules` (not seeded).

## The WMI create mapping (`firewall::create_plan`, measured read only)
Class properties: `ElementName` = `Name`, `Direction` (In 1, Out 2), `Action` (Allow 2, Block 4), `Enabled` (1, 2), `Profiles` (bitmask Domain 1, Private
2, Public 4, none 0), `EdgeTraversalPolicy` (`Defer=User` 2, `Defer=App` 3, `Edge=TRUE` 1, else 0), `Description`, `RuleGroup` = `EmbedCtxt`. Filters go
as context values, as the NetSecurity cdxml passes them: `Program`, `Service`, `Protocol` (`TCP`/`UDP` by name for 6 and 17), `LocalPort`, `RemotePort`.
`cargo test -p uni-core --test real_system_recall real_system_firewall_mapping -- --ignored --nocapture` reads every non-Windows-folder rule of the real
store and the same rules from WMI (their own properties and the application, protocol-port (string arrays included) and service filters) and compares: **2026-12-09, 60 of 60
equal** (the first run, capped at 60: it read only scalar port values); **2026-12-12, 155 of 155 equal, 10 of them with several local ports or a range** (Zoom 4, Spotify 4, Codex 2; 667 rules in the store, 163 not parsed by the whitelist, 0 not settable by the create). The uncapped run showed what the cap hid: the two `airhost.exe` rules hold a port inside a range, which the first draft of the canonical-port rule refused (see docs/bugs-scan.md); rules with `App` under `C:\Windows\` are skipped (WMI reports `%SystemRoot%`; they are never removable). The first run found two mapping errors, now fixed:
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
Runs 2026-12-09: 20261209-012001 FAIL only because the helper process had not enabled the guest path (docs/bugs-lab-scenarios.md); after that fix
20261209-012122 PASS: 17 leftovers found of 17, 10 removed, the three rules removed and `restored` with the same ids and equal bodies ("rule ids
changed" 0), the control rule untouched, restore exact. `ENABLED` was flipped in its own commit after this run.
Port lists (2026-12-12): the same scenario with `LabPorts`, `LabRange` and `LabMix` (docs/lab-scenarios.md): 20261212-073710 FAIL on `LabRange` only (a lone range as a plain BSTR; the two list rules restored), 20261212-073909 PASS after `LocalPort` and `RemotePort` went always as string arrays: six rules removed and restored with the same ids and equal bodies, the control rule untouched. `PORT_LISTS` was then flipped to `true` in its own commit.

## Tests
`crates/core/tests/firewall.rs` (sandbox store, 17 tests: the 11 older ones, a Zoom-shaped rule removed and restored, an invalid port list report only, two read-back mismatch cases, a policy rule reported and never offered), unit tests in `firewall.rs` (`parse_table`, `normalized_body_ignores_version_and_order`,
`create_plan_*`, the fold, canonical ports, size limits, the gate, the string-array VARIANT round trip), `tests/ops.rs::new_variants_round_trip`; `tests/references.rs::only_dangling_records_become_candidates` and
`tests/scan.rs::sandbox_notes_plan` count the stand-in rules `{SANDBOX-NOTES-IN}` and `{SANDBOX-NOTES-OLD}` (the owner approved the change on 2026-12-09).
Shortcuts: docs/shortcuts-scan.md, "Firewall rules".

## GUI
Group `firewall` after `handlers` ("Правила брандмауэра"); the row name is the program, protocol and direction ("termius.exe, TCP, входящее"), the second
line the file the rule allows; the local ports follow the direction in the name ("airhost.exe, UDP, входящее, порты 5353, 7200–17210", at most six values and "и ещё N"); the rows need administrator rights like services (`needsRights`). A per-user operation (user store, no rights) cannot
tick them.
