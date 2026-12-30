# TxtDeck

A very light Windows dashboard for a folder of plain text files. Tag, categorize, search and
link them; double-click (or press Enter) and the file opens in Notepad / your default editor.

## Get the .exe
Option A (no setup): push this folder to a GitHub repo, open Actions > "Build Windows exe" > Run workflow,
then download the `TxtDeck-windows` artifact (`txtdeck.exe`).

Option B (local): install Rust from https://rustup.rs, then
    cargo build --release
The exe is `target\release\txtdeck.exe`. It is one portable file; pin it to the taskbar directly.

## Use
- First start: choose or drop your notes folder (one root, real folders on disk).
- Tags and categories are stored in a hidden `.txtdeck.json` in that root. Your .txt files are never modified.
- Link files by writing `[[File Name]]` (also `[[File|alias]]`, `[[File#heading]]`) inside any text file.
- Ctrl+K search (names, tags and file contents). Esc clears. Enter opens the selected file.
- Cloud view: drag to rotate, scroll to zoom, hover anything for details, click a tag to light up its files.
- Settings are saved in `txtdeck-settings.json` beside the exe (or `%APPDATA%\TxtDeck`). Override with env var `TXTDECK_CONFIG`.

## Status
Developed and tested on Linux (12 unit tests, UI screenshots under a virtual display).
The Windows-only code (folder picker, opening via Windows, send-to-back, hidden attribute) has not been run on Windows.
