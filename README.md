# Periscope

A very fast viewer for every kind of file, with a native interface on Linux, macOS and
Windows. Pictures and video come first; 3D models, documents, text, archives and, failing all
else, the bytes follow.

**Status:** stable. Builds for all three systems are on the
[releases page](https://github.com/douggreenak/Periscope/releases); they are not signed by Apple or Microsoft.
See the [roadmap](ROADMAP.md).

Periscope is a viewer first. It can [edit documents and spreadsheets](#editing) when asked, never
photos, and [export a file to another format](#exporting). It can hand the current file to another
app with *Open With*.

- Opens a file and moves through its folder, or opens a folder as a grid of thumbnails.
- Lists every file and folder. **Photos and Videos Only** in the menu goes back to just those.
- In full screen the thumbnail row hides until the pointer nears the bottom; the arrow keys
  keep working.
- Reads ahead, and shows a camera's own preview while the full picture decodes.
- Follows the folder as files are added, removed, renamed or written again, so a new export
  appears without reopening.
- Sorts by name, date changed or size; renames without touching the extension; moves to trash.
- Copies, moves, duplicates and trashes files with the keys of your system's own file manager,
  and undoes it. The same commands are on the right-click menu.
- Opens the current file in its default program, or can [become the default](#default-app)
  for the types you pick.
- On a Mac it can [take the place of Quick Look](#quick-look).
- Slideshow, full screen, details from EXIF, and colour profiles converted to sRGB.

![Periscope on Linux showing a photo with its details](docs/screenshots/linux-view.jpg)

| Linux | macOS | Windows |
|---|---|---|
| ![Grid on Linux](docs/screenshots/linux-grid.jpg) | ![Grid on macOS](docs/screenshots/macos-grid.jpg) | ![Grid on Windows](docs/screenshots/windows-grid.jpg) |
| ![Photo on Linux](docs/screenshots/linux-view.jpg) | ![Photo on macOS](docs/screenshots/macos-view.jpg) | ![Photo on Windows](docs/screenshots/windows-view.jpg) |

![A 3D model on Linux](docs/screenshots/linux-model.jpg)

<sub>Sample photos are public-domain RAW files from [raw.pixls.us](https://raw.pixls.us).</sub>

| | Interface | Video |
|---|---|---|
| Linux | GTK4 and libadwaita | GStreamer |
| macOS | Swift and AppKit | AVFoundation |
| Windows | C# and WinUI 3 | Windows Media |

Folder browsing, decoding, colour profiles, rotation, caching and read-ahead live in a
shared Rust core (`core/`).

## What opens

| Files | Linux | macOS | Windows |
|---|---|---|---|
| JPEG, PNG, GIF, WebP, BMP, TIFF, SVG and others the core reads | yes | yes | yes |
| AVIF | yes | yes | yes |
| JPEG XL, JPEG XR, Photoshop and SAI 2 (flattened) | yes | yes | yes |
| HEIC | yes | yes | needs codecs from the Microsoft Store |
| Camera RAW | yes | yes | yes |
| MP4 | yes | yes | yes |
| MKV, WebM | yes | yes, with FFmpeg | yes |
| RealMedia, DSD and other video or sound the system lacks | with FFmpeg | with FFmpeg | with FFmpeg |
| BPG | with FFmpeg | with FFmpeg | with FFmpeg |

And everything else:

| Files | What you see |
|---|---|
| STL, OBJ, 3MF, PLY, OFF, AMF, glTF, GLB, FBX, Collada, 3DS, LWO, VRML, X3D, USD, Alembic, VOX | The model, shaded in one colour. Drag to turn, scroll to zoom |
| STEP, IGES | The model's edges, as lines, with assemblies put together |
| DXF | The drawing in one colour, without its text and dimensions |
| G-code | The path of the nozzle or cutter |
| LAS, LAZ, E57, PCD, XYZ | The points of a scan; molecules as balls |
| Shapefile, GeoJSON, KML, GPX | The outlines and tracks, without a map behind |
| Gerber, drill files, HPGL, MicroStation 7 | The board or plot, as drawn |
| DICOM, FITS, DPX, Cineon | The picture. Not for diagnosis |
| Flash (SWF), PICT, WordPerfect graphics | One still |
| DWG, DWF, SolidWorks, Inventor, Fusion (F3D), Revit, Rhino, CATIA, Solid Edge, FreeCAD, SketchUp, 3ds Max, Cinema 4D, Blender | The preview picture stored in the file, if there is one |
| EPS, Krita, OpenRaster, Sketch, Affinity, CorelDRAW, InDesign, Figma, XD, Pages, Numbers, Keynote | The same |
| PDF, Illustrator, DjVu, comics (CBZ, CBR, CB7, CBT) | Its pages |
| TTF, OTF, TTC, WOFF, WOFF2, EOT, Type 1, BDF, FON | A sample of the font |
| Audio | A player |
| Spreadsheets: XLSX, XLS, XLSB, ODS, CSV, TSV | A grid, with a tab for each sheet |
| Markdown, web pages, Word (DOCX), OpenDocument text, EPUB | A document: headings, lists, tables, bold and italic |
| Text and code | The text, up to the first 1 MB |
| Old Word (DOC), PowerPoint, WordPerfect, Works, Publisher, Visio, OneNote, InDesign IDML, XPS, RTF, Kindle, FictionBook | The words, without layout |
| EML, MSG | The message and the names of its attachments |
| PST, OST | An Outlook mailbox's folders and messages |
| SQLite, dBase | Its tables and rows |
| Access, Parquet, ORC, Arrow, Feather, Avro, HDF5, NumPy, MATLAB | What tables, columns or arrays are in it |
| EXE, DLL, SO, DYLIB, Java, WebAssembly | What it is, what it uses and what it offers |
| PCAP, EVTX, MIDI, torrents, shortcuts, binary PLIST | What is in it, in words |
| ZIP, 7z, RAR, TAR, ISO, CAB, DEB, RPM, CPIO, LZH, ARJ, ACE, ZOO, StuffIt, MSI, Snap, AppImage | A list of what is inside |
| GZ, BZ2, XZ, ZST, LZ, LZMA, LZ4, Z, BR | What is inside, or a list if that is a TAR |
| Disk images (DMG, IMG, VHD, VMDK, VDI, QCOW2) | Their size and partitions |
| JT, Creo, Parasolid, Maya | What can be told of them: names, sizes, who made them |
| Folders | A way in |
| Anything else | Its first 32 KB, as text or a hex dump |

[docs/FILE-TYPES.md](docs/FILE-TYPES.md) lists more than 500 file types and how well each is supported.

A file with an unknown extension, or none, is recognised by its contents. Camera sidecar files
(XMP, THM, AAE, DOP, PP3) beside a photo of the same name are left out of the list.

"With FFmpeg" means that Periscope makes a copy your system can play, which takes a moment for a
long video. It uses the FFmpeg installed, or offers to [download one](#exporting) once.

"Yes" for Linux depends on the system's image loaders and GStreamer plugins.

RAW was checked against one public-domain sample from [raw.pixls.us](https://raw.pixls.us)
for each of 27 formats, and five for CRW. ARW, CR2, CR3, DNG, ERF, MRW, NEF, NRW, ORF, PEF, RAF, RW2, RWL,
SRW and X3F show the camera's preview. When that preview is under 1600 pixels or missing,
as with the Hasselblad 3FR, Epson ERF, Olympus ORF, Minolta MRW and early Canon CRW samples, Periscope develops the
picture from the sensor data itself. That is slower (about 2 s for 39 MP, 0.3 s for 7 MP on
the development machine, with a rough version after 1 s) and plainer than the camera's own rendering.

## Exporting

**Export** in the top bar lists the other formats of the same kind as the file on screen. The new
file goes in the folder being viewed or another you choose. The original stays as it is, and a
file already there is never replaced. Browsing goes on meanwhile.

| From | To |
|---|---|
| Any picture shown, camera RAW included | JPEG, PNG, WebP, AVIF, JPEG XL, TIFF, GIF, BMP, PDF, PSD, ICO, ICNS, TGA, QOI, PPM, EXR, HDR, FF |
| Pages of PDFs, comics and DjVu | The same, as a folder with a picture for each page, or one PDF or CBZ |
| Video | MP4, MOV, MKV, WebM, AVI, WMV and others, an animated GIF, or the sound alone |
| Sound, subtitles | The usual formats of each |
| 3D models | STL, 3MF, OBJ, PLY, GLB and others: the shape without colours |
| Drawings made of lines | SVG, DXF |
| Tables | XLSX, ODS, CSV, TSV, JSON, HTML, Markdown |
| Documents and text | TXT, HTML, DOCX, ODT, RTF, EPUB: the words, without layout or pictures |
| Fonts | TTF or OTF, WOFF |
| Archives, folders, anything else | ZIP, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ |

Pictures are saved with 8 bits a colour; WebP and JPEG XL without loss. HEIC, JPEG 2000 and WOFF2
can be opened but not written.

Video, sound and subtitles need [FFmpeg](https://ffmpeg.org). Periscope uses the one installed,
or offers to download one for itself, once (19 to 30 MB).

## Default app

**Settings** (Preferences on Linux) has a page for which files open in Periscope. Turn on a whole
kind, such as pictures or videos, or open it up for single types. Turning one off gives it back to
the program it opened in before.

- **Linux** changes at once. Periscope has to be installed from its package.
- **macOS** asks you to confirm each type. Keep the other app for one and Periscope stops asking
  about the rest.
- **Windows** changes at once only the types that you or Windows have not chosen an app for. For the
  others, which include JPEG and MP4, only you can choose: Periscope opens the page of Windows
  Settings where you do.

The button in the top bar opens the file on screen in its default program. If that is Periscope,
you get the program the type had before, or on Windows a list to pick from.

## Quick Look

On a Mac, **Settings → Replace Quick Look** makes Space in Finder open the file in Periscope. Space
or Esc puts it away again. While it is on, Periscope starts with your Mac and stays in the menu bar
as an eye; turn it off there or in Settings, and Quick Look is back at once.

macOS has no setting for this, so Periscope has to watch for the Space key, for which macOS asks
you to allow it under Accessibility. It also asks to control Finder, to learn which file is
highlighted. Periscope only ever acts on Space, and keeps or sends nothing about other keys.

## Full Disk Access

macOS asks before an app reads the Desktop, Documents, Downloads or other drives, and hides some
folders. Periscope offers once to open the page where you can allow all of them; it works without.
The state is shown in Settings.

## Damaged files

A file that cannot be read shows a message. Headers claiming impossible sizes are refused
before any memory is set aside, and the decoders are exercised with randomly damaged files
(`core/examples/fuzz.rs`). Very large files are cut short: models over 10 million triangles are
not drawn.

## Spreadsheets and documents

In a sheet, the arrows and Page keys scroll. Click a cell, or drag over several, and Ctrl+C
(⌘C) copies them; the arrows then move the selection until Esc. A sheet is shown up to
100,000 rows and 256 columns. Charts, colours, merged cells and formulas are not drawn: a
formula shows the value saved with it. Percentages, currency and thousands are formatted in
XLSX files only.

Documents are set out without their pictures or page layout. Nothing they link to is fetched,
and no script in them is run. Ctrl+U (⌥⌘U) shows the source of one.

## Editing

Press **Edit** (the pencil, or Ctrl+Shift+E, ⇧⌘E on a Mac) to change a document or sheet. Files
are never edited just by looking at them: the editor is a separate step, nothing is written until
**Save**, closing with unsaved changes asks first, and a copy of the file as it was is kept in
Periscope's backups (the last 40, in `~/.local/share/Periscope/Backups`,
`~/Library/Application Support/Periscope/Backups` or `%LOCALAPPDATA%\Periscope\Backups`).

Only the words or cells you change are rewritten. Macros, charts, pivot tables, comments,
pictures, styles and everything else are carried over byte for byte.

| Files | What can be changed |
|---|---|
| XLSX, XLSM, XLTX, XLTM | Cell values, and formulas built from cell references and common functions |
| ODS | Cell values |
| CSV, TSV | Cells |
| DOCX, DOCM, DOTX, DOTM, ODT | The words of each paragraph, keeping the formatting around them |
| Text and code (up to 2 MB) | Everything, keeping the encoding and line endings |

Some things are refused because changing them could damage the file or lose something: protected
or signed files, files with a password, merged cells other than the first, table headings, pivot
tables, array formulas, and paragraphs with fields or tracked changes. Paragraphs, rows and sheets
cannot be added or removed (typing past the end of a sheet does add cells). The old binary XLS,
XLSB and DOC formats and PowerPoint cannot be edited. Periscope does not work formulas out, so
they show their new results after the file is next opened in a spreadsheet app.

## Known limits

- **Linux keeps about 10 MB of memory for every video opened** until Periscope closes. It is lost in
  GTK's own video player, not in Periscope.
- Blackmagic and RED camera files, QuarkXPress documents, and the shapes in JT, Creo, NX, Parasolid
  and ACIS files need their makers' software.

## Thumbnail cache

Thumbnails that take over 0.04 s to make are kept, up to 256 MB, in `~/.cache/periscope`
(Linux), `~/Library/Caches/Periscope` (macOS) or `%LOCALAPPDATA%\Periscope\thumbnails`
(Windows). Deleting a photo does not remove its thumbnail at once. Set `PERISCOPE_CACHE` to
use another folder, or set it empty to keep nothing.

## Flipping through

Hold an arrow key and every picture goes by, as fast as the computer can read
them. Screen-sized versions of the next two dozen are made ahead in the
direction you are going, and the full picture loads when you stop.

## Updates

Once a day Periscope asks GitHub whether there is a newer release. If there is,
it offers it: choose **Update** and it downloads the package, checks it against
the release's checksums, installs it and reopens on the same file.
It looks when it starts and, if left open, again each day; it does not interrupt a
slideshow or full screen to ask.

"Check for Updates" in the menu looks at once, and "Check Automatically" turns
the daily check off. The check sends nothing about you or your files, though
GitHub sees your network address as with any download.

| Installed from | How it updates |
|---|---|
| Windows installer or zip | Runs the new installer, or replaces the unzipped files |
| macOS app | Replaces the app; it must not be run from the disk image |
| `.deb` | Asks for your password, as installing any package does |
| `.tar.gz` | Unpacks over the same folder, which you must be able to write to |

## Build

All three need [Rust](https://rustup.rs).

**Linux** (GTK 4.14+, libadwaita 1.5+):

```sh
sudo apt install libgtk-4-dev libadwaita-1-dev libgtk-4-media-gstreamer gstreamer1.0-libav
./linux/install.sh
```

**macOS** 13+, with the Swift command line tools:

```sh
./macos/build.sh
open macos/build/Periscope.app
```

**Windows** 10 1809+, with the MSVC build tools and the .NET 8 SDK:

```powershell
.\windows\build.ps1
.\windows\build\Periscope.exe
```

## Keys

| Key | Action |
|---|---|
| ← → | Previous, next |
| Home, End | First, last |
| + −, mouse wheel | Zoom |
| Drag | Turn a 3D model; move around a zoomed picture |
| Enter (⌘↓ on macOS) | Open the highlighted file or folder |
| 0, 1 | Fit window, actual size |
| R, Shift+R | Rotate |
| F | Full screen |
| Space | Play or pause; next picture |
| G | Grid of thumbnails |
| S | Slideshow |
| M, L; Shift+← → | Video: mute, repeat; skip 5 seconds |
| T, I | Show or hide thumbnails, details |
| ?, F1 | List of shortcuts |
| Ctrl+U | Source of a document or sheet |
| Ctrl+Shift+E | Edit a document or sheet |

For files, each system has the keys of its own file manager:

| Action | Linux | macOS | Windows |
|---|---|---|---|
| Open a file | Ctrl+O | ⌘O | Ctrl+O |
| Open in the default program | Ctrl+Enter | ⌥⌘O | Ctrl+Enter |
| Export | Ctrl+E | ⌘E | Ctrl+E |
| Copy, paste | Ctrl+C, Ctrl+V | ⌘C, ⌘V | Ctrl+C, Ctrl+V |
| Move | Ctrl+X, then Ctrl+V | ⌘C, then ⌥⌘V | Ctrl+X, then Ctrl+V |
| Copy the path | Ctrl+Shift+C | ⌥⌘C | Ctrl+Shift+C |
| Duplicate | Ctrl+D | ⌘D | in the menu |
| Rename | F2 | Return | F2 |
| New folder | Ctrl+Shift+N | ⇧⌘N | Ctrl+Shift+N |
| Trash | Delete | ⌘⌫ | Delete, Ctrl+D |
| Delete for good | Shift+Delete | ⌥⌘⌫ | Shift+Delete |
| Undo, redo | Ctrl+Z, Ctrl+Shift+Z | ⌘Z, ⇧⌘Z | Ctrl+Z, Ctrl+Y |
| Highlight all in the grid | Ctrl+A | ⌘A | Ctrl+A |
| Folder above | Alt+↑ | ⌘↑ | Alt+↑ |
| Back, forward | Alt+←, Alt+→ | ⌘[, ⌘] | Alt+←, Alt+→ |
| Go to a folder by its path | Ctrl+L | ⇧⌘G | Ctrl+L |
| Home and other places | Alt+Home | ⇧⌘H, ⇧⌘D, ⇧⌘O, ⌥⌘L, ⇧⌘A | |
| Find by name, find next | Ctrl+F, F3 | ⌘F, ⌘G | Ctrl+F, F3 |
| Hidden files | Ctrl+H | ⇧⌘. | in the menu |
| List again | F5 | not needed | F5 |
| Details or properties | Alt+Enter | ⌘I | Alt+Enter |
| Settings | Ctrl+, | ⌘, | Ctrl+, |

On a Mac, ⌘E stays Export rather than Finder's Eject, and there is one window, so no ⌘N.
Deleting for good cannot be undone; everything else can, until Periscope closes.

## Licence

Periscope is free software under the GNU General Public License, version 3 or later. See
[LICENSE](LICENSE). A [linking exception](LICENSE-EXCEPTION) allows builds that include
Microsoft's Windows App SDK and runtimes. RAW developing uses [rawler](https://github.com/dnglab/dnglab) (LGPL-2.1).
