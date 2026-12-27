# GOG desktop controls

[Source observations](launcher-gog.md) do not establish when Galaxy has finished. The
[reference test](../crates/core/tests/gog_reference.rs) therefore exercises the existing desktop
route without adding a provider detector. All names, keys and folders belong to one temporary
fixture. The application, second game and client have distinct uninstall entries under the same test
root. Their payloads are text files. Only Windows test commands run.

## Replay

| Observation | Controlled sequence | Required result |
| --- | --- | --- |
| sample-001 | One desktop command exits successfully. Its entry is still visible. Remove just that sandbox entry after the last poll. | Review is refused on the first scan. A fresh scan after registration loss sees the game's remaining file or folder. |
| sample-001, split process | A console parent starts a short loopback ping and exits. Observe the child alone in at least one poll, then the end of the tree. Remove the entry separately. | No early return. The same registration checks apply even after the last child exits. |
| sample-103 | The stand-in returns 1602 and leaves the entry and payload. | Preserve the cancellation code. The registration blocks review. |
| sample-003, sample-102 | Record a successful requester exit without an observed client outcome. | A surviving registration prevents review. No client command is synthesized. |
| sample-101 | Withhold the later storage observation and record a timed-out run with a surviving entry. | The missing observation cannot establish removal. |

Every positive case also checks that no path in the proposed list equals, contains or falls under
the sibling game or client directory. Neither control key becomes a target and both contents remain
intact. The test stops at review. It never applies a plan.

Event order matters here. No elapsed time in the model is a production threshold. A timeout stands
in for missing evidence, without unmounting a drive. The cancellation code is a test convention.
The Galaxy exit code remains unverified. This exercise cannot distinguish an actual cancellation from
a lost hand-off on the basis of a bare requester exit. Both must keep the existing refusal.

## Reproduce

Run on Windows from the checkout.

```powershell
cargo test --locked -p uni-core --test gog_reference --test native --test launcher --test inno
```

The other suites cover a conventional Inno log, native stop and timeout, and the separately supported
Steam hand-off. Do not copy Steam's registration or library rules to Galaxy. A client adapter still
requires a versioned, independently observable game identity, a supported request and a reliable end
signal across cancellation, move, interrupted update and offline states. The fixture establishes
only the desktop case with a genuine independent entry and observable child processes.
