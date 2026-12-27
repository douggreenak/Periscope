# File types

530 file types and how Periscope 1.0 handles each. No list can hold every type there is, but **every file opens**:
one that is not supported, or not listed here, shows as text if it is text and as a hex dump
otherwise. A file with an unknown extension, or none, is recognised by its contents where possible.

| Status | Meaning | Types |
|---|---|---|
| Tested | Opened a file made by other software and it looked or read right | 314 |
| Lightly tested | Works with small samples made for the test; no file from everyday use tried | 67 |
| Not tested | Built, but never tried with a file | 7 |
| Preview only | Shows the picture stored inside the file, not its real contents | 26 |
| Preview only, not tested | Built to do the same, but never tried with a real file | 21 |
| Contents only | Shown as the plain text or zip listing it is | 89 |
| Not supported | Opens only as a hex dump, or as text or a zip listing if it happens to be one | 6 |

Unless a note says otherwise, tests were run on Linux. macOS and Windows share the same core, so
they read the same files, but video, audio, HEIC and AVIF go to each system's own
decoders and can differ.

Jump to: [Pictures](#pictures) · [Camera RAW](#camera-raw) · [Video](#video) · [Audio](#audio) · [3D models](#3d-models) · [Drawings and circuits](#drawings-and-circuits) · [Documents](#documents) · [Text, code and data](#text-code-and-data) · [Fonts](#fonts) · [Archives and disk images](#archives-and-disk-images) · [Programs and system files](#programs-and-system-files)

## Pictures

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.jpg` `.jpeg` `.jpe` `.jfif` | JPEG | Tested |  |
| `.png` | PNG | Tested |  |
| `.apng` | Animated PNG | Lightly tested | |
| `.gif` | GIF, still and animated | Tested |  |
| `.webp` | WebP | Tested |  |
| `.bmp` | Windows bitmap | Tested |  |
| `.dib` | Windows bitmap under another name | Tested | With or without the file header |
| `.ico` | Windows icon | Tested |  |
| `.tif` `.tiff` | TIFF | Tested |  |
| `.tga` | Targa | Tested |  |
| `.dds` | DirectDraw surface | Tested | The common compressions; BC6 and BC7 not tested |
| `.qoi` | Quite OK Image | Tested |  |
| `.exr` | OpenEXR | Tested |  |
| `.hdr` | Radiance HDR | Tested |  |
| `.pbm` `.pgm` `.ppm` `.pnm` `.pam` | Netpbm | Tested |  |
| `.ff` | Farbfeld | Tested |  |
| `.svg` `.svgz` | SVG drawing | Tested |  |
| `.heic` `.heif` `.hif` | HEIF photo | Tested | HEIC tested. Uses the system's decoder; Windows needs codecs from the Microsoft Store |
| `.avif` | AVIF | Tested | Uses the system's decoder |
| `.jxl` | JPEG XL | Tested |  |
| `.jp2` | JPEG 2000 | Tested |  |
| `.psd` `.psb` | Photoshop | Tested | The flattened picture, not the layers |
| `.kra` | Krita | Preview only |  |
| `.ora` | OpenRaster | Preview only, not tested |  |
| `.j2k` `.j2c` `.jpc` `.jpf` `.jpx` | Other JPEG 2000 | Tested | `.j2k` tested |
| `.jxr` `.wdp` `.hdp` | JPEG XR | Tested | Every kind of pixel Windows writes, with bright light brought into range; no real HDR screenshot tried |
| `.bpg` | BPG | Tested | Needs FFmpeg |
| `.pcx` | PC Paintbrush | Tested |  |
| `.sgi` `.rgb` `.rgba` `.bw` | Silicon Graphics image | Tested |  |
| `.ras` `.sun` | Sun raster | Tested |  |
| `.xbm` `.xpm` | X11 bitmap and pixmap | Tested |  |
| `.xwd` | X11 window dump | Tested |  |
| `.wbmp` | Wireless bitmap | Tested |  |
| `.cur` `.ani` | Windows cursor | Tested | `.cur` tested; `.ani` shows its first picture |
| `.icns` | macOS icon | Tested |  |
| `.pict` `.pct` | Classic Mac picture | Tested | Photos; its shapes and text not tested with real files |
| `.wmf` `.emf` `.wmz` `.emz` | Windows metafile | Tested | The usual shapes, text and pictures, not every effect |
| `.pfm` | Portable float map | Tested |  |
| `.cin` `.dpx` | Film scan | Tested |  |
| `.fits` `.fit` | Astronomy image | Tested | The first picture |
| `.dcm` | Medical scan (DICOM) | Tested | The first frame. Not for diagnosis |
| `.djvu` `.djv` | DjVu scan | Tested | As pages; not books split over several files |
| `.mng` | Multiple-image PNG | Tested | The first picture |
| `.miff` | ImageMagick | Tested | Unpacked ones only |
| `.palm` | Palm bitmap | Tested | Only the 16-bit kind tested |
| `.wpg` | WordPerfect graphic | Tested | Of version 2 and later only the photos |
| `.iff` `.lbm` `.ilbm` | Amiga picture | Lightly tested | |
| `.ktx` | Game texture | Tested | The common compressions |
| `.ktx2` | Game texture, later kind | Tested | The common compressions, but not Basis Universal |
| `.pvr` `.astc` | Other game texture | Tested |  |
| `.xcf` | GIMP | Tested | Layers are stacked plainly; blend modes and groups are not applied |
| `.afphoto` `.afdesign` `.afpub` | Affinity | Preview only, not tested |  |
| `.cdr` | CorelDRAW | Preview only, not tested | Since X4; earlier ones as bytes |
| `.clip` | Clip Studio Paint | Preview only, not tested |  |
| `.procreate` | Procreate | Preview only, not tested |  |
| `.sai2` | PaintTool SAI 2 | Tested | The finished picture, not the layers |
| `.sai` | PaintTool SAI 1 | Preview only, not tested |  |
| `.pdn` | Paint.NET | Preview only, not tested |  |
| `.pspimage` | PaintShop Pro | Preview only, not tested |  |
| `.aseprite` `.ase` | Aseprite | Tested | The first frame |
| `.sketch` | Sketch | Preview only, not tested |  |
| `.fig` | Figma | Preview only, not tested |  |
| `.xd` | Adobe XD | Preview only, not tested |  |

## Camera RAW

Tested means one real sample from [raw.pixls.us](https://raw.pixls.us) for each.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.3fr` | Hasselblad | Tested |  |
| `.arw` | Sony | Tested |  |
| `.cr2` `.cr3` | Canon | Tested |  |
| `.dng` | Adobe, phones and others | Tested |  |
| `.erf` | Epson | Tested |  |
| `.mrw` | Minolta | Tested |  |
| `.nef` `.nrw` | Nikon | Tested |  |
| `.orf` | Olympus, OM System | Tested |  |
| `.pef` | Pentax | Tested |  |
| `.raf` | Fujifilm | Tested |  |
| `.rw2` | Panasonic | Tested |  |
| `.rwl` | Leica | Tested |  |
| `.srw` | Samsung | Tested |  |
| `.x3f` | Sigma | Tested |  |
| `.crw` | Early Canon | Tested | Five cameras tried |
| `.dcr` `.kdc` | Kodak | Tested | |
| `.iiq` | Phase One | Tested | |
| `.mef` | Mamiya | Tested | |
| `.mos` | Leaf | Tested | |
| `.raw` | Several makers | Tested | A Leica one. Those that are bare sensor data cannot be read |
| `.sr2` `.srf` | Early Sony | Tested | |
| `.fff` | Hasselblad and Imacon | Tested | |
| `.gpr` | GoPro | Tested | |
| `.ari` | ARRI camera | Tested | |
| `.braw` `.r3d` | Blackmagic and RED cameras | Not supported | Only their makers' own software can read them |

## Video

Played by the system. Tested means a one-second sample played through on Linux with GStreamer; only MP4 has also been checked on macOS and Windows.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.mp4` `.m4v` | MPEG-4 | Tested |  |
| `.mov` | QuickTime | Tested |  |
| `.mkv` | Matroska | Tested | On macOS, made ready by FFmpeg first |
| `.webm` | WebM | Tested | On macOS, made ready by FFmpeg first |
| `.avi` | AVI | Tested |  |
| `.flv` `.f4v` | Flash video | Tested |  |
| `.mpg` `.mpeg` | MPEG program stream | Tested |  |
| `.ts` `.mts` `.m2ts` | MPEG transport stream, AVCHD | Tested | `.ts` may also be TypeScript, which is told apart |
| `.mxf` | Broadcast | Tested |  |
| `.ogv` | Ogg video | Tested |  |
| `.vob` | DVD video | Tested |  |
| `.wmv` `.asf` | Windows Media | Tested | Failed on the Linux test machine, which lacks the plug-in; should play on Windows |
| `.3gp` `.3g2` | Phone video | Lightly tested | |
| `.divx` | DivX | Lightly tested | |
| `.m2v` | Bare MPEG-2 video | Lightly tested | |
| `.ogm` | Ogg media | Lightly tested | |
| `.rm` `.rmvb` | RealMedia | Tested | Made ready by FFmpeg first |
| `.swf` | Flash animation | Tested | One still: the fullest frame. It does not play |
| `.h264` `.264` `.h265` `.265` `.hevc` `.y4m` | Bare video stream | Lightly tested | Needs a system that can play it |

## Audio

Tested on Linux with GStreamer, by playing a sample to its end without listening to it. macOS and Windows vary.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.mp3` | MP3 | Tested |  |
| `.m4a` `.aac` | AAC | Tested |  |
| `.flac` | FLAC | Tested |  |
| `.wav` | WAV | Tested |  |
| `.ogg` `.oga` | Ogg Vorbis | Tested |  |
| `.opus` | Opus | Tested |  |
| `.aif` `.aiff` | AIFF | Tested |  |
| `.ac3` | Dolby Digital | Tested |  |
| `.mka` | Matroska audio | Tested |  |
| `.wma` | Windows Media Audio | Tested | Failed on the Linux test machine, which lacks the plug-in; should play on Windows |
| `.caf` | Core Audio | Tested | Failed on the Linux test machine, which lacks the plug-in; should play on macOS |
| `.aifc` | Compressed AIFF | Lightly tested | On Linux uncompressed sound only |
| `.amr` | Phone recording | Tested | |
| `.au` `.snd` | Sun audio | Tested |  |
| `.wv` | WavPack | Tested |  |
| `.tta` | True Audio | Tested |  |
| `.ape` | Monkey's Audio | Tested | |
| `.dts` | DTS | Lightly tested | |
| `.dsf` `.dff` | DSD | Tested | Made ready by FFmpeg first |
| `.mid` `.midi` | MIDI | Tested | Its tracks, notes and length in words; not played |
| `.mod` `.xm` `.it` `.s3m` | Tracker music | Tested | Title and samples in words; not played. `.xm`, `.it` and `.s3m` not tested |

## 3D models

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.stl` | STL, text and binary | Tested |  |
| `.obj` | Wavefront | Lightly tested | Shape only, in one colour |
| `.3mf` | 3MF | Lightly tested | Shape only, in one colour |
| `.ply` | PLY model or point cloud | Tested | In one colour |
| `.off` | OFF | Tested |  |
| `.amf` | AMF | Tested |  |
| `.gltf` `.glb` | glTF | Tested | In one colour; compressed (Draco) models are refused |
| `.step` `.stp` `.p21` | STEP | Tested | Drawn as edges, not solid faces |
| `.iges` `.igs` | IGES | Tested | Drawn as edges, not solid faces |
| `.gcode` `.gco` | 3D printer path | Tested |  |
| `.nc` `.ngc` | Milling path | Lightly tested |  |
| `.bgcode` | Binary G-code | Tested |  |
| `.f3d` `.f3z` | Fusion | Preview only | Tried with a made-up file only |
| `.fcstd` | FreeCAD | Preview only | Tested with a real file |
| `.sldprt` `.sldasm` `.slddrw` | SolidWorks | Preview only | A real 2015-or-later part tested; earlier ones not |
| `.ipt` `.iam` `.idw` `.ipn` | Inventor | Preview only | A real part tested |
| `.skp` | SketchUp | Preview only | Tested with real files |
| `.blend` | Blender | Preview only | Tested with a real file |
| `.fbx` | Autodesk FBX | Tested | Shape only, in the pose it was made in |
| `.dae` | Collada | Tested | Shape only |
| `.3ds` | 3D Studio | Tested | Shape only |
| `.max` | 3ds Max | Preview only, not tested |  |
| `.ma` | Maya, text | Contents only | Shown as text |
| `.mb` | Maya, binary | Not tested | Names of the things in it, not the shape |
| `.c4d` | Cinema 4D | Preview only |  |
| `.lwo` | LightWave | Tested | Shape only |
| `.x3d` `.wrl` `.vrml` | VRML and X3D | Tested | Shape only |
| `.usd` `.usdc` | Universal Scene Description, binary | Tested | In its resting pose |
| `.usda` | Universal Scene Description, text | Tested | Shape only |
| `.usdz` | Universal Scene Description, packed | Lightly tested |  |
| `.abc` | Alembic | Tested | The usual kind, at its first moment; not the old HDF5 kind |
| `.3dm` | Rhino | Preview only | Tested with a real file |
| `.catpart` `.catproduct` `.catdrawing` | CATIA | Preview only, not tested |  |
| `.prt` `.asm` | Creo and NX | Tested | Creo: who made it, when and its size, not the shape. NX: a preview if it has one, not tested |
| `.par` `.psm` | Solid Edge | Preview only, not tested |  |
| `.jt` | JT | Tested | Names and parts, not the shape |
| `.x_t` | Parasolid, text | Contents only | Shown as text |
| `.x_b` | Parasolid, binary | Tested | What made it, not the shape |
| `.sat` | ACIS, text | Contents only | Shown as text |
| `.sab` | ACIS, binary | Not tested | What made it and how many faces, not the shape |
| `.brep` `.brp` | OpenCASCADE | Contents only | Shown as text |
| `.scad` | OpenSCAD | Contents only | Shown as the code it is |
| `.ifc` | Building model | Contents only | Shown as text |
| `.rvt` `.rfa` `.rte` `.rft` | Revit | Preview only | A real family tested |
| `.las` | Laser scan | Tested | As points |
| `.laz` `.e57` | Packed laser scan | Tested | As points; only small E57 files tried |
| `.pcd` `.xyz` | Point cloud; molecule | Lightly tested | As points; atoms as balls |
| `.vox` | MagicaVoxel | Tested | In one colour |

## Drawings and circuits

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.dxf` | DXF | Tested | In one colour, without text or dimensions; binary DXF is refused |
| `.dwg` | AutoCAD | Preview only | Tested with real files from R14, 2000 and 2018 |
| `.dwf` `.dwfx` | Autodesk design review | Preview only | A real `.dwf` tested |
| `.dgn` | MicroStation | Preview only | Version 8. Version 7 and before are drawn, without text: tested |
| `.vsdx` `.vsdm` | Visio | Tested |  |
| `.vsd` | Early Visio | Tested | Words and properties only, not in order |
| `.drawio` | diagrams.net | Contents only | Shown as text |
| `.gbr` `.ger` `.gtl` `.gbl` `.gto` `.gbo` `.gts` `.gbs` `.gko` `.drl` | Gerber and drill files | Lightly tested | Drawn as copper and holes; no cut-outs |
| `.kicad_pcb` `.kicad_sch` | KiCad | Contents only | Shown as text |
| `.sch` `.brd` | EAGLE | Contents only | Shown as text |
| `.plt` `.hpgl` | Plotter file | Lightly tested | Lines, arcs and circles, no text |
| `.shp` | Map shapes | Tested | Outlines |
| `.geojson` `.kml` `.gpx` | Maps and tracks | Lightly tested | Outlines, without a map behind |
| `.kmz` | Google Earth | Contents only | Listed as a zip |

## Documents

Words are shown without layout, except where pages are drawn.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.pdf` | PDF | Tested | Pages are drawn. No text search or copying; protected files are refused |
| `.ai` | Illustrator | Lightly tested | Pages are drawn, if saved PDF-compatible as is usual |
| `.eps` | Encapsulated PostScript | Preview only, not tested | Without a stored preview, shown as code |
| `.ps` | PostScript | Contents only | Shown as code |
| `.xps` `.oxps` | XPS | Tested |  |
| `.docx` | Word | Lightly tested |  |
| `.doc` | Word 97 to 2003 | Tested |  |
| `.xlsx` | Excel | Lightly tested |  |
| `.xlsm` | Excel with macros | Lightly tested | |
| `.xls` | Excel 97 to 2003 | Tested |  |
| `.xlsb` | Excel, binary | Tested |  |
| `.pptx` | PowerPoint | Lightly tested |  |
| `.ppt` | PowerPoint 97 to 2003 | Tested |  |
| `.docm` `.dotx` `.dotm` `.pptm` `.ppsx` `.ppsm` `.potx` `.potm` `.xltx` `.xltm` | Office templates, macros and shows | Tested |  |
| `.odt` | OpenDocument text | Lightly tested |  |
| `.ods` `.odp` | OpenDocument sheet and slides | Tested |  |
| `.odg` | OpenDocument drawing | Tested |  |
| `.pages` `.numbers` `.key` | Apple iWork | Preview only | Tested with real files. Very recent ones may hold no preview |
| `.rtf` | Rich text | Lightly tested |  |
| `.epub` | E-book | Tested |  |
| `.mobi` `.azw` `.azw3` `.prc` | Kindle and Mobipocket | Tested | Not books locked to an account |
| `.fb2` | FictionBook | Tested |  |
| `.cbz` | Comic, zip | Lightly tested | As pages |
| `.cbt` | Comic, tar | Lightly tested | As pages |
| `.cbr` | Comic, RAR | Tested | As pages; packed all in one piece the RAR 4 way, only the cover |
| `.cb7` | Comic, 7z | Tested | As pages |
| `.eml` | Email | Lightly tested |  |
| `.msg` | Outlook message | Tested |  |
| `.mbox` | Mailbox | Contents only | Shown as text |
| `.pst` `.ost` | Outlook mailbox | Tested | Folders and messages. `.ost` not tested |
| `.wpd` `.wp` `.wp5` `.wp6` | WordPerfect 5 and later | Tested |  |
| `.wps` | Microsoft Works | Tested | Words not always in order |
| `.pub` | Publisher | Tested | Words not always in order |
| `.one` | OneNote | Tested | Words not always in order |
| `.indd` | InDesign | Preview only, not tested |  |
| `.idml` | InDesign exchange | Tested |  |
| `.qxd` | QuarkXPress | Not supported |  |
| `.chm` | Windows help | Tested | Lists its pages |
| `.mpp` | Microsoft Project | Tested | Properties and words |

## Text, code and data

Any file that is text is shown as text, whatever its extension, up to 1 MB. There are no syntax colours.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.txt` `.log` | Plain text | Tested |  |
| `.md` | Markdown | Tested | Set out as a document; Ctrl+U shows the source |
| `.rst` `.adoc` `.org` `.tex` | Other markup | Contents only | Shown as written |
| `.csv` `.tsv` | Tables | Tested | A grid |
| `.json` `.jsonl` `.xml` `.yaml` `.yml` `.toml` `.ini` `.cfg` `.conf` `.env` `.properties` | Data and settings | Contents only | Shown as text |
| `.plist` | Apple settings | Tested | Binary ones too |
| `.html` `.htm` | Web page | Tested | Words, headings, lists and tables; no styling, scripts or pictures |
| `.css` | Style sheet | Contents only | Shown as code |
| `.js` `.jsx` `.tsx` `.mjs` `.vue` `.svelte` | Web code | Contents only |  |
| `.c` `.h` `.cc` `.cpp` `.hpp` `.cs` `.java` `.kt` `.go` `.rs` `.swift` `.py` `.rb` `.php` `.pl` `.lua` `.r` `.jl` `.dart` `.scala` `.hs` `.ex` `.erl` `.clj` `.zig` `.nim` `.f90` `.m` | Program code | Contents only |  |
| `.sh` `.bash` `.zsh` `.fish` `.bat` `.cmd` `.ps1` | Scripts | Contents only |  |
| `.sql` | SQL | Contents only |  |
| `.ipynb` | Jupyter notebook | Contents only | Shown as JSON |
| `.diff` `.patch` | Changes | Contents only |  |
| `.srt` `.vtt` `.ass` | Subtitles | Contents only |  |
| `.xmp` `.aae` `.dop` `.pp3` `.thm` | Photo sidecar | Contents only | Hidden when beside a photo of the same name |
| `.ics` `.vcf` | Calendar and contacts | Contents only |  |
| `.pem` `.crt` | Certificate | Contents only | Shown as text; binary ones as bytes |
| `.sqlite` `.db` | SQLite database | Tested | Its tables, with the first 50 rows of each |
| `.mdb` `.accdb` | Access | Tested | Names of its tables; `.accdb` not tested with an open one |
| `.dbf` | dBase | Tested |  |
| `.parquet` | Big-data table | Tested | Its columns, not its rows |
| `.avro` | Avro data | Tested | Its description, not its rows |
| `.orc` `.feather` `.arrow` | Other big-data table | Tested | Their columns, not their rows |
| `.hdf5` `.h5` | Scientific data | Tested | Names, shapes and types |
| `.npy` `.mat` | Numeric arrays | Tested | `.npy` with its values, `.mat` as a list |
| `.npz` | Numeric arrays | Tested | Each array with its first values |
| `.pkl` | Python pickle | Lightly tested | Its plain values. Nothing in it is run |
| `.pcap` `.pcapng` | Network capture | Lightly tested | Who sent what to whom, not the contents |
| `.evtx` | Windows event log | Tested | Numbers and times, not the messages |

## Fonts

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.ttf` | TrueType | Tested | A sample is drawn |
| `.otf` | OpenType | Tested | A sample is drawn |
| `.ttc` | Font collection | Tested | Only its first font |
| `.woff` | Web font | Lightly tested | A sample is drawn |
| `.woff2` | Web font 2 | Tested | A sample is drawn |
| `.eot` | Early web font | Tested | A sample is drawn |
| `.pfb` `.pfa` | PostScript Type 1 | Tested | A sample is drawn |
| `.bdf` | Bitmap font | Tested | A sample is drawn |
| `.fon` | Windows bitmap font | Tested | A sample is drawn |
| `.fnt` | Windows bitmap font, by itself | Not tested |  |

## Archives and disk images

Archives are listed. Except in comics, files inside cannot be opened or taken out.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.zip` | Zip | Tested |  |
| `.jar` `.apk` `.ipa` `.appx` `.whl` `.vsix` `.nupkg` | App and code packages built on zip | Lightly tested |  |
| `.7z` | 7-Zip | Tested | Says so if the names are encrypted |
| `.rar` | RAR 4 and 5 | Tested |  |
| `.tar` | Tar | Tested |  |
| `.tgz` `.gz` | Gzip | Tested | A tar is listed, anything else shown |
| `.bz2` | Bzip2 | Tested | The same |
| `.xz` | XZ | Tested | The same |
| `.zst` | Zstandard | Tested | The same |
| `.iso` | CD or DVD image | Tested | Not discs that use only UDF |
| `.cab` | Windows cabinet | Tested |  |
| `.deb` | Debian package | Tested |  |
| `.rpm` | Red Hat package | Tested | |
| `.cpio` | CPIO | Tested |  |
| `.ar` | Unix archive | Tested |  |
| `.lz` `.lzma` `.lz4` `.z` `.br` | Other compression | Tested | A tar is listed, anything else shown. `.br` not tested |
| `.lzh` `.lha` | LZH | Tested |  |
| `.arj` `.ace` `.zoo` `.sit` | Early archives | Not tested |  |
| `.dmg` | macOS disk image | Tested | Its size and parts, not its files |
| `.img` | Raw disk image | Lightly tested | Its partitions, not its files |
| `.vhd` `.vhdx` `.vmdk` `.vdi` `.qcow2` | Virtual disk | Tested | Its kind and size |
| `.squashfs` `.snap` `.appimage` | Linux app image | Tested | `.appimage` not tested |
| `.msi` | Windows installer | Tested | Product and files; the files not tested |

## Programs and system files

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.exe` `.dll` `.sys` | Windows program | Tested | What it is, uses and offers |
| `.so` `.o` `.a` | Unix library | Tested | What it is, uses and offers |
| `.dylib` | macOS library | Tested | What it is and uses |
| `.hex` `.ihex` `.ihx` `.srec` `.s19` | Firmware, as text | Lightly tested | The bytes it stands for |
| `.bin` `.rom` | Firmware | Not supported |  |
| `.class` | Compiled Java | Tested | Fields and methods |
| `.wasm` | WebAssembly | Tested | What it needs and offers |
| `.pyc` | Compiled Python | Tested | Its version, names and words |
| `.lnk` | Windows shortcut | Tested | Where it leads |
| `.url` | Web shortcut | Contents only | Shown as text |
| `.torrent` | Torrent | Lightly tested | Names and sizes |
| `.dat` | Anything | Not supported | Recognised by its contents where possible |
