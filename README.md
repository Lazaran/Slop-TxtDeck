# TxtDeck

A very light Windows notes dashboard over plain text files. It never stores your notes anywhere else:
files stay where they are, open in Notepad (or your default editor), and everything TxtDeck adds
(categories, tags, colors) lives in one hidden `.txtdeck.json` in your primary folder.

## Build (Windows)
Push to GitHub and run the **build** workflow (`.github/workflows/build.yml`), or locally:
`cargo build --release` -> `target/release/txtdeck.exe` (one portable file).

## Views (each one is a dockable tab)
- **Cards**, **Cloud** (3D) and **List**, plus **Folders**, **Search & filters** and **Details**.
- Drag any tab's title next to, above or below another panel to re-dock it. Drag it out past the edge of the window, or
  right-click the tab and choose *Move to a new window*, to give it a real window of its own (any monitor).
  Right-click a tab to move it to another window or back to the main one; closing a window sends its tabs home.
  The **Window** menu lists every tab so closed ones come back; *Reset layout* restores the default.

## Cloud
- Left-drag rotates without limit (no pole). Preferences chooses whether it turns around the point you
  pressed or around the middle of the scene. Right-drag pans, scroll zooms.
- Clouds nest: a sub-folder (or sub-category, written `Parent/Child`) sits inside its parent.
  *Folders / Categories* switches live; every point glides to its new place and links stay drawn.
- Placement inside a cloud (Preferences > Cloud file placement): linked files cluster, newest in the
  middle, or an even spiral.
- Point color = category (or a color you picked); each tag adds a drifting band across the point at its own angle, in that tag's own color only,
  drawn by a small GPU shader (with a painted fallback if the driver can't run it).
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

## Right-click menu
One menu for a file in Cloud, Cards and List: open, rename, category, tags (tick any existing tag or add one), links
(add, remove, see counts), colors, delete. The List view also has a Links column and keeps parent folders pinned
at the top while you scroll.

## Motion
Everything that changes glides along your Animation curve: the cloud regrouping, dimming and lighting, colors,
card and row highlights, folder open/close in the List, tabs fading in, the theme switch and the view reset.

## Rename and undo
Right-click a file or folder (sidebar, List, Cloud) and choose **Rename…**; cloud groups in category mode rename the
category. Renaming a file rewrites `[[links]]` to it in other files; renaming a folder rewrites links that use the
folder's path. Edit > Undo / Redo (Ctrl+Z / Ctrl+Y) covers every change made in the app: tags, categories, colors,
links, renames, moves, new files and folders, and deletes (the file's text is put back; the Recycle Bin keeps its own
copy). Undoing or redoing a move flies the points to their places in the Cloud, like a drag does.

## Notes for builders
`vendor/egui_dock` is egui_dock 0.23 with one change: the 2 px strip it draws under the active tab is removed.

## If a window misbehaves
TxtDeck writes warnings and window events to `txtdeck.log`, next to its settings file (`txtdeck-settings.json`, which sits
beside the .exe when that folder is writable). Send that file along with a description of what you see.

## Round 6

- **Preferences → Cloud points & hover:** point size (0.5–5×, default 2×) and hover delay (0–8 s, default 2 s) for the cloud's name/tag pills.
- **Smooth moves:** points and clouds now glide in straight lines from old to new place instead of shrinking and growing.
- **List view drag-move:** hold the left button on a file or folder, press the right button too, and drop it on a folder row.
- **Every window is the same:** each OS window has the File / Edit / Preferences / Window menu bar and status bar. Closing a window sends its tabs back to the main window. Drag a tab out of any window and release it over another TxtDeck window to dock it there (empty space makes a new window). Right-click a tab for "Close tab" and "Move to…".
- **Tabs:** compact rounded rectangles, no close or collapse buttons; right-click a tab to close it. Margins around panes are much tighter.
- **Tags & categories manager** (Window menu, or "Open manager" in a Category/Tags submenu; hidden by default): recolor, rename (an existing name merges), delete. Deleting a category makes its files Uncategorized and moves its sub-categories up one level. All of it is undoable.
- **Tag menu:** right-click a tag on a card, list row, in Details or in the filter bar for Rename…, Change color…, Delete tag, Open manager.

## Round 7

- **Cloud points** grow gently with zoom (square root of the zoom), so zooming out is less crowded and zooming in is easier to see. The base size is still Preferences > Cloud points.
- **List view sorting:** click any column title (Name, Category, Tags, Links, Created); click again to reverse. An arrow shows the direction.
- **List drag-move fixed:** in the List view, moving a file or folder now always moves the real file/folder on disk, whatever "Clouds by" is set to. (Before, it re-categorized when Cloud grouping was Categories.)
- **Star dust** drifts through the cloud space (amount set per theme).
- **Themes:** Preferences > Theme lists Classic, Classic Light, Neon Retro and your own; "Theme manager…" edits every color and the cloud look (glow, shimmer strength/speed, sphere opacity, star dust, neon edges, scan-lines), with Save, Duplicate, Delete, Export/Import (.json files in the `themes` folder beside the settings file, or drop a file onto the manager), and "Save current style as default theme" / "Reset to default theme".
- **Tags & categories manager:** painted pencil, cross and plus icons; deleting a tag or category asks you to type its name first.

## Round 8

- Delete confirmations read: Type "name" to confirm.
- **Clouds** are now shaded, fuzzy glass balls: denser in the middle, a glowing soft rim, no hard outline, and a light fixed in the world, so the highlight slides across as you rotate. Three faint rings turn with each cloud so it reads as a ball. Same in every theme.
- **Skybox** replaces the star dust: far-away stars, a faint band of galaxy light and a few galaxy clusters that only rotate with the view (no zoom or pan parallax), so they never hide a point or cloud. Theme slider: "Sky: stars & galaxies".
- **Search & filters:** click several categories and several tags. Categories: files in any selected category show. Tags: files with any selected tag light up.
- **Hover delays:** separate sliders under Preferences > Cloud points & hover for a point's name (0.25 s), its tags (0.25 s) and a cloud's info menu (2 s).
- **Points glide** from where they were to where they end up, like clouds do (they used to start at the drop spot).
- **List view:** right-click a folder > Delete folder… (contents move up into the parent, clashing names are numbered, one Ctrl+Z undoes it). Click, Shift-click (range) and Ctrl-click (add/remove) select files; Ctrl+A selects all, Delete deletes, Esc clears. Hold left + press right moves the whole selection onto a folder. Right-click the selection for batch actions: Category, Add/Remove tag, Color, Move to folder, Copy links, Delete.
- **Zoom** goes twice as deep (up to 16×).

## Round 9

- **Name clashes when moving:** moving files or folders (Cloud, List, or the batch "Move all to folder") into a folder that already has the same name keeps both and numbers the newcomer: `Notes (2).txt`, `Projects (2)`. A popup lists every rename first ("Move and rename" / "Cancel"). A batch shows one popup; items that clash with each other are numbered too. One Ctrl+Z undoes the whole move. Without a clash it just moves.
- **Details > Tags** is a dropdown like Category: tick any tag, or type a new one at the top. Under it, only this file's tags show as chips (click lights them up, right-click for the tag menu).
- **Tag shimmer:** one band per point, sweeping at the old speed. Its color slides through all of the point's tag colors, so it is easy to tell from the base color. Then the point rests for a random 0.5-1 s before its next sweep. Every point has its own clock.
- **Skybox** is now the cube map `assets/sky/*.png` (neon flames nebula), drawn far away: the sky turns at about a third of the camera's turn. Black is transparent, so it works on light themes too. Slider: "Sky: stars & galaxies" is its strength.
- **Clouds glide** when moved into or out of other clouds (Folders and Categories). Points keep their glide.
- **List view:** only the little arrow opens or closes a folder. Clicking the row just selects it.
- **Context menus:** egui closed a menu on any click, which is why clicking a text box or anything in a submenu shut everything. Menus now close only on a click outside them (or after an action). Tag ticks stay open so you can apply several.
