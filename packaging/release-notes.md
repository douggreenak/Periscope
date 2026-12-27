A fast viewer for every kind of file, with a native interface on each system.

## New in 1.2.0

- **Edit documents and spreadsheets.** Press the pencil (Ctrl+Shift+E, ⇧⌘E on a Mac) to change
  cells in XLSX, XLSM, ODS, CSV and TSV files, words in DOCX, DOCM and ODT files, and any text
  file. Nothing is written until you press Save, and a copy of the file as it was is kept.
  Macros, charts, pivot tables, comments and formatting are left as they were. Changes that could
  damage a file are refused.

## New in 1.1.0

- **Spreadsheets are shown as spreadsheets.** XLSX, XLS, XLSB, ODS, CSV and TSV files open as a
  grid with sheet tabs, and you can pick cells and copy them.
- **Documents are set out instead of shown as their source.** Markdown, web pages, Word (DOCX),
  OpenDocument text and EPUB books have headings, lists, tables and bold and italic. Ctrl+U
  (⌥⌘U on a Mac) shows the source.

## New in 1.0.2

- **You are told about updates even if Periscope stays open.** It used to look only when it
  started. It now looks again each day, without interrupting a slideshow or full screen.

## New in 1.0.1

Speed and memory.

- **Animations and SVG drawings appear far sooner.** The first frame of a large GIF, PNG or WebP
  animation is up in a hundredth of a second or so, not after a second or two, and their
  thumbnails too.
- **Linux: large photos no longer freeze the window** for a moment as you stop on them. This
  matters most without a graphics card.
- **Linux: HEIC and AVIF use much less memory**, about half at the worst, and going back to one you
  have just seen is instant.
- **Linux: fixed a crash** after a few hundred videos or sounds in one sitting.
- Still so on Linux: each video or sound opened keeps about 12 MB of memory until Periscope
  closes. It is in the system's media player.

## New in 1.0

The first stable release.

- **Easier to pick up.** A welcome page with buttons to open a file or a folder, a plain page with
  what to do next when a file cannot be shown, and a readable list of keys (F1, or ? on a Mac).
- **Tidier**: shorter menus, real file icons for what has no picture, and details that begin with the
  kind of file, its date and its folder.
- **MKV and WebM play on macOS**, and RealMedia, DSD and others on every system. Periscope makes a
  copy that your system can play, with FFmpeg. If it is not installed, it offers to download it once.
- **BPG** pictures and **ARRI** camera files. Outlook 2013 and later `.ost` files are read too, though
  no real one was at hand to test with.
- **Windows: fixed a crash at start** that could strike in folders with videos.
- Linux: moving the mouse over the row of thumbnails no longer moves the highlight, and the file on
  screen stays in the middle of the row.
- macOS: the window remembers its place.

Known: on Linux, about 10 MB of memory stays in use for every video opened, until Periscope closes.

## New in 0.9.1

- **Early Canon (CRW)** files open at full size. Those of some PowerShots came up as grey noise.
- **Minolta (MRW)** files open at full size, not as the camera's 640x480 preview.
- KTX2 textures with a single channel.
- Linux says in plain words when the system cannot play a video or sound, instead of staying black.

## New in 0.9

- **The keys you know** from Finder, Explorer and GNOME Files: copy, move, paste, duplicate, new
  folder, trash, undo, back and forward, go to folder, find, hidden files.
  [The list](https://github.com/douggreenak/Periscope#keys). F5 now lists the folder again;
  S still starts the slideshow.
- On a Mac, Return now renames, as in Finder. ⌘↓, Space or a double click opens.
- **Right-click** a picture, the row of thumbnails or the grid for the same commands. In the grid
  several files can be highlighted at once.
- **Open in the default program**, a new button in the top bar.
- **Settings**, where you can make Periscope the default for kinds of files or single types, and
  give them back.
- **macOS: Replace Quick Look**. Space in Finder opens the file in Periscope. Off unless you turn it
  on, and one click turns it off.
- **macOS: Full Disk Access** is offered once, so that going through folders does not bring up a
  question for each. The app now has a lasting signature, so what you allow survives updates.
- **Windows: "Open in Periscope"** on right-clicking a file or folder in Explorer (under *Show more
  options* on Windows 11). Settings turns it off.
- **Faster**: Radiance HDR and farbfeld pictures open four to seven times sooner, OpenEXR twice as
  fast, and RAW files without a preview inside show something in about a third of the time.
- **Windows: no more freezing** for a second or more on leaving a video that is still opening or
  cannot be played.
- **Videos have thumbnails** on macOS and Linux too, on Linux where FFmpeg is installed or the file
  manager has made one.
- **TIFF** with a palette, with 2, 4, 10 or 12 bits, or packed with Zstandard, and bitmaps without
  a file header.
- **Text in very long lines** opens at once, and JSON written in one line is indented.
- On computers with less than 16 GB of memory, Periscope keeps fewer pictures ready.
- macOS says so when it can play only the sound of a video, instead of staying black.

## New in 0.8

- **Export** in the top bar (Ctrl+E, ⌘E) saves the file on screen in another format of its kind,
  in the folder being viewed or one you choose. The original is never changed, and no file is
  ever replaced.
  - Pictures: JPEG, PNG, WebP, AVIF, JPEG XL, TIFF, GIF, PDF, Photoshop, icons and more.
  - Video, sound and subtitles, using FFmpeg. If it is not installed, Periscope offers to
    download it once (19 to 30 MB).
  - 3D models, drawings, tables, fonts and archives. Documents export their words only.

## New in 0.7

- **JPEG XR**, which Windows uses for HDR screenshots, **DjVu** books, **PaintTool SAI** drawings,
  classic Mac pictures, WordPerfect graphics and Flash files, which show as a still.
- **Laser scans and scenes**: LAZ, E57, Alembic, binary USD and USDZ. Binary G-code too.
- **Comics** packed as 7z, or as RAR with compression.
- **Outlook mailboxes** show their folders and messages.
- Cinema 4D previews, and what can be told of JT, Creo, Parasolid and Maya files.
- More game textures: ASTC, PVR, ETC2, BC6 and BC7.
- G-code no longer draws the printer's settings as if they were movements.

## New in 0.6

- **More pictures**: JPEG 2000 on every system, DICOM scans, FITS, DPX, PCX, SGI, XPM, icons and
  cursors, GIMP, Aseprite, Windows metafiles, game textures and others.
- **More models**: FBX, Collada, 3DS, LightWave, VRML, X3D, USDA, voxels and laser scans.
- **Maps and boards**: shapefiles, GeoJSON, KML, GPX, Gerber, drill and plotter files.
- **More previews**: SolidWorks 2015 and later, Revit, Rhino, DWF, CATIA, 3ds Max, Affinity and
  others.
- **Comics** open as pages. Kindle books, WordPerfect, Works, Publisher, Visio, OneNote and XPS
  show their words.
- **Programs, disk images, databases and data files** say what is in them.

[The full list](https://github.com/douggreenak/Periscope/blob/main/docs/FILE-TYPES.md) gives more
than 500 types and how well each works.

## Which file

| System | File |
|---|---|
| Windows 10 1809 or later | `…-windows-x64-setup.exe`, or the `.zip` to run without installing |
| macOS 13 or later, Intel and Apple silicon | `…-macos-universal.dmg` |
| Ubuntu 24.04 or later, Debian 13 | `…_amd64.deb`: `sudo apt install ./periscope_*.deb` |
| Other Linux with GTK 4.14 and libadwaita 1.5 | `…-linux-x86_64.tar.gz` |

`SHA256SUMS.txt` lists checksums.

## Updating

Periscope 0.3.0 and later offers this release itself and installs it when you choose
**Update**. Coming from 0.2.0 or earlier, download it by hand.

## These builds are not signed by Apple or Microsoft

- **Windows** shows "Windows protected your PC": choose *More info*, then *Run anyway*.
- **macOS** says it cannot check the app: after the first attempt, open
  *System Settings → Privacy & Security* and choose *Open Anyway*.

## Licence

GPL-3.0-or-later, with a linking exception for Microsoft's libraries. The source for this release is the tagged commit.
