# File types

498 file types and how Periscope 0.5.0 handles each. No list can hold every type there is, but **every file opens**:
one that is not supported, or not listed here, shows as text if it is text and as a hex dump
otherwise. A file with an unknown extension, or none, is recognised by its contents where possible.

| Status | Meaning | Types |
|---|---|---|
| Tested | Opened a file made by other software and it looked or read right | 118 |
| Lightly tested | Works with small samples made for the test; no file from everyday use tried | 19 |
| Not tested | Built, but never tried with a file | 27 |
| Preview only | Shows the picture stored inside the file, not its real contents | 4 |
| Preview only, not tested | Built to do the same, but never tried with a real file | 16 |
| Contents only | Shown as plain text, or as a list of what is inside | 129 |
| Not supported | Opens only as a hex dump, or as text if it happens to be text | 185 |

Unless a note says otherwise, tests were run on Linux. macOS and Windows share the same core, so
they read the same files, but video, audio, HEIC, AVIF and JPEG 2000 go to each system's own
decoders and can differ.

Jump to: [Pictures](#pictures) · [Camera RAW](#camera-raw) · [Video](#video) · [Audio](#audio) · [3D models](#3d-models) · [Drawings and circuits](#drawings-and-circuits) · [Documents](#documents) · [Text, code and data](#text-code-and-data) · [Fonts](#fonts) · [Archives and disk images](#archives-and-disk-images) · [Programs and system files](#programs-and-system-files)

## Pictures

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.jpg` `.jpeg` `.jpe` `.jfif` | JPEG | Tested |  |
| `.png` | PNG | Tested |  |
| `.apng` | Animated PNG | Not tested | Tested only with a still picture |
| `.gif` | GIF, still and animated | Tested |  |
| `.webp` | WebP | Tested |  |
| `.bmp` | Windows bitmap | Tested |  |
| `.dib` | Bitmap without a file header | Not tested | Ones that really lack the header fail |
| `.ico` | Windows icon | Tested |  |
| `.tif` `.tiff` | TIFF | Tested |  |
| `.tga` | Targa | Tested |  |
| `.dds` | DirectDraw surface | Tested | Linux only, through the system's image loaders; fails on the others unless their system reads it |
| `.qoi` | Quite OK Image | Tested |  |
| `.exr` | OpenEXR | Tested |  |
| `.hdr` | Radiance HDR | Tested |  |
| `.pbm` `.pgm` `.ppm` `.pnm` `.pam` | Netpbm | Tested |  |
| `.ff` | Farbfeld | Tested |  |
| `.svg` `.svgz` | SVG drawing | Tested |  |
| `.heic` `.heif` `.hif` | HEIF photo | Tested | HEIC tested. Uses the system's decoder; Windows needs codecs from the Microsoft Store |
| `.avif` | AVIF | Tested | Uses the system's decoder |
| `.jxl` | JPEG XL | Tested |  |
| `.jp2` | JPEG 2000 | Tested | Linux only so far; uses the system's decoder, not tried on macOS or Windows |
| `.psd` `.psb` | Photoshop | Tested | The flattened picture, not the layers |
| `.kra` | Krita | Preview only, not tested |  |
| `.ora` | OpenRaster | Preview only, not tested |  |
| `.j2k` `.jpc` `.jpf` `.jpx` | Other JPEG 2000 | Not supported |  |
| `.jxr` `.wdp` `.hdp` | JPEG XR | Not supported |  |
| `.bpg` | BPG | Not supported |  |
| `.pcx` | PC Paintbrush | Not supported |  |
| `.sgi` `.rgb` `.bw` | Silicon Graphics image | Not supported |  |
| `.ras` `.sun` | Sun raster | Not supported |  |
| `.xbm` `.xpm` | X11 bitmap and pixmap | Contents only | Shown as the text they are |
| `.xwd` | X11 window dump | Not supported |  |
| `.wbmp` | Wireless bitmap | Not supported |  |
| `.cur` `.ani` | Windows cursor | Not supported |  |
| `.icns` | macOS icon | Not supported |  |
| `.pict` `.pct` | Classic Mac picture | Not supported |  |
| `.wmf` `.emf` | Windows metafile | Not supported |  |
| `.pfm` | Portable float map | Not supported |  |
| `.cin` `.dpx` | Film scan | Not supported |  |
| `.fits` `.fit` | Astronomy image | Not supported |  |
| `.dcm` | Medical scan (DICOM) | Not supported |  |
| `.djvu` `.djv` | DjVu scan | Not supported |  |
| `.mng` | Multiple-image PNG | Not supported |  |
| `.miff` | ImageMagick | Not supported |  |
| `.palm` | Palm bitmap | Not supported |  |
| `.wpg` | WordPerfect graphic | Not supported |  |
| `.iff` `.lbm` | Amiga picture | Not supported |  |
| `.ktx` `.ktx2` `.pvr` `.astc` | Game texture | Not supported |  |
| `.xcf` | GIMP | Not supported | Its format holds no preview |
| `.afphoto` `.afdesign` `.afpub` | Affinity | Not supported |  |
| `.cdr` | CorelDRAW | Not supported |  |
| `.clip` | Clip Studio Paint | Not supported |  |
| `.procreate` | Procreate | Contents only | Listed as a zip |
| `.sai` `.sai2` | PaintTool SAI | Not supported |  |
| `.pdn` | Paint.NET | Not supported |  |
| `.pspimage` | PaintShop Pro | Not supported |  |
| `.aseprite` `.ase` | Aseprite | Not supported |  |
| `.sketch` | Sketch | Preview only, not tested |  |
| `.fig` | Figma | Not supported |  |
| `.xd` | Adobe XD | Contents only | Listed as a zip |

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
| `.crw` | Early Canon | Not tested |  |
| `.dcr` `.kdc` | Kodak | Not tested |  |
| `.iiq` | Phase One | Not tested |  |
| `.mef` | Mamiya | Not tested |  |
| `.mos` | Leaf | Not tested |  |
| `.raw` | Several makers | Not tested |  |
| `.sr2` `.srf` | Early Sony | Not tested |  |
| `.fff` | Hasselblad and Imacon | Not supported |  |
| `.gpr` | GoPro | Not supported |  |
| `.braw` `.r3d` `.ari` | Cinema camera | Not supported |  |

## Video

Played by the system. Tested means a one-second sample played through on Linux with GStreamer; only MP4 has also been checked on macOS and Windows.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.mp4` `.m4v` | MPEG-4 | Tested |  |
| `.mov` | QuickTime | Tested |  |
| `.mkv` | Matroska | Tested | Does not play on macOS |
| `.webm` | WebM | Tested | Does not play on macOS |
| `.avi` | AVI | Tested |  |
| `.flv` `.f4v` | Flash video | Tested |  |
| `.mpg` `.mpeg` | MPEG program stream | Tested |  |
| `.ts` `.mts` `.m2ts` | MPEG transport stream, AVCHD | Tested | `.ts` may also be TypeScript, which is told apart |
| `.mxf` | Broadcast | Tested |  |
| `.ogv` | Ogg video | Tested |  |
| `.vob` | DVD video | Tested |  |
| `.wmv` `.asf` | Windows Media | Tested | Failed on the Linux test machine, which lacks the plug-in; should play on Windows |
| `.3gp` `.3g2` | Phone video | Not tested |  |
| `.divx` | DivX | Not tested |  |
| `.m2v` | Bare MPEG-2 video | Not tested |  |
| `.ogm` | Ogg media | Not tested |  |
| `.rm` `.rmvb` | RealMedia | Not supported |  |
| `.swf` | Flash animation | Not supported |  |
| `.h264` `.h265` `.hevc` `.y4m` | Bare video stream | Not supported |  |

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
| `.aifc` | Compressed AIFF | Not tested |  |
| `.amr` | Phone recording | Not tested |  |
| `.au` `.snd` | Sun audio | Not supported |  |
| `.wv` | WavPack | Not supported |  |
| `.tta` | True Audio | Not supported |  |
| `.ape` | Monkey's Audio | Not supported |  |
| `.dts` | DTS | Not supported |  |
| `.dsf` `.dff` | DSD | Not supported |  |
| `.mid` `.midi` | MIDI | Not supported |  |
| `.mod` `.xm` `.it` `.s3m` | Tracker music | Not supported |  |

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
| `.bgcode` | Binary G-code | Not supported | Shows a message |
| `.f3d` `.f3z` | Fusion | Preview only | Tried with a made-up file only |
| `.fcstd` | FreeCAD | Preview only | Tested with a real file |
| `.sldprt` `.sldasm` `.slddrw` | SolidWorks | Preview only, not tested |  |
| `.ipt` `.iam` `.idw` `.ipn` | Inventor | Preview only, not tested |  |
| `.skp` | SketchUp | Preview only, not tested |  |
| `.blend` | Blender | Preview only, not tested |  |
| `.fbx` | Autodesk FBX | Not supported |  |
| `.dae` | Collada | Contents only | Shown as the XML it is |
| `.3ds` `.max` | 3ds Max | Not supported |  |
| `.ma` | Maya, text | Contents only | Shown as text |
| `.mb` | Maya, binary | Not supported |  |
| `.c4d` | Cinema 4D | Not supported |  |
| `.lwo` | LightWave | Not supported |  |
| `.x3d` `.wrl` `.vrml` | VRML and X3D | Contents only | Shown as text |
| `.usd` `.usda` | Universal Scene Description, text | Contents only | Shown as text |
| `.usdz` | Universal Scene Description, packed | Contents only | Listed as a zip |
| `.usdc` | Universal Scene Description, binary | Not supported |  |
| `.abc` | Alembic | Not supported |  |
| `.3dm` | Rhino | Not supported |  |
| `.catpart` `.catproduct` | CATIA | Not supported |  |
| `.prt` `.asm` | Creo and NX | Not supported |  |
| `.par` `.psm` | Solid Edge | Not supported |  |
| `.jt` | JT | Not supported |  |
| `.x_t` | Parasolid, text | Contents only | Shown as text |
| `.x_b` | Parasolid, binary | Not supported |  |
| `.sat` | ACIS, text | Contents only | Shown as text |
| `.sab` | ACIS, binary | Not supported |  |
| `.brep` `.brp` | OpenCASCADE | Contents only | Shown as text |
| `.scad` | OpenSCAD | Contents only | Shown as the code it is |
| `.ifc` | Building model | Contents only | Shown as text |
| `.rvt` `.rfa` | Revit | Not supported |  |
| `.las` `.laz` `.e57` | Laser scan | Not supported |  |
| `.pcd` `.xyz` | Point cloud | Contents only | Text ones are shown as text |
| `.vox` | MagicaVoxel | Not supported |  |

## Drawings and circuits

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.dxf` | DXF | Tested | In one colour, without text or dimensions; binary DXF is refused |
| `.dwg` | AutoCAD | Preview only | Tested with real files from R14, 2000 and 2018 |
| `.dwf` `.dwfx` | Autodesk design review | Not supported | `.dwfx` is listed as a zip |
| `.dgn` | MicroStation | Not supported |  |
| `.vsdx` | Visio | Contents only | Listed as a zip |
| `.vsd` | Early Visio | Not supported |  |
| `.drawio` | diagrams.net | Contents only | Shown as text |
| `.gbr` `.ger` `.drl` | Gerber and drill files | Contents only | Shown as text |
| `.kicad_pcb` `.kicad_sch` | KiCad | Contents only | Shown as text |
| `.sch` `.brd` | EAGLE | Contents only | Shown as text |
| `.plt` `.hpgl` | Plotter file | Contents only | Shown as text |
| `.shp` | Map shapes | Not supported |  |
| `.geojson` `.kml` `.gpx` | Maps and tracks | Contents only | Shown as text |
| `.kmz` | Google Earth | Contents only | Listed as a zip |

## Documents

Words are shown without layout, except where pages are drawn.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.pdf` | PDF | Tested | Pages are drawn. No text search or copying; protected files are refused |
| `.ai` | Illustrator | Lightly tested | Pages are drawn, if saved PDF-compatible as is usual |
| `.eps` | Encapsulated PostScript | Preview only, not tested | Without a stored preview, shown as code |
| `.ps` | PostScript | Contents only | Shown as code |
| `.xps` `.oxps` | XPS | Contents only | Listed as a zip |
| `.docx` | Word | Lightly tested |  |
| `.doc` | Word 97 to 2003 | Tested |  |
| `.xlsx` | Excel | Lightly tested |  |
| `.xlsm` | Excel with macros | Not tested |  |
| `.xls` | Excel 97 to 2003 | Tested |  |
| `.xlsb` | Excel, binary | Not tested |  |
| `.pptx` | PowerPoint | Lightly tested |  |
| `.ppt` | PowerPoint 97 to 2003 | Tested |  |
| `.docm` `.dotx` `.dotm` `.pptm` `.ppsx` `.potx` `.xltx` | Office templates, macros and shows | Contents only | Listed as a zip |
| `.odt` | OpenDocument text | Lightly tested |  |
| `.ods` `.odp` | OpenDocument sheet and slides | Not tested |  |
| `.odg` | OpenDocument drawing | Contents only | Listed as a zip |
| `.pages` `.numbers` `.key` | Apple iWork | Preview only, not tested |  |
| `.rtf` | Rich text | Lightly tested |  |
| `.epub` | E-book | Not tested |  |
| `.mobi` `.azw` `.azw3` | Kindle | Not supported |  |
| `.fb2` | FictionBook | Contents only | Shown as the XML it is |
| `.cbz` | Comic, zip | Contents only | Listed, not shown as pages |
| `.cbr` | Comic, RAR | Contents only | Listed, not shown as pages |
| `.eml` | Email | Lightly tested |  |
| `.msg` | Outlook message | Tested |  |
| `.mbox` | Mailbox | Contents only | Shown as text |
| `.pst` `.ost` | Outlook mailbox | Not supported |  |
| `.wpd` | WordPerfect | Not supported |  |
| `.wps` | Microsoft Works | Not supported |  |
| `.pub` | Publisher | Not supported |  |
| `.one` | OneNote | Not supported |  |
| `.indd` | InDesign | Not supported |  |
| `.idml` | InDesign exchange | Contents only | Listed as a zip |
| `.qxd` | QuarkXPress | Not supported |  |
| `.chm` | Windows help | Not supported |  |
| `.mpp` | Microsoft Project | Not supported |  |

## Text, code and data

Any file that is text is shown as text, whatever its extension, up to 1 MB. There are no syntax colours.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.txt` `.log` | Plain text | Tested |  |
| `.md` | Markdown | Tested | Shown as written, not formatted |
| `.rst` `.adoc` `.org` `.tex` | Other markup | Contents only | Shown as written |
| `.csv` `.tsv` | Tables | Contents only | Shown as text, not as a grid |
| `.json` `.jsonl` `.xml` `.yaml` `.yml` `.toml` `.ini` `.cfg` `.conf` `.env` `.properties` `.plist` | Data and settings | Contents only | Shown as text; a binary `.plist` as bytes |
| `.html` `.htm` `.css` | Web page | Contents only | Shown as code |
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
| `.mdb` `.accdb` | Access | Not supported |  |
| `.dbf` | dBase | Not supported |  |
| `.parquet` `.avro` `.orc` `.feather` | Big-data table | Not supported |  |
| `.hdf5` `.h5` | Scientific data | Not supported |  |
| `.npy` `.npz` `.mat` | Numeric arrays | Not supported | `.npz` is listed as a zip |
| `.pkl` | Python pickle | Not supported |  |
| `.pcap` `.pcapng` | Network capture | Not supported |  |
| `.evtx` | Windows event log | Not supported |  |

## Fonts

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.ttf` | TrueType | Tested | A sample is drawn |
| `.otf` | OpenType | Not tested | A sample is drawn |
| `.ttc` | Font collection | Not tested | Only its first font |
| `.woff` | Web font | Lightly tested | A sample is drawn |
| `.woff2` | Web font 2 | Not supported |  |
| `.eot` | Early web font | Not supported |  |
| `.pfb` `.pfa` | PostScript Type 1 | Not supported |  |
| `.fon` `.fnt` `.bdf` | Bitmap font | Not supported |  |

## Archives and disk images

Archives are listed. Files inside cannot be opened or taken out.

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
| `.cab` | Windows cabinet | Not tested |  |
| `.deb` | Debian package | Tested |  |
| `.rpm` | Red Hat package | Not tested |  |
| `.cpio` | CPIO | Tested |  |
| `.ar` | Unix archive | Tested |  |
| `.lz` `.lzma` `.lz4` `.br` `.z` | Other compression | Not supported |  |
| `.arj` `.lzh` `.lha` `.ace` `.zoo` `.sit` | Early archives | Not supported |  |
| `.dmg` | macOS disk image | Not supported |  |
| `.img` | Raw disk image | Not supported |  |
| `.vhd` `.vhdx` `.vmdk` `.vdi` `.qcow2` | Virtual disk | Not supported |  |
| `.squashfs` `.snap` `.appimage` | Linux app image | Not supported |  |
| `.msi` | Windows installer | Not supported |  |

## Programs and system files

These open as a hex dump.

| Extension | What it is | Status | Notes |
|---|---|---|---|
| `.exe` `.dll` `.sys` | Windows program | Not supported |  |
| `.so` `.o` `.a` | Unix library | Not supported | `.a` is listed as an archive |
| `.dylib` | macOS library | Not supported |  |
| `.bin` `.rom` `.hex` | Firmware | Not supported | Intel `.hex` is shown as text |
| `.class` `.pyc` `.wasm` | Compiled code | Not supported |  |
| `.lnk` `.url` | Shortcut | Not supported | `.url` is shown as text |
| `.torrent` | Torrent | Not supported |  |
| `.dat` | Anything | Not supported | Recognised by its contents where possible |
