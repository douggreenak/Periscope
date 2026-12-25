# Periscope

A very fast viewer for every kind of file, with a native interface on Linux, macOS and
Windows. Pictures and video come first; 3D models, documents, text, archives and, failing all
else, the bytes follow.

**Status:** early. Builds for all three systems are on the
[releases page](https://github.com/douggreenak/Periscope/releases); they are not signed yet.
See the [roadmap](ROADMAP.md).

Periscope is a viewer and deliberately edits nothing, though it can
[export a file to another format](#exporting). It can hand the current file to another
app with *Open With*.

- Opens a file and moves through its folder, or opens a folder as a grid of thumbnails.
- Lists every file and folder. **Photos and Videos Only** in the menu goes back to just those.
- In full screen the thumbnail row hides until the pointer nears the bottom; the arrow keys
  keep working.
- Reads ahead, and shows a camera's own preview while the full picture decodes.
- Follows the folder as files are added, removed, renamed or written again, so a new export
  appears without reopening.
- Sorts by name, date changed or size; renames without touching the extension; moves to trash.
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
| MKV, WebM | yes | **no** | yes |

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
| Text and code | The text, up to the first 1 MB |
| Word, Excel, PowerPoint (old and new), OpenDocument, WordPerfect, Works, Publisher, Visio, OneNote, InDesign IDML, XPS, RTF, EPUB, Kindle, FictionBook | The words, without layout |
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

"Yes" for Linux depends on the system's image loaders and GStreamer plugins.

RAW was checked against one public-domain sample from [raw.pixls.us](https://raw.pixls.us)
for each of 16 formats. ARW, CR2, CR3, DNG, ERF, MRW, NEF, NRW, ORF, PEF, RAF, RW2, RWL,
SRW and X3F show the camera's preview. When that preview is under 1600 pixels or missing,
as with the Hasselblad 3FR, Epson ERF and Olympus ORF samples, Periscope develops the
picture from the sensor data itself. That is slower (about 2 s for 39 MP, 0.3 s for 7 MP on
the development machine) and plainer than the camera's own rendering.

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

## Damaged files

A file that cannot be read shows a message. Headers claiming impossible sizes are refused
before any memory is set aside, and the decoders are exercised with randomly damaged files
(`core/examples/fuzz.rs`). Very large files are cut short: models over 10 million triangles are
not drawn.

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
| Enter | Open the highlighted folder |
| Alt+↑ (⌘↑ on macOS) | Go up to the enclosing folder |
| 0, 1 | Fit window, actual size |
| R, Shift+R | Rotate |
| F | Full screen |
| Space | Play or pause; next picture |
| G | Grid of thumbnails |
| S, F5 | Slideshow |
| F2 | Rename |
| M, L; Shift+← → | Video: mute, repeat; skip 5 seconds |
| ?, F1 | List of shortcuts |
| T | Show or hide thumbnails |
| I | Show or hide details |
| Delete (⌘⌫ on macOS) | Move to trash |
| Ctrl+O (⌘O) | Open |
| Ctrl+E (⌘E) | Export to another format |

## Licence

Periscope is free software under the GNU General Public License, version 3 or later. See
[LICENSE](LICENSE). A [linking exception](LICENSE-EXCEPTION) allows builds that include
Microsoft's Windows App SDK and runtimes. RAW developing uses [rawler](https://github.com/dnglab/dnglab) (LGPL-2.1).
