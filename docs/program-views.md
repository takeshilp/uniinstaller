# Saved program views

0.20 F-2, local development. Open **Программы → Фильтры**. The editor starts with the current
search and source. Its count tracks the draft, even while package sizes arrive. The program list
changes only on **Применить**. Escape cancels the draft and returns focus to the filter button.
The summary above the list shows additional conditions and offers **Сбросить фильтры**.

## What matches

All conditions intersect. Search still covers display name, publisher and the additional framework
fields. Source uses the same rules as the toolbar. Hidden entries are a separate session choice.

| Quick choice | Rule |
| --- | --- |
| Изменились недавно | The last 30 local calendar days including today. The date selector also offers 7 and 90 days. |
| Большие программы | At least 1 GiB. Additional choices start at 100 MiB and 10 GiB. |
| Несколько версий | Members with a known version in a group with two or more distinct reported versions. |
| Нет деинсталлятора | A positive result from the existing [missing executable check](force.md). A blank command, a failed read or a missing drive is insufficient. |

`InstallDate` and the package's local installation day are observations. Some installers update the date
and others leave the original date in place. Use [two manual snapshots](snapshots.md) to compare
versions and locations. A rolling window is recalculated when the view is evaluated. There is no timer.
Dates must be valid `YYYYMMDD` values up to today. Calendar arithmetic avoids daylight-saving offsets.
An impossible, missing or future date belongs to **Дата неизвестна**. Unknown dates sort last both ways.

Sizes use the registry estimate in KiB or the measured package size for that full name and installation
path. Zero is known. Missing values match **Размер неизвестен** and never meet a threshold. A note
marks a pending read. New evidence can move a row out of this view, in which case its card closes.
A superseded read cannot supply measurements or missing-file markers to a newer inventory.

Version groups use the whole current inventory before further filtering. Store packages share a family,
manager-only entries share a tool and package ID, and other desktop entries require both a matching
publisher and name. Desktop matching folds case and whitespace and can strip a complete dotted suffix
that agrees with the row's version. It keeps editions, architectures and isolated year suffixes.
A result is a search hint. An older version may still be required by another program.

## Storage and safety

Choose **Новое представление**, enter a name and use **Сохранить**. To reuse a view, choose it under
**Мои представления**, check the conditions and apply. **Обновить** replaces that entry, including
a changed name. Removing a saved view has its own confirmation. Saving and deleting take effect
immediately even if the draft is then cancelled. A storage failure leaves the draft usable.

`ui/filters.js` reads the local WebView profile's `uni-views-v1` only when the editor opens. It stores
a JSON array of `{ name, filters }`. The only filter keys are `query`, `source`, `age`, `size`, `multiple`
and `missing`. Names and queries are local plain text. Both load and save build fresh records from this
allow-list. Bad entries, extra fields and duplicate names cannot inject options into the application.
See [bounds](shortcuts-gui.md#program-views).

There is no automatic activation after restart. View records contain no row IDs, selection, queue,
confirmation, hidden visibility, plan, helper state or operation. Manual ticks already made in a live
queue stay with that queue. They are never recreated by a view. The independent `uni-sort` preference
still owns ordering. The existing detailed list exports follow the current filtered order. Views do not
restrict a new snapshot or [diagnostic report](diagnostics.md).

## Checks

```powershell
node --test tools/ui-harness/filters.test.mjs tools/ui-harness/programs.test.mjs
python -B tools/ui-harness/selftest.py views20sb views20safesb views20latesb
```

The Node checks cover calendar and size boundaries, grouping, indexing and hostile records.
The Edge tests exercise save, reuse, rename, delete, F5, keyboard focus, denied writes, a pending size,
stale generations, a missing executable and the absence of operation calls. The timing page uses the
same fresh filter state as a real launch.

On 2026-12-26 a seeded `npm run tauri dev` window showed 16 test programs. A named search narrowed
the list to one row. Both a page reload and a full application restart with the same WebView2 profile
started unfiltered without ticks. Selecting the saved view returned the same one row. No real installed
program was acted on.
