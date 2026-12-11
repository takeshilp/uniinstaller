<!-- Owner's redesign specification, added to the plan on 2026-12-12 (roadmap row R, docs/next-plan.md). Copied verbatim from the owner's design output;
     reference renders (A-uni.png, dark-uni.png, glass-uni.png, Appearance.png, Design.html) stay outside the repo in
     C:\Users\theme\Documents\Codex\2026-12-12\d-5claude-uniinstaller\outputs. The project rules win where they differ: all UI strings in ui/strings.js,
     no change to uninstall, backup, access and recovery behaviour, the UI harness checks every screen. -->

# Uniinstaller — Windows interface design

**Purpose.** Help people identify an installed program, understand what removal would affect and review the remaining items before changing anything.

This specification describes the intended interface. Keep Russian UI copy and preserve the existing uninstall, backup, access and recovery rules. The names, sizes and dates shown in examples are illustrative.

## Programs workspace

At **1180 × 800 px**, keep navigation, the program list and the selected program visible together. The user can inspect several programs without leaving the list.

| Region | Placement and content |
| --- | --- |
| Navigation | Full-height 240 px sidebar. Place the peach **U** mark and **Uniinstaller** at the top. Anchor **Настройки** below a divider at the bottom. |
| Page heading | Start 28 px inside the workspace. Place **Программы** beside a count of the filtered results. Below it, show “Выберите программу, чтобы проверить остатки или начать удаление.” |
| Heading actions | Align **Выбрать несколько** and the icon-only **Обновить список** button to the right, in that order. The refresh tooltip includes F5. |
| Toolbar | One 40 px row beneath the heading. Arrange **Найти программу**, **Все источники**, **Показать скрытые** and **Сортировка** from left to right. Search takes the available width. |
| Results | Use the flexible center column, about 448 px wide. Keep a 22 px gap before the detail panel. Allow independent vertical scrolling. |
| Program details | A 414 px panel with 24 px horizontal padding. Keep the action area at the bottom and let longer content scroll into view. |

### Navigation and tools

Use 42 px navigation rows with a leading outline icon and a visible label. Give the active section a peach background and stronger text. Keep this order.

1. **Программы** lists installed software and packaged apps. Offer only applicable sources, including Windows, Store, Scoop and Chocolatey. Retain the application's existing package classifications.
2. **Автозагрузка** groups startup entries by origin. Show enabled state, command, associated program and any reason a change is blocked. Keep removal of broken entries separate from enabling and disabling.
3. **Расширения** groups browser extensions by browser and profile. Preserve the existing inspection and browser-management actions.
4. **История** supports search, reviewing an operation, restoring eligible items or an entire backup, and managing retained backups. Identify expired or deleted backups clearly.

Below the section list, add **Инструменты**. Use **Найти по окну**, **Остатки без программы**, **Отследить установку**, **Удалить по пути** and **Другие инструменты**. The last menu includes selection from open windows, **Кто ссылается на файл**, and CSV and HTML exports. Keep file references read-only and distinguish signature information from a safety verdict.

Keep rights status, application updates, data folders, Explorer integration and keyboard help accessible from **Настройки**. Its **Оформление** entry opens the title-bar appearance panel.

## Selecting a program

Use rows about 72 px high. The left group contains a 36 px application icon, a semibold name and the publisher below. Put the formatted size and a chevron at the right. Align separators with the text. Keep a generic icon and an explicit unknown value available when metadata is missing.

Highlight the selected row with a rounded peach fill and a 3 × 30 px leading stripe. Preserve the query, source, sorting and scroll offset while the selection changes. Offer sorting by name, size or installation date. Mark hidden and system entries explicitly and show their existing warnings.

Build the detail panel in this order.

1. A 60 px icon, program name and publisher.
2. Five aligned label/value rows for **Версия**, **Размер**, **Дата установки**, **Доступ** and **Источник**. Use approximately 42 px per row.
3. **Показать в папке** on the left and **Сведения** on the right. Put technical paths, identifiers, installer commands and package-specific information in the expanded view. Make long values selectable and copyable.
4. A short consequence statement above the buttons. For a standard desktop program use “Предпросмотр ничего не удаляет. Для запуска деинсталлятора понадобится подтверждение.”
5. The filled peach **Предпросмотр остатков** action on the left and the outlined red **Удалить…** action on the right. Both are 40 px high. Adapt actions and wording to the selected package and available permissions.

## Removal and recovery

| Step | What the interface must communicate |
| --- | --- |
| Preview | Keep the program identity visible. Explain that it is still installed. Group findings by type, show evidence and distinguish estimates from final findings. |
| Launch | Name the program, show what will run and warn that the native uninstaller may remove it immediately. Put initial focus on **Отмена**. For packaged apps, explain the Windows removal and backup path. |
| Waiting | Show the active program, the current stage and any action required in the external uninstaller. Wait for the process tree to finish before showing final findings. |
| Review | Group files, registry entries, shortcuts, settings, services and tasks. Show why each item was found and why an item is protected. Preserve evidence-based defaults. Leave settings, personal data and install-folder files unchecked by default. Keep other profiles read-only. |
| Apply | Summarize selected items before confirmation. Keep blocked items unavailable. For locked files, identify the holding process and offer only supported retry, close or restart options. |
| Result | Separate removed, skipped, failed and pending items. Link to the history record. Explain exactly which quarantined items can be restored. Reinstalling the program itself is a separate operation. |

**Multiple selection.** Replace row chevrons with checkboxes and show a count and ordered selection in the right panel. Let users review and reorder the queue before batch confirmation. Run uninstallers sequentially, retain individual leftover reviews and show the reason for any pause.

## Window sizes and states

At the **900 × 620 px** minimum, wrap the toolbar and compact the navigation before sacrificing legibility. If the panel can no longer fit, open program details as a focused view with **Назад**. Restore the selected row and scroll position on return. Keep confirmation actions reachable at enlarged text sizes.

- **Loading.** Show “Читаем список программ…” while keeping the surrounding structure stable.
- **No matches.** Show “Ничего не найдено” and **Сбросить фильтры**. Clear stale details and removal actions.
- **Partial or failed scan.** Retain available results, identify the missing source and offer **Повторить**. Show access limitations before launching an operation.
- **Keyboard.** Ctrl+F focuses search, F5 refreshes, arrow keys move through rows, Enter opens details, Space marks an item and Escape dismisses the active layer. Retain existing shortcuts for queue ordering, group selection and navigation. Delete always follows the normal confirmation flow.

## Appearance

Place an 18 px outline palette icon in a 36 × 32 px button at the right end of the 38 px title bar. Give it the tooltip and accessible name **Оформление**. A thin vertical divider separates it from the standard Windows minimize, maximize or restore, and close controls. Keep the remaining title bar draggable.

Open a popover directly below the palette, aligned to its right edge. Use a maximum width of 380 px, an 8 px minimum window inset, 18 px horizontal padding and a 17 px corner radius. Put **Оформление** and a close button on the first line. Show exactly three labeled window thumbnails in one row with 12 px gaps. Mark the current theme with a double outline, a checkmark and an accessible selected state.

| Theme | Surface treatment |
| --- | --- |
| **Светлая** | Default on first launch. Warm ivory workspace, pale peach navigation, a subtle apricot glow at the top right and a cream detail panel. |
| **Тёмная** | Opaque warm charcoal workspace with cocoa panels, ivory text and muted peach highlights. Keep primary button text dark. |
| **Прозрачная** | Frosted ivory background over soft apricot, cream and dusty rose. Keep text, icons, dialogs and actions legible over the backdrop. |

Only **Прозрачная** shows **Прозрачность фона**. Display the current percentage beside the label. Start at 45%, with a range of 10–65% in steps of 5 percentage points. At 45% transparency, the ivory layer has 55% opacity. Apply transparency to the background layer alone. Preserve the last value when leaving this theme.

Apply changes immediately without losing selection, scroll position or work in progress. Save the choice in this application's own preferences. Close on Escape, outside click or the close button and return keyboard focus to the palette.

### Color values

Hex values use sRGB. The final pair in an eight-digit value sets alpha.

| Role | Светлая | Тёмная | Прозрачная |
| --- | --- | --- | --- |
| Workspace | `#FFFDFB` | `#211E1D` | `#FFFBF6` at the chosen opacity |
| Sidebar | `#FCF1EB` | `#292422` | `#FFF5EF66` |
| Detail panel | `#FCF5F0` | `#2D2826` | `#FFFDFA8A` |
| Input surface | `#FFFEFD` | `#302B29` | `#FFFEFAAD` |
| Main text | `#302623` | `#FFF8F4` | `#2E211E` |
| Secondary text | `#675751` | `#D0C2BA` | `#57443D` |
| Links and active labels | `#8D4127` | `#FFC8AC` | `#773319` |
| Selected row | `#FFE1CE` | `#51392F` | `#FFDAC1ED` |
| Primary fill | `#FFC4A5` | `#FFC2A3` | `#FFC4A5` |
| Primary label | `#4A281E` | `#43251A` | `#4A281E` |
| Destructive label | `#A22834` | `#FFACAC` | `#A22834` |
| Success | `#276247` | `#A8E0B9` | `#276247` |

Give primary buttons a gentle 145° gradient from `#FFD6BF` to the primary fill at 78%. Use a restrained warm outline for secondary buttons. Reserve red for destructive actions and errors. Pair every status color with words or a distinct icon.

The transparent reference uses a simulated backdrop with a 32 px blur. Layer a peach glow at the upper right, apricot at the lower left and dusty rose at the lower right over a cream center. A gradient fallback should preserve the same hierarchy where Windows cannot provide background blur.

### Type, spacing and input

- Use Segoe UI Variable Text with Segoe UI and system sans-serif fallbacks. Use a 30 px semibold page title, 21 px detail title, 15 px row names, 14 px controls and body copy, 13 px metadata and 12 px section labels.
- Use a 4 px spacing grid. Allow 8–12 px between controls and 20–28 px between major regions. Use radii of 8 px for controls, 10 px for list rows and 16 px for the detail panel.
- Show a 2 px focus outline distinct from selection. Keep the normal tab order, meaningful accessible names and keyboard access to icon-only actions. Support Windows contrast themes and reduced motion.
- Verify at least 4.5:1 contrast for body text and 3:1 for essential control boundaries and focus indicators. Check the actual composite background at both transparency limits. Strengthen the local surface if needed.

## Verification before implementation sign-off

- Check the default and minimum window sizes at 100%, 125%, 150% and 200% scaling. Include long paths, missing icons, packaged software and hidden system entries.
- Verify that selection and filtering survive theme changes, preview and return from history. Check all three themes with keyboard-only navigation.
- Test cancellation, partial failure, locked items, interrupted batches and recovery using fixtures or the project sandbox. Keep real uninstall, cleanup and restore operations out of visual testing.
