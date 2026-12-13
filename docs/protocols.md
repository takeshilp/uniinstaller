# Protocol keys, ProgID keys and extension keys (registry recall, slices 1 and 1b)

## What it is
Until 0.4.1 the scan offered only the `shell` key of a dangling file type (docs/handlers.md). What Termius, Antigravity and an Electron-style app leave
behind is the whole registration: the protocol key (`HKCU\Software\Classes\termius`, `URL:termius`, `URL Protocol`, `DefaultIcon`, `shell`), the ProgID
key and the extension key that names it. Windows keeps listing a protocol or a file type with no program behind it. This item offers those keys whole,
in the group `Handlers` ("Связи с файлами и ссылками" in the GUI), preselected like every unblocked row (D1). Apply deletes a key with a registry backup, restore puts it back.
Code: `safety::type_base`, `ext_base`, `system_scheme`, `SYSTEM_EXTS`; `references::type_problem`, `type_values_problem`, `icon_file`,
`package_declares`, `ext_problem`; section K2 and K2b of `scan.rs`; `ops::restore_handler`, `is_assoc_key`, `assoc_changed`.
Tests: `crates/core/tests/file_types.rs`, `safety.rs` (`type_shapes`, `system_scheme_table`), unit tables in `references.rs`.

## Measured (2026-12-07, owner's machine, read only)
- Protocol keys (`URL Protocol` value, top level of Classes): HKCU 121, HKLM 127. **83 HKCU keys are bare** (only `URL Protocol` and a default, no
  subkey); 78 of them are declared by an installed package in `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\
  Repository\Packages\<pkg>\<app>\Capabilities\URLAssociations` (162 packages, 81 schemes, 42 ms). So **a bare protocol key looks exactly like a
  package's registration and is never offered on its own**; a key is offered only with a dangling `shell`.
- The leftovers: `termius`, `antigravity`, `ssh` (HKCU) = `(Default) URL:<name>`, `URL Protocol`, `shell\open\command` = `"<removed exe>" "%1"`. No
  `DefaultIcon`, no HKLM twin. The 38 HKCU protocol keys with a shell have defaults of any wording (`URL:Discord Protocol`, `AcTools Content Manager`),
  so the default text is not judged. Extra values on third-party keys: `UseOriginalUrlEncoding`, `InstallScope`. DefaultIcon forms: `C:\x.exe,0`,
  `"C:\x.exe",-1`, `"C:\x.exe,1"` and bare names (`steam.exe`).
- Windows' own HKLM protocols carry `FriendlyTypeName`, `Source Filter`, `ShellFolder`, `Application`, `CLSID` and commands in Windows folders: the
  rules refuse them anyway, and well-known schemes are refused by name on top.

## The unit and the shape
`type_base`: `<Classes root>\<one name>`, not an extension, not one of the `handler_base` refusals (`clsid`, `wow6432node`, `applications`,
`systemfileassociations`, `*`, `directory`, `folder`, `drive`, `allfilesystemobjects`, `desktopbackground`, `unknown`). `ext_base`: `<root>\.<ext>`,
not in `SYSTEM_EXTS` (`exe com bat cmd lnk pif scr cpl dll sys msi msp ps1 vbs vbe js jse wsf wsh reg url inf hta msc`). A default value of an
`ext_base` key (`Target::RegValue { name: "" }`) is a shape too. The shape only lifts the generic block; the content rules below run in
`scan::evaluate` and again at apply.

## Rules (`references::type_problem`, read only, every read error is `Unverifiable`)
A key with `URL Protocol` is judged as a protocol, any other as a ProgID.
1. **Protocol only:** the name is not a well-known scheme (`SYSTEM_SCHEMES` plus every `ms-` name): `ProtectedRegistry`; such a key gives only its shell.
2. **Values:** the default (text), `URL Protocol` (REG_SZ), `EditFlags` (DWORD or binary), `UseOriginalUrlEncoding` (DWORD) for a protocol; the default,
   `FriendlyTypeName` (text not starting with `@`) and `EditFlags` for a ProgID. Anything else: `Unsupported` "the key holds other settings".
   Subkeys: only `shell` and `DefaultIcon`; no `shell` is `Unsupported` "no command" (bare keys are packages' registrations).
3. **Shell:** `shell_problem` (docs/handlers.md rules 1 and 2), returned as is.
4. **DefaultIcon**, when present: no subkey, no named value; its default (HKLM: `user_dependent_block`) names, through `icon_file` (quotes and a trailing
   `,<int>` dropped), a full path inside the program's folder, existing or not. A bare name is `Unsupported`; a Windows component folder is
   `ProtectedPath`; outside the folder is `SharedWithOtherApp`.
5. **Protocol only:** no package of this user declares the scheme (`package_declares`): `SharedWithOtherApp`.
6. **The other Classes root:** the same name is absent, or passes 2-4 too (a live twin is another registration: `SharedWithOtherApp`).
7. **HKLM:** the key and its `DefaultIcon` are not owned by TrustedInstaller.
Anything that fails: the shell row, exactly as before (`scan.rs` K2 keeps the whole key only when `make` gives it no block).

## The extension side (`references::ext_problem`)
Seeded by K2b: for every ProgID offered whole, every top-level `.ext` key of every Classes root whose default names it (case-insensitive).
- The default `P` must be a plain name (`type_base`); in every root `P` is absent or passes `type_problem` (else `SharedWithOtherApp` "still has commands").
- **Whole key** when the key holds only its default and an `OpenWithProgids` that lists only `P`, and the same extension in another root is absent or names `P`.
- **Otherwise only its default value** (`Target::RegValue { key, name: "" }`): the key, `OpenWithProgids`, `Content Type`, `PerceivedType` and other
  programs' values stay. A value's restore writes only into an existing key and only when the value is absent (`restore_registry`).
- HKLM: not owned by TrustedInstaller. System extensions are never a shape.
- Never touched: `FileExts\.ext\UserChoice` (hashed, Windows-protected), `OpenWithProgids` values in other extensions,
  `ApplicationAssociationToasts`, `UrlAssociations\<scheme>\UserChoice`.

## Apply and restore
Same machinery as the handler shell: `registry::capture` backup (`Ident::Key`), `same_ident` revalidation, `registry::delete_key`. `restore_one` sends keys
through `restore_handler` (an existing key that equals the backup is `Restored`, a different one is `Conflict`, a partial one after a failed delete is
merged); the Classes root always exists, so a protocol key is recreated. Explorer is told about the change once per call outside the sandbox
(`assoc_changed`). Rights: an HKLM key goes through the protected store and the helper like every machine-wide item; HKCU needs none.

## Shortcuts
See docs/shortcuts-scan.md "Protocols and file types". In short: a key with other values, subkeys, a bare icon name, a live twin or a package that
declares its scheme falls back to its shell; a blocked key is not listed; `package_declares` reads the current user's repository only;
`SYSTEM_SCHEMES` is a fixed list; an extension that cannot go whole loses only its default value.
