# Game observations, schema 1

Use one observation to compare what a game library shows before and after a request.
The [Steam reference](launchers.md) explains why a process can exit long before a game disappears.
This form records a timeline. It grants no permission to run a command, claim a folder, remove a game or change a backup.

## Local check

Run from the repository root with Python 3.8 or later. No dependencies or launcher are required.

```powershell
python -B tools/launcher-evidence/check.py tools/launcher-evidence/synthetic.json
python -B -m unittest discover -s tools/launcher-evidence -p 'test_check.py'
cargo test --locked -p uni-core --test launcher
```

The [checker](../tools/launcher-evidence/check.py) reads only the supplied local file.
Exit 0 means the records passed validation, including records of cancellation and failure.
Exit 1 indicates an unreadable or invalid file. Exit 2 indicates incorrect usage.
Diagnostics identify a known field or its enclosing object, never the supplied value, unknown key or file name.
The checker does not contact a service, scan a profile or read any game files.

## One observation

Send a single UTF-8 JSON object without a byte order mark. The [local examples](../tools/launcher-evidence/synthetic.json)
group five such objects in an array for convenience. A file holds at most 256 KiB and 1,024 events in total.
All fields below are required, with no extras or duplicate keys. Names and values are case-sensitive.

| Field | Meaning and accepted values |
| --- | --- |
| `schema` | Integer `1`. A new version needs a separate review. |
| `case` | Invented `sample-N`, unique within a set. |
| `provider` | `steam`, `gog`, `ubisoft`, `epic`, `ea` or `battle`. |
| `clientVersion` | A reviewed public version or a fictional version for synthetic data. Use 1–48 ASCII letters, digits, dots, underscores or hyphens. |
| `origin` | `synthetic` for invented data, `lab` for an authorized isolated run or `owner` for an approved observation supplied by the owner. |
| `mode` | `cold` if the client starts closed, `running` if already open, `standalone` for a separate uninstaller or `offline` for an offline observation. |
| `game` | Invented `game-N`. Keep it unchanged when the game moves or appears twice. |
| `events` | Nonempty array in observation order. Each object has exactly `ms`, `library` and `state`. |
| `expected` | The author's expected outcome, one of `complete`, `cancelled`, `moved`, `unknown`, `stillListed`. The checker never infers it. |

In each label, replace `N` with 1–8 ASCII digits. Each event uses an invented `lib-N` for its library.
Use distinct labels for distinct libraries, even when a game has the same ID in both.
`ms` is an integer from 0 to 86,400,000 relative to the observation. Ties are allowed. Time cannot go backwards.

| State | What the observer saw |
| --- | --- |
| `listed` | The library shows this game. |
| `request` | A request was made to the client or separate uninstaller. |
| `childExit`, `inProgress` | A child process exited or work continues. Neither confirms completion. |
| `registrationGone`, `stable` | The registration disappeared, then a separate observation confirmed the location had settled. |
| `moving`, `missing` | A move was observed or an expected item was missing. Check other libraries before drawing conclusions. |
| `cancelled`, `unreadable`, `timeout` | Cancellation was observed, the source could not be read or observation timed out. |

Annotate `complete` only with a request followed by `registrationGone` and final `stable` in the same library.
A later listing, work still in progress or a missing item requires renewed confirmation.
Cancellation, movement, a read failure, a timeout or evidence in a second library beyond `missing` precludes that annotation.
These are consistency checks. Actual removal needs independent evidence for each provider.

## Examples and handoff

| Synthetic case | Why it is useful | Expected |
| --- | --- | --- |
| `sample-001` | Ordinary standalone uninstaller with separate confirmation after child exit | `complete` |
| `sample-002` | Same game listed in two libraries at the same time, no unique target | `stillListed` |
| `sample-003` | Request cancelled, game still visible | `cancelled` |
| `sample-004` | Game missing from one library and listed in another | `moved` |
| `sample-005` | Client disappears after hand-off and observation times out | `unknown` |

1. Use fictional cases or approved, anonymized observations only. Keep real observations separate from simulations.
   Public format examples can inform a synthetic test. They do not establish how an installed client behaved.
2. Start a blank object outside Git. Substitute local labels before sharing. Leave out paths, account or product IDs,
   URLs, commands, credentials, manifests, logs and the label mapping. Do not copy raw records into the checker.
3. Review all values manually, especially the version. The checker rejects recognizable credential markers,
   but an arbitrary secret can look like a version. Run the first command above with your local file instead of the examples.
4. Hand off only the checked object outside Git and its destination task ID. Keep the schema number with the record.
   When evidence is incomplete, use `unknown`. If even a required field is missing or would require private information,
   report **insufficient data** and name the missing observation separately. Do not invent a value or extend the form.

A normalized timeline supplies no parser fixture. Opening a provider-specific format requires separate sanitized examples.
Withdrawing this tool leaves existing Steam behavior unchanged. Retain the schema number on earlier observations.
