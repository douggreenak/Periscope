# Periscope roadmap

## Scope

Periscope opens **any file** and shows the best view of it: pictures and video first,
then 3D models, documents, text, archives and, failing all else, the bytes. It moves
between folders and does light file actions (rename, trash, copy, open with). Documents,
sheets and text can be edited in a separate step (1.2), changing only what was asked. Photo
editing, cloud sync and library management stay out of scope.

## The file handler (0.4)

The core turns every file into one of three things, so each app needs little of its own:

| Shown as | Files | How |
|---|---|---|
| Picture | photos, STL/OBJ/3MF, PDF, fonts, F3D | Rendered by the core; flipping, caching and thumbnails come free |
| Media | video, audio | The system's player |
| Text | text and code, archives, office documents, folders, anything else | Text from the core: contents, a listing, or a hex dump |

Steps, in order. Each is a GitHub issue in the "0.4: file handler" milestone:

1. Full screen button, with a thumbnail row that hides until the pointer nears the bottom
2. List every file, with a "Photos and videos only" switch
3. Text, code and a hex view for unknown files
4. 3D models: STL, OBJ and 3MF, turned and zoomed with the mouse
5. F3D: the preview stored in the file (the geometry is in Autodesk's closed format)
6. PDF pages
7. Archives, office documents and fonts
8. Audio
9. Folders: open them, and go back up
10. File associations, documentation and the 0.4.0 release

All ten are built.

0.5 added files recognised by their contents, previews stored in design files, STEP, IGES, DXF,
G-code, PLY and glTF, more archives, and older documents, mail and databases.

0.6 added about 140 of the types that until then showed only bytes: older and specialist
pictures, FBX and other models, maps, circuit boards, comics, Kindle books, programs, data files
and more. [docs/FILE-TYPES.md](docs/FILE-TYPES.md) says how well each works.

0.7 added most of the rest: JPEG XR, DjVu, SAI, Flash stills, PICT, packed laser scans, binary
USD, Alembic, packed comics, Outlook mailboxes and more.

0.8 adds **Export**: the file on screen saved in another format of its kind. The converters are in
the core (`core/src/export/`), so all three apps offer the same formats; video and sound go
through FFmpeg, run as a separate program.

Not yet: exporting several files at once, documents with their layout, and choices of quality
or size when exporting; BPG, QuarkXPress and cinema cameras' raw video; the shapes in JT, Creo, NX, Parasolid,
ACIS and binary Maya files; copy, move and new folder; shaded faces for STEP and IGES; colours and textures on
models; text in DXF drawings; the geometry inside DWG, Fusion, SolidWorks and other closed
formats.

## Architecture

One shared core, three native front ends.

```
  Linux UI            macOS UI              Windows UI
  GTK4 + libadwaita   AppKit                WinUI 3
        \                    |                   /
         ------------- C ABI boundary -----------
                             |
                   Shared core (Rust)
     format detection, decoding, cache, prefetch, thumbnails,
     folder listing and sorting, metadata, colour management
                             |
       Rust image decoders     system players for video
```

Why: decoding, caching and file handling are written and tested once, while windows, menus,
gestures and dialogs stay native. Rust is chosen for speed and for memory safety when parsing
untrusted files. The C libraries it wraps still parse those files, so fuzzing and
keeping them updated are part of the plan.

## Changes made while building

- **Video** uses each system's own player (GStreamer, AVFoundation, Windows Media) instead of
  libmpv. It was the shortest route to working video. The gap is MKV and WebM on macOS;
  libmpv remains the way to close it.
- **HEIC and AVIF** go to the system's decoders. **JPEG XL and PSD** are read by the core.
- **RAW** shows the camera's embedded preview, and is developed with rawler (not LibRaw) when
  that preview is small or missing. Developing on demand for any RAW file is still to do.

## Format support

| Group | Formats | Planned decoder |
|---|---|---|
| Everyday | JPEG, PNG, GIF, BMP, ICO | libjpeg-turbo, Rust crates |
| Modern | WebP, AVIF, JPEG XL, HEIC/HEIF | libwebp, dav1d, libjxl, libheif or OS decoder |
| Professional | TIFF, PSD (flattened), EXR, HDR | libtiff and Rust crates |
| Vector | SVG | resvg |
| Camera RAW | CR2/CR3, NEF, ARW, DNG, RAF, ORF, RW2 and more | LibRaw, embedded preview first |
| Animated | GIF, APNG, animated WebP and AVIF | per format |
| Video | MP4, MOV, MKV, WebM, AVI and others FFmpeg reads | libmpv, hardware decode |

No viewer opens literally every file. The goal is everything in this table, verified against a
sample collection in CI, with a clear message for anything that fails.

## Speed targets

These are targets to measure against, not results. Reference file: a 24 MP JPEG on a recent
mid-range laptop with an SSD.

| Action | Target |
|---|---|
| Cold start to first picture | under 300 ms |
| Next/previous, already prefetched | under 16 ms |
| Open a new image in a running app | under 100 ms |
| First thumbnails in a 10,000-file folder | under 500 ms |

How: show an embedded or downscaled preview first, decode full size in the background,
prefetch neighbours, keep a bounded GPU and memory cache, and cache thumbnails on disk.

## Measured so far

First builds, on test machines that are not the reference laptop:

| Measure | Result |
|---|---|
| Decode a 24 MP JPEG (Linux, i7-6700) | 190 ms (target: under 100 ms) |
| Jump to an unread camera JPEG, running app (Linux) | preview at 52 ms, full at 197 ms |
| Step to an already read-ahead neighbour (Linux, before redraw) | about 1 ms |
| Start to first picture, Linux (virtual display, small file) | about 360 ms |
| Start to first picture, Windows (i7-6700, over Remote Desktop) | about 600 ms warm, 1600 ms first run |
| Start to first picture, macOS (VM without graphics acceleration) | 1800 to 2000 ms |

Since those first builds, on the development machine with a 24 MP JPEG: decoding takes about
160 ms (195 ms if rotated with a colour profile, down from 380), a thumbnail from a camera's
embedded one about 1 ms (from 200), and listing a folder of 20,000 files 14 ms (from 57).

A faster JPEG library would not close the gap: libjpeg-turbo takes 174 ms for the same file
on this CPU, and 141 ms even at half size. Showing the camera's preview first is what helps.

On Linux drawing without a graphics card, showing a cached 24 MP photo froze the window for
180 to 370 ms; drawing a screen-sized copy until zoomed in brought that under 120 ms.
Animations get their first frame up in about 10 to 30 ms (from 1.1 to 2.2 s).

HEIC and AVIF go through GTK's loaders on Linux, which are slow and large: one 24 MP AVIF
takes 2 s and over 500 MB. Limiting how many run at once and keeping what they make took
opening that file from 2 GB to 1 GB at peak, and going back to it from 3 s to nothing.

The cold-start target is not met on macOS or Windows.

## Milestones

Each milestone ends when its exit test passes. Work has run ahead on the three front ends,
so no milestone is complete yet.

### M0: Prove the risky parts
- [x] Repository layout, CI on Linux, macOS and Windows
- [ ] libmpv embedded in a bare window on all three platforms
- [ ] Decode-and-display timing on all three toolkits
- [x] Choose a licence: GPL-3.0-or-later

**Exit:** video plays on all three, and the speed targets look reachable or are revised.

### M1: Core and first Linux viewer
- [x] Format detection by content, JPEG/PNG/GIF/WebP decoding
- [x] EXIF orientation and ICC colour profiles
- [x] Prefetch and cache
- [x] GTK4 window: open, arrow through folder, zoom, pan, full screen
- [ ] Benchmark suite that fails CI on a slowdown

**Exit:** usable as the daily default viewer on Linux for common formats.

### M2: All the image formats
- [ ] AVIF, JPEG XL, HEIC, TIFF, SVG, PSD, EXR, HDR
- [ ] RAW with preview first (done), full decode on demand (only when the preview is poor)
- [x] Animation
- [x] Format comparison against other decoders (`tools/corpus.py`) and random-damage fuzzing
- [ ] Sample-file collection checked in CI

**Exit:** every image row in the format table passes.

### M3: Video
- [ ] Play, pause, seek, volume, loop (done), frame step
- [ ] Hardware decoding with software fallback
- [ ] Subtitles and audio track selection
- [ ] Video thumbnails (Windows only so far)

**Exit:** photos and videos in one folder browse seamlessly.

### M4: Browsing and file actions
- [x] Thumbnail strip
- [x] Thumbnail cache on disk (slow thumbnails only)
- [x] Thumbnail grid
- [x] Rotate, delete to trash, copy, drag and drop (drag and drop untested)
- [x] Sort options, rename, live folder updates, slideshow, open with
- [x] Updating from within the app
- [x] Fast flipping with a held arrow key
- [x] Details panel, keyboard shortcuts
- [x] Window, panels and sort order remembered
- [x] File manager shortcuts, right-click menus, undo and default apps, on all three systems

**Exit:** Linux feature set for 1.0 is complete.

### M5: macOS
- [x] AppKit front end (Core Animation rendering)
- [x] Replacing Quick Look, file associations, Full Disk Access
- [ ] Signed and notarised build (needs a paid Apple Developer account)

**Exit:** matches the Linux feature set.

### M6: Windows
- [x] WinUI 3 front end
- [x] File associations, registered by the installer
- [x] "Open in Periscope" on right-clicking in Explorer
- [ ] Signed installer (needs a code-signing certificate)

**Exit:** matches the Linux feature set.

### M7: Release 1.0
- [x] .deb, tar.gz, .dmg and Windows installer, built by CI from a version tag
- [x] A welcome page, clear pages for trouble, the same tidy menus on all three systems
- [x] Documentation: README and the list of file types

### After 1.0
Flatpak and winget, translations, an accessibility pass, trackpad gestures on macOS, signed builds.
HDR display output, side-by-side compare, rating and culling. Photo editing stays out of scope.

## Risks

| Risk | Plan |
|---|---|
| libmpv's embedding API draws with OpenGL or in software; macOS has deprecated OpenGL and WinUI 3 is built on Direct3D | Native video APIs are in use; what they lack is converted by FFmpeg first |
| WinUI 3 start-up cost may miss the cold-start target | Measure in M0; consider a lighter Win32 window |
| HEVC (HEIC, H.265) carries patent licensing concerns | Prefer operating system decoders where they exist; review before release |
| Licences of libheif, FFmpeg and mpv add conditions to distribution | GPL-3.0-or-later is compatible; track every dependency. The bundled Windows App SDK is not GPL, which LICENSE-EXCEPTION allows for |
| A damaged RAW file can make the developing library ask for too much memory, which ends the app | Sizes are checked first and only TIFF-style files are developed; decoding in a separate process would close it fully |
| Three front ends triple the UI work | Keep logic in the core; finish Linux first |
