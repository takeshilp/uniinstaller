# Startup, extension and finder regressions

Verified during local 0.22 development on 2026-12-26. The tests use disposable profiles, registry stand-ins
and files. Live installation and signed upgrade checks are separate.

## A switch notification could change a replacement entry

- After F5, Undo could send a fresh switch to a different command under the old entry ID. A helper-state event
  could also replace the broken-entry list while its deletion confirmation was open.
- The callback resolved the ID against the latest screen. The helper listener could reload that screen during review.
- Keep the original binding through confirmation, retries and the notification. A completed switch supplies a
  journal-bound inverse. Drop stale reads and suppress replacement of a pending confirmation.
- Both failures reproduced in `startupkeyssb`. The repaired mock sends no request for the replacement. In a seeded
  WebView, changing the Run command under an open history confirmation left the replacement and journal untouched.

## A missing program exposed its command in history

- The fallback showed arguments along with the executable of a vanished entry.
- Command text was used where only a display name was needed.
- Parse the first command without file probes, keep only a recognized basename, otherwise leave it unknown.
  The JSON export uses closed state fields only.
- `a_missing_program_shows_no_arguments_and_invalid_object_ids_are_rejected` failed with the full fixture command
  and now returns `keep.exe`. The export tests compare exact JSON with substituted private fields and the saved file.

## The journal reader and writer disagreed about redirected folders

- With a junction in place of `startup`, the reader showed a partial journal but the writer still changed a Run flag.
- Opening the lock itself without following a link did not protect the directory containing it.
- Reject redirected parents, pin the plain journal directory before opening the lock and publish the intent through
  the checked non-overwriting file writer. Refuse an oversized record before changing the setting.
- `a_redirected_journal_creates_no_lock_or_record_and_switches_nothing` reproduced the changed binding.
  It now verifies an unchanged entry and an empty target directory.

## A protected request depended on user-writable history

- A corrupt user record could stop the protected helper from processing its own valid journal change.
- The helper used the combined history reader. That view is useful in the GUI but crosses the store boundary.
- The GUI checks the combined order before forwarding. The helper reads only its own records, verifies the protected
  binding and checks machine scope under the journal lock.
- `startup_set_through_the_pipe` verifies both decisions with the same corrupt fixture. The GUI refuses the request.
  A direct helper test of the protected change succeeds once, leaves the user file byte-identical and refuses replay.

## Old operations could delete or recreate installation policies

- The final value in a numbered list could be deleted. A legacy lift could also recreate a missing installation
  policy during restore. The fixture returned `Removed` and `Restored` respectively.
- Policy exceptions used the ordinary registry shape and prior approval. A number gap or management check was the
  only protection in some cases. Checking only the exact list also missed sibling policy settings.
- Block the known browser policy branches, enclosing keys, both views, values and reverts. The permanent block
  survives a lift. Restore checks the target before honoring any old approval and keeps the backup on refusal.
- `tests/browser.rs` covers lists, settings beside them, stale plans, explicit lifts and legacy restores.
  `lab/test-browser-rules.ps1` rejects missing, duplicated, actionable or changed policy controls.

## Restore preview offered a blocked browser policy (2026-12-27)

- A missing policy value with an old manual exception appeared ready in the preview. The actual restore already refused it.
- The preview skipped ordinary registry blocks for a lifted item without first checking the permanent policy restriction.
- Check the same browser policy boundary as the writer before considering a list merge or a previous exception.
- The sandbox regression in `tests/browser.rs` reproduced `Ready / Clear` and now requires `Unavailable / Blocked`.
  The stand-in registry stays unchanged during both preview and restore, and the original backup is retained.

## The registry view and a reviewed action could disagree

- A well-formed extension ID could still open a browser page after leaving its profile. Other cases included a
  late policy, enterprise management arriving after scan and a root silently truncated at 5,000 names.
- Validation checked syntax without requiring a current unique profile match. Some decisions only consulted the
  original row, and enumeration could return an incomplete root as complete.
- Require an eligible live profile match. Check associations, protection and management independently of profile
  files on the manager write path. Count one past the registry cap. The ordinary review also rechecks management.
- `tests/browser_sources.rs` covers missing, conflicting, policy-controlled and incomplete reports and a policy
  arriving before rescan or apply. `tests/browser.rs` checks enterprise management before and after the ordinary scan.

A separate debug fixture timed scope validation of 24 empty registrations on this PC. Repeating the full inventory
for each row took 274.6 ms. One validated inventory for the selection took 11.5 ms. This was a single comparison
of the routing step. The receiving writer still repeats validation under lock.

## Cold opens and restart could repeat a selection

- The former client attempted delivery before the first window created its server. A second window never took
  over. The updater also inherited arguments containing a one-shot Explorer path.
- Claim the existing first-instance pipe before creating the window. Keep one pending selection until the listener
  is ready. Allow standby ownership and keep only the program name for updater relaunch.
- `tests/open_handoff.rs` races separate processes and checks takeover. Two seeded debug launches about 7 ms apart
  produced one WebView with the last selection. A subsequent reload and clean relaunch showed no previous target.
  The updater argument test covers invalid Unicode and switch-like input. No signed package was installed.

## Light-theme harness failure

- `looksb` expected the dark radio even when the harness requested light. A separate shell callback assertion
  compared a count against zero in a way that always passed.
- Check the requested theme and its exact radio, then explicitly switch to dark for the existing solid-theme checks.
  Compare the shell callback with the resolved system theme.
- The failing light case and the complete 94-scene light and dark suites passed afterward.

## Finder choices with the same visible prefix (2026-12-29)

- Two programs with the same publisher and shared file looked identical before selection, even at full width.
- The program list's single-line name rule also clipped the distinguishing suffix in the separate chooser.
- Wrap names in the chooser, including long unbroken words. Keep the existing IDs, focus order and explicit choice.
- The new overflow assertion in `findersb` failed while the text-only check passed. Both checks and the second choice passed at 1280 × 860 and 912 × 630 after the fix.

## A drop left the finder overlay visible (2026-12-29)

- Explorer released a test file over Programs. The overlay remained after eight seconds and no card appeared. Opening the same path directly worked.
- Wry routes a top-level webview's drag events through the window. The page received the enter notification, but the Rust handler listened for child webview events.
- Handle completed drops on the main window, keeping the complete path vector in Rust and preserving the busy and wrong-tab refusals.
- The window event test covers enter, leave, another window and a multi-file drop. The existing slot and UI tests cover busy, cancellation and tab routing.

## Explorer menu repair missed a damaged selection rule (2026-12-29)

- With a missing or altered `MultiSelectModel`, Settings still reported a working menu and hid the repair action.
- The reader verified only the command and its target. The fix required `Single` on each static verb. The current
  implementation retains that rule on the shortcut and checks the native bindings for the other two classes.
- `a_missing_or_changed_single_selection_rule_needs_repair` returned `On` for a missing rule before the fix.
  The fixture checks for `Other` and restores `Single` after omission, `Document` and `Player` on a static verb.
  This tests configuration drift. Explorer can also merge shortcut target commands when the keys are correct.

## A group beginning with a shortcut offered a single-item command (2026-12-29)

- The classic menu offered the command in 12 of 34 ordered group queries in Windows Sandbox. The automation
  collection also exposed the command for 7 of the 17 original orders. The static keys had the correct `Single` rule.
- The shell queried just the shortcut's target with `CMF_VERBSONLY` before querying the actual selection.
  A static verb on the target could not distinguish that call from an ordinary single target.
- Keep the static shortcut verb. The [native menu](explorer-menu.md#current-registration) bounds the drop
  data and suppresses target lookups and multiple selections. Registration is limited to the verified
  per-user installation. Off and uninstall clean up the old and new keys.
- The same guest probes now report zero commands for all 34 orderings and all 17 collection queries.
  Each supported single item still has one command. Synthetic tests cover malformed data, argument quoting,
  one-use dispatch, marker type, ACLs, damaged binaries and registration repair.
- A medium-integrity COM host kept the real image mapped through replacement and uninstall. Windows
  refused to unlink it. Renaming through the verified handle freed the original path, both stale invocations
  returned access denied and the final retry removed the old file after the host released it. A host that
  outlives setup can leave a [temporary file](shortcuts-gui.md).

## Setup ignored a registry deletion refusal (2026-12-29)

- With DELETE denied on a legacy executable verb, a silent upgrade reported success. Denying DELETE on
  a current handler key also left a registration behind after an apparently successful full uninstall.
- NSIS treated any unsuccessful key deletion like an absent key and cleared the error flag.
- Setup now checks access to its per-user keys and command subkeys before retiring an image. It verifies
  the removal of each leaf before writing the new keys or deleting the main executable. Only a missing
  key or path counts as absent. The parent CLSID is still removed only when empty.
- Two Windows Sandbox guests denied DELETE for their own test entries. Both operations returned 2,
  kept the installed files and file identity, and succeeded after the original permissions were restored.
  The NSIS contract test checks both entry points, the postcondition and removal order.

## Settings could not disable a damaged Explorer menu (2026-12-29)

- With a missing DLL and leftover registration keys, the core reported `Other`. The unchecked switch
  and the repair button both requested enablement, which requires an intact module.
- Offer a separate disable action for a writable partial registration. Keep repair available. When either
  action succeeds and disappears, return focus to the switch unless focus has already moved elsewhere.
- An isolated Node check reproduced the missing action and verified the explicit `false` request after a
  refused repair. The `menusb` regression checks the request count, status announcement and focus for both actions.

## The menu error diagnosed a damaged file on a permissions refusal (2026-12-29)

- The settings error said the file was missing or modified even when the image was intact but the location
  or a file ACL prevented registration. Reinstalling into the same shared location would not fix that.
- The verifier uses one refusal code for both conditions. The message describes the failed check, points
  to write permissions and limits the reinstall advice to a missing or damaged module.
- The settings harness checks the visible message and its announcement. The verifier tests cover invalid
  images and unsafe permissions. A shared-root Sandbox fixture also kept registration off with an intact image.
