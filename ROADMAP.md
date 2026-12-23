# Periscope roadmap

## Scope

Version 1.0 is a **viewer**: open a file, move through its folder, zoom, play video, and do
light file actions (rotate, delete to trash, copy, show in folder). Library management,
cloud sync and photo editing are out of scope for 1.0.

## Architecture (proposed)

One shared core, three native front ends.

```
  Linux UI            macOS UI              Windows UI
  GTK4 + libadwaita   AppKit/SwiftUI+Metal  WinUI 3
        \                    |                   /
         ------------- C ABI boundary -----------
                             |
                   Shared core (Rust)
     format detection, decoding, cache, prefetch, thumbnails,
     folder listing and sorting, metadata, colour management
                             |
          image decoders            libmpv (FFmpeg) for video
```

Why: decoding, caching and file handling are written and tested once, while windows, menus,
gestures and dialogs stay native. Rust is chosen for speed and for memory safety when parsing
untrusted files. The C libraries it wraps still parse those files, so fuzzing and
keeping them updated are part of the plan.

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

## Milestones

Each milestone ends when its exit test passes.

### M0: Prove the risky parts
- [ ] Repository layout, CI on Linux, macOS and Windows
- [ ] libmpv embedded in a bare window on all three platforms
- [ ] Decode-and-display timing on all three toolkits
- [ ] Choose a licence

**Exit:** video plays on all three, and the speed targets look reachable or are revised.

### M1: Core and first Linux viewer
- [ ] Format detection by content, JPEG/PNG/GIF/WebP decoding
- [ ] EXIF orientation and ICC colour profiles
- [ ] Prefetch and cache
- [ ] GTK4 window: open, arrow through folder, zoom, pan, full screen
- [ ] Benchmark suite that fails CI on a slowdown

**Exit:** usable as the daily default viewer on Linux for common formats.

### M2: All the image formats
- [ ] AVIF, JPEG XL, HEIC, TIFF, SVG, PSD, EXR, HDR
- [ ] RAW with preview first, full decode on demand
- [ ] Animation
- [ ] Sample-file test collection and decoder fuzzing

**Exit:** every image row in the format table passes.

### M3: Video
- [ ] Play, pause, seek, volume, loop, frame step
- [ ] Hardware decoding with software fallback
- [ ] Subtitles and audio track selection
- [ ] Video thumbnails

**Exit:** photos and videos in one folder browse seamlessly.

### M4: Browsing and file actions
- [ ] Thumbnail strip and grid
- [ ] Sort, rotate, delete to trash, copy, rename, drag and drop
- [ ] Metadata panel, keyboard shortcuts, settings

**Exit:** Linux feature set for 1.0 is complete.

### M5: macOS
- [ ] AppKit/SwiftUI front end with Metal rendering
- [ ] Trackpad gestures, Quick Look style behaviour, file associations
- [ ] Signed and notarised build (needs a paid Apple Developer account)

**Exit:** matches the Linux feature set.

### M6: Windows
- [ ] WinUI 3 front end with Direct3D rendering
- [ ] File associations, shell integration
- [ ] Signed installer (needs a code-signing certificate)

**Exit:** matches the Linux feature set.

### M7: Release 1.0
- [ ] Flatpak, .deb, .dmg, Windows installer and winget
- [ ] Accessibility and translation pass
- [ ] Website and documentation

### After 1.0
HDR display output, side-by-side compare, rating and culling, simple edits, slideshows.

## Risks

| Risk | Plan |
|---|---|
| libmpv's embedding API draws with OpenGL or in software; macOS has deprecated OpenGL and WinUI 3 is built on Direct3D | Test in M0; fall back to native video APIs if needed |
| WinUI 3 start-up cost may miss the cold-start target | Measure in M0; consider a lighter Win32 window |
| HEVC (HEIC, H.265) carries patent licensing concerns | Prefer operating system decoders where they exist; review before release |
| Licences of LibRaw, libheif, FFmpeg and mpv limit how the app can be distributed | Settle the licence in M0; track every dependency |
| Three front ends triple the UI work | Keep logic in the core; finish Linux first |
