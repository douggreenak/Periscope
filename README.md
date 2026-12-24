# Periscope

A very fast photo and video viewer with a native interface on Linux, macOS and Windows.

**Status:** early. Builds for all three systems are on the
[releases page](https://github.com/douggreenak/Periscope/releases); they are not signed yet.
See the [roadmap](ROADMAP.md).

Periscope is a viewer and deliberately edits nothing. It can hand the current file to another
app with *Open With*.

- Opens a file and moves through its folder, or opens a folder as a grid of thumbnails.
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
| JPEG XL, Photoshop (flattened) | yes | yes | yes |
| HEIC | yes | yes | needs codecs from the Microsoft Store |
| Camera RAW | yes | yes | yes |
| MP4 | yes | yes | yes |
| MKV, WebM | yes | **no** | yes |

"Yes" for Linux depends on the system's image loaders and GStreamer plugins.

RAW was checked against one public-domain sample from [raw.pixls.us](https://raw.pixls.us)
for each of 16 formats. ARW, CR2, CR3, DNG, ERF, MRW, NEF, NRW, ORF, PEF, RAF, RW2, RWL,
SRW and X3F show the camera's preview. When that preview is under 1600 pixels or missing,
as with the Hasselblad 3FR, Epson ERF and Olympus ORF samples, Periscope develops the
picture from the sensor data itself. That is slower (about 2 s for 39 MP, 0.3 s for 7 MP on
the development machine) and plainer than the camera's own rendering.

## Damaged files

A file that cannot be read shows a message. Headers claiming impossible sizes are refused
before any memory is set aside, and the decoders are exercised with randomly damaged files
(`core/examples/fuzz.rs`).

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

## Licence

Periscope is free software under the GNU General Public License, version 3 or later. See
[LICENSE](LICENSE). A [linking exception](LICENSE-EXCEPTION) allows builds that include
Microsoft's Windows App SDK and runtimes. RAW developing uses [rawler](https://github.com/dnglab/dnglab) (LGPL-2.1).
