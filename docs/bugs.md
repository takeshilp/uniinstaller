# Bugs and pitfalls

Verified pitfalls and fixed bugs, split by area (2026-12-07). Entry template: symptom, cause, fix, how it was verified.
New entries go into the file of their area.

- `docs/bugs-operations.md`: uninstall runs, applying removals, locked files (Restart Manager), restore, the store.
- [Queue and update audit](bugs-audit.md) covers the 2026-12-26 confirmation, dispatch, recovery, storage and updater fixes.
- [Startup, extensions and finder](bugs-tools.md) covers conditional undo, policy protection, profile conflicts and Explorer hand-off.
- `docs/bugs-scan.md`: detection and scanning: name variants, registry views, suites and versions, hidden programs, forced removal scans, profiles.
- `docs/bugs-lab.md`: the Windows Sandbox lab, scenario files, PowerShell 5.1 traps, the guest's tokens.
- `docs/bugs-lab-scenarios.md`: the findings of single lab scenarios (helper and restore point, browser and menu probes, quiet MSI, managers, signatures, portable, look-alike, guard-junction, volume quarantine).
- [Keyboard and review](bugs-focus.md) covers focus recovery when a control changes or the list is rebuilt.
- `docs/bugs-ui.md`: the GUI: the black window from an agent shell, a frozen window, layout.
- [Window placement and appearance](bugs-window.md) covers the restored window, title bar and startup colors.
