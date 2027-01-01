<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Notes: Organize and find local notes by topic"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Notes</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Notes/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Notes/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Notes/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Notes/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#organize-and-find-notes">Organize and find notes</a> &middot; <a href="#keyboard-shortcuts">Shortcuts</a> &middot; <a href="#storage-privacy-and-recovery">Privacy</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Notes/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

A local, autosaving notebook for Windows. Keep a single searchable library of plain text and Markdown notes, organized into notebooks and tags. No account, service or internet connection is needed.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Notes/releases/latest/download/Notes-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Notes/releases/latest/download/Notes-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Notes/releases/latest/download/Notes-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Notes/releases/latest/download/Notes-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Notes** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Notes.exe`. Keep `rusty-notes-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Notes.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Notes-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Notes/releases/latest/download/SHA256SUMS.txt) from the same release.

Use Windows 10 or 11 with a current OpenGL-capable graphics driver. No administrator privileges are required.

Select **New note**, type a title, then press Enter to write. The first notebook is **Inbox**. **Saved locally** means the latest edits have reached disk.

## Organize and find notes

- **Notebooks** creates, opens and renames notebooks. Use the picker above a note to move it. Empty notebooks other than Inbox can be removed; notes still in Trash count as contents.
- Type comma-separated **Tags**. Under **All notes** or **Pinned**, check one or more notebooks, choose a tag and search. Search ignores case and matches all space-separated terms across title, body, notebook and tags. Tag filtering matches a complete tag. **Reset** clears filters.
- Pin important notes to keep them first. Sort by last edit, title or creation date. An edit that stops matching a filter stays open until you change the selection or filters.
- **New note** uses a single selected notebook, otherwise Inbox. A new note in **Pinned** is pinned, and a selected tag is applied in active views.
- The trash button moves a note to **Trash**, where it remains read-only without automatic expiry. **Restore** keeps its notebook, tags and pin. **Delete forever** requires confirmation. Existing backups may still contain deleted notes.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| Ctrl+N / Ctrl+Shift+N | New note / new notebook |
| Ctrl+F / Esc in search | Focus search / clear query |
| Ctrl+Page Up / Ctrl+Page Down | Previous / next result |
| Ctrl+P | Pin or unpin |
| Ctrl+I / Ctrl+E | Import files / export current note |
| Ctrl+S | Save now or retry a failed save |
| Ctrl+Z / Ctrl+Y | Undo / redo in the active text field |
| Ctrl+B | Collapse or expand the sidebar |

## Transfer and backup

- **Import** or drop up to 32 UTF-8 files (`.txt`, `.md`, `.markdown`, `.mkd`, `.mdown`), then choose a notebook. The file stem becomes the title. The entire body is retained, with a leading UTF-8 BOM removed and line endings normalized to LF. Originals are never edited. Each import creates new notes; an invalid batch adds none.
- **Export** writes a new UTF-8 `.txt` or `.md` file. Choose whether to prepend the title (a heading for Markdown). The body is stored as written, not converted to rich text. Single-note exports do not include tags, pins or notebook information. Existing files are never overwritten.
- **Library → Save separate copy** writes a new JSON backup outside the live folder, including current edits, all notebooks, tags, pins and Trash. To restore a backup manually, close Notes, make a safe copy of the live files, then copy the backup into the live folder as `notes.json` and reopen Notes.

## Storage, privacy and recovery

The portable executable keeps data under `%LOCALAPPDATA%\Rusty\Notes.WinUI`, not beside the ZIP. `notes.json` is the live library and `notes.previous.json` is the previous verified snapshot. The first save seeds both. This folder also holds appearance settings and the single-instance lock. Files and exports are **unencrypted**; protect this folder and any copies. Notes does not sync, render remote resources, execute Markdown or send note contents anywhere.

Autosave runs in the background after a short pause (350 ms) or about every two seconds while typing. It stages and flushes a local file before replacing the live copy. Closing waits for pending changes. A crash or power loss can still lose the latest pending edits. Only one instance runs at once; do not edit or synchronize the data files while Notes is open.

If saving fails or the live file changes externally, Notes keeps the edits in memory. Use **Details**, **Retry save** or **Save separate copy** before closing. If the live file is missing or invalid at startup, Notes offers recovery from a valid previous copy. It archives a damaged original as `notes-damaged-<timestamp>.json` before restoration. If neither file is usable, Notes shows the folder and a retry option instead of silently starting over.

Limits: 2,000 notes including Trash, 64 notebooks including Inbox, 12 MiB of combined titles, tags and bodies, 256 KiB per note body or imported file. Titles allow 160 characters, notebook names 48 and tags 256 per note. Library JSON is limited to 32 MiB. Binary files, symbolic links, attachments and rich-text formatting are not supported.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Notes.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Notes.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyNotes.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Notes.exe` in the build output. Keep `rusty-notes-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use current stable Rust for MSVC, Visual Studio C++ Build Tools, Windows SDK (including `rc.exe`) and PowerShell. Install the Rust target and MSVC libraries for each selected architecture. From this folder:

```powershell
cargo test --locked
.\release.ps1 -Architecture x64
.\release.ps1 -Architecture arm64
```

The release script checks formatting and lints, runs native tests (cross-compiles tests for the other architecture), and writes portable packages to `dist`.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
