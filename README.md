# TxtDeck

A very light Windows notes dashboard over plain text files. It never stores your notes anywhere else:
files stay where they are, open in Notepad (or your default editor), and everything TxtDeck adds
(categories, tags, colors) lives in one hidden `.txtdeck.json` in your primary folder.

## Build (Windows)
Push to GitHub and run the **build** workflow (`.github/workflows/build.yml`), or locally:
`cargo build --release` -> `target/release/txtdeck.exe` (one portable file).

## Views (each one is a dockable tab)
- **Cards**, **Cloud** (3D) and **List**, plus **Folders**, **Search & filters** and **Details**.
- Drag any tab's title next to, above or below another panel, or out of the window to float it.
  The **Window** menu lists every tab so closed ones come back; *Reset layout* restores the default.

## Cloud
- Left-drag rotates without limit (no pole). Preferences chooses whether it turns around the point you
  pressed or around the middle of the scene. Right-drag pans, scroll zooms.
- Clouds nest: a sub-folder (or sub-category, written `Parent/Child`) sits inside its parent.
  *Folders / Categories* switches live; every point glides to its new place and links stay drawn.
- Placement inside a cloud (Preferences > Cloud file placement): linked files cluster, newest in the
  middle, or an even spiral.
- Point color = category (or a color you picked); each tag adds a moving sheen in the tag's color.
- **Right-click** a point, link, cloud or empty space: open, delete (Recycle Bin), new file/folder/category,
  change point / link / category / tag / cloud colors.
- **Move things:** hold the left button on a point or cloud, then also press the right button and drag.
  The cloud under the cursor lights up. Release to drop: in Folder mode the real file or folder moves on disk,
  in Category mode the category changes.

## Links
Link files from the Details panel. TxtDeck writes them as one line of `[[links]]` at the top of the file,
followed by two newlines and the original text. Links you typed in the text are never touched.

## Edit menu
Undo / redo (Ctrl+Z, Ctrl+Y) cover tags, categories, colors, links, moves and deletes, up to 25 steps.

## Preferences
After-open behavior, Dark/Light, rescan period, rotation pivot, placement mode, and **Animation**:
presets plus a Bezier curve editor where you can save your own curves.

## Look
Accent color is Malachite `#0BDA51`. The app icon is `assets/icon.ico` (embedded in the .exe by `build.rs` on Windows)
and `assets/icon64.rgba` (the window/taskbar icon while running).
