A fast viewer for every kind of file, with a native interface on each system.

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

## These builds are not signed

- **Windows** shows "Windows protected your PC": choose *More info*, then *Run anyway*.
- **macOS** says it cannot check the app: after the first attempt, open
  *System Settings → Privacy & Security* and choose *Open Anyway*.

## Licence

GPL-3.0-or-later, with a linking exception for Microsoft's libraries. The source for this release is the tagged commit.
