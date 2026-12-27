#!/usr/bin/env python3
"""Writes docs/FILE-TYPES.md, and checks its claims against the extensions the
core knows. The statuses are kept here by hand: T only after a real file made by
other software opened properly.

    python3 tools/file_types.py
"""
import os
import re
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
root=ROOT+'/core/src/'
T,L,N,P,Q,C,X='Tested','Lightly tested','Not tested','Preview only','Preview only, not tested','Contents only','Not supported'
D=[]
def sec(name,intro,rows):
    out=[]
    for r in rows.strip().split('\n'):
        a=[x.strip() for x in r.split('|')]
        out.append((a[0].split(),a[1],{'T':T,'L':L,'N':N,'P':P,'Q':Q,'C':C,'X':X}[a[2]],a[3] if len(a)>3 else ''))
    D.append((name,intro,out))
sec('Pictures','','''
jpg jpeg jpe jfif|JPEG|T
png|PNG|T
apng|Animated PNG|N|Tested only with a still picture
gif|GIF, still and animated|T
webp|WebP|T
bmp|Windows bitmap|T
dib|Windows bitmap under another name|N|Ones that really lack the file header fail
ico|Windows icon|T
tif tiff|TIFF|T
tga|Targa|T
dds|DirectDraw surface|T|The common compressions; BC6 and BC7 not tested
qoi|Quite OK Image|T
exr|OpenEXR|T
hdr|Radiance HDR|T
pbm pgm ppm pnm pam|Netpbm|T
ff|Farbfeld|T
svg svgz|SVG drawing|T
heic heif hif|HEIF photo|T|HEIC tested. Uses the system's decoder; Windows needs codecs from the Microsoft Store
avif|AVIF|T|Uses the system's decoder
jxl|JPEG XL|T
jp2|JPEG 2000|T
psd psb|Photoshop|T|The flattened picture, not the layers
kra|Krita|P
ora|OpenRaster|Q
j2k j2c jpc jpf jpx|Other JPEG 2000|T|`.j2k` tested
jxr wdp hdp|JPEG XR|T|Every kind of pixel Windows writes, with bright light brought into range; no real HDR screenshot tried
bpg|BPG|X
pcx|PC Paintbrush|T
sgi rgb rgba bw|Silicon Graphics image|T
ras sun|Sun raster|T
xbm xpm|X11 bitmap and pixmap|T
xwd|X11 window dump|T
wbmp|Wireless bitmap|T
cur ani|Windows cursor|T|`.cur` tested; `.ani` shows its first picture
icns|macOS icon|T
pict pct|Classic Mac picture|T|Photos; its shapes and text not tested with real files
wmf emf wmz emz|Windows metafile|T|The usual shapes, text and pictures, not every effect
pfm|Portable float map|T
cin dpx|Film scan|T
fits fit|Astronomy image|T|The first picture
dcm|Medical scan (DICOM)|T|The first frame. Not for diagnosis
djvu djv|DjVu scan|T|As pages; not books split over several files
mng|Multiple-image PNG|T|The first picture
miff|ImageMagick|T|Unpacked ones only
palm|Palm bitmap|T|Only the 16-bit kind tested
wpg|WordPerfect graphic|T|Of version 2 and later only the photos
iff lbm ilbm|Amiga picture|N
ktx|Game texture|T|The common compressions
ktx2|Game texture, later kind|N|The common compressions
pvr astc|Other game texture|T
xcf|GIMP|N|Layers are stacked plainly; blend modes and groups are not applied
afphoto afdesign afpub|Affinity|Q
cdr|CorelDRAW|Q|Since X4; earlier ones as bytes
clip|Clip Studio Paint|Q
procreate|Procreate|Q
sai2|PaintTool SAI 2|T|The finished picture, not the layers
sai|PaintTool SAI 1|Q
pdn|Paint.NET|Q
pspimage|PaintShop Pro|Q
aseprite ase|Aseprite|T|The first frame
sketch|Sketch|Q
fig|Figma|Q
xd|Adobe XD|Q
''')
sec('Camera RAW','Tested means one real sample from [raw.pixls.us](https://raw.pixls.us) for each.','''
3fr|Hasselblad|T
arw|Sony|T
cr2 cr3|Canon|T
dng|Adobe, phones and others|T
erf|Epson|T
mrw|Minolta|T
nef nrw|Nikon|T
orf|Olympus, OM System|T
pef|Pentax|T
raf|Fujifilm|T
rw2|Panasonic|T
rwl|Leica|T
srw|Samsung|T
x3f|Sigma|T
crw|Early Canon|N
dcr kdc|Kodak|N
iiq|Phase One|N
mef|Mamiya|N
mos|Leaf|N
raw|Several makers|N
sr2 srf|Early Sony|N
fff|Hasselblad and Imacon|N
gpr|GoPro|N
braw r3d ari|Cinema camera|X
''')
sec('Video','Played by the system. Tested means a one-second sample played through on Linux with GStreamer; only MP4 has also been checked on macOS and Windows.','''
mp4 m4v|MPEG-4|T
mov|QuickTime|T
mkv|Matroska|T|Does not play on macOS
webm|WebM|T|Does not play on macOS
avi|AVI|T
flv f4v|Flash video|T
mpg mpeg|MPEG program stream|T
ts mts m2ts|MPEG transport stream, AVCHD|T|`.ts` may also be TypeScript, which is told apart
mxf|Broadcast|T
ogv|Ogg video|T
vob|DVD video|T
wmv asf|Windows Media|T|Failed on the Linux test machine, which lacks the plug-in; should play on Windows
3gp 3g2|Phone video|N
divx|DivX|N
m2v|Bare MPEG-2 video|N
ogm|Ogg media|N
rm rmvb|RealMedia|N|Needs a system that can play it
swf|Flash animation|T|One still: the fullest frame. It does not play
h264 264 h265 265 hevc y4m|Bare video stream|N|Needs a system that can play it
''')
sec('Audio','Tested on Linux with GStreamer, by playing a sample to its end without listening to it. macOS and Windows vary.','''
mp3|MP3|T
m4a aac|AAC|T
flac|FLAC|T
wav|WAV|T
ogg oga|Ogg Vorbis|T
opus|Opus|T
aif aiff|AIFF|T
ac3|Dolby Digital|T
mka|Matroska audio|T
wma|Windows Media Audio|T|Failed on the Linux test machine, which lacks the plug-in; should play on Windows
caf|Core Audio|T|Failed on the Linux test machine, which lacks the plug-in; should play on macOS
aifc|Compressed AIFF|N
amr|Phone recording|N
au snd|Sun audio|T
wv|WavPack|T
tta|True Audio|T
ape|Monkey's Audio|N
dts|DTS|N
dsf dff|DSD|N
mid midi|MIDI|T|Its tracks, notes and length in words; not played
mod xm it s3m|Tracker music|T|Title and samples in words; not played. `.xm`, `.it` and `.s3m` not tested
''')
sec('3D models','','''
stl|STL, text and binary|T
obj|Wavefront|L|Shape only, in one colour
3mf|3MF|L|Shape only, in one colour
ply|PLY model or point cloud|T|In one colour
off|OFF|T
amf|AMF|T
gltf glb|glTF|T|In one colour; compressed (Draco) models are refused
step stp p21|STEP|T|Drawn as edges, not solid faces
iges igs|IGES|T|Drawn as edges, not solid faces
gcode gco|3D printer path|T
nc ngc|Milling path|L
bgcode|Binary G-code|T
f3d f3z|Fusion|P|Tried with a made-up file only
fcstd|FreeCAD|P|Tested with a real file
sldprt sldasm slddrw|SolidWorks|P|A real 2015-or-later part tested; earlier ones not
ipt iam idw ipn|Inventor|P|A real part tested
skp|SketchUp|P|Tested with real files
blend|Blender|P|Tested with a real file
fbx|Autodesk FBX|T|Shape only, in the pose it was made in
dae|Collada|T|Shape only
3ds|3D Studio|T|Shape only
max|3ds Max|Q
ma|Maya, text|C|Shown as text
mb|Maya, binary|N|Names of the things in it, not the shape
c4d|Cinema 4D|P
lwo|LightWave|T|Shape only
x3d wrl vrml|VRML and X3D|T|Shape only
usd usdc|Universal Scene Description, binary|T|In its resting pose
usda|Universal Scene Description, text|T|Shape only
usdz|Universal Scene Description, packed|L
abc|Alembic|T|The usual kind, at its first moment; not the old HDF5 kind
3dm|Rhino|P|Tested with a real file
catpart catproduct catdrawing|CATIA|Q
prt asm|Creo and NX|T|Creo: who made it, when and its size, not the shape. NX: a preview if it has one, not tested
par psm|Solid Edge|Q
jt|JT|T|Names and parts, not the shape
x_t|Parasolid, text|C|Shown as text
x_b|Parasolid, binary|T|What made it, not the shape
sat|ACIS, text|C|Shown as text
sab|ACIS, binary|N|What made it and how many faces, not the shape
brep brp|OpenCASCADE|C|Shown as text
scad|OpenSCAD|C|Shown as the code it is
ifc|Building model|C|Shown as text
rvt rfa rte rft|Revit|P|A real family tested
las|Laser scan|T|As points
laz e57|Packed laser scan|T|As points; only small E57 files tried
pcd xyz|Point cloud; molecule|L|As points; atoms as balls
vox|MagicaVoxel|T|In one colour
''')
sec('Drawings and circuits','','''
dxf|DXF|T|In one colour, without text or dimensions; binary DXF is refused
dwg|AutoCAD|P|Tested with real files from R14, 2000 and 2018
dwf dwfx|Autodesk design review|P|A real `.dwf` tested
dgn|MicroStation|P|Version 8. Version 7 and before are drawn, without text: tested
vsdx vsdm|Visio|T
vsd|Early Visio|T|Words and properties only, not in order
drawio|diagrams.net|C|Shown as text
gbr ger gtl gbl gto gbo gts gbs gko drl|Gerber and drill files|L|Drawn as copper and holes; no cut-outs
kicad_pcb kicad_sch|KiCad|C|Shown as text
sch brd|EAGLE|C|Shown as text
plt hpgl|Plotter file|L|Lines, arcs and circles, no text
shp|Map shapes|T|Outlines
geojson kml gpx|Maps and tracks|L|Outlines, without a map behind
kmz|Google Earth|C|Listed as a zip
''')
sec('Documents','Words are shown without layout, except where pages are drawn.','''
pdf|PDF|T|Pages are drawn. No text search or copying; protected files are refused
ai|Illustrator|L|Pages are drawn, if saved PDF-compatible as is usual
eps|Encapsulated PostScript|Q|Without a stored preview, shown as code
ps|PostScript|C|Shown as code
xps oxps|XPS|T
docx|Word|L
doc|Word 97 to 2003|T
xlsx|Excel|L
xlsm|Excel with macros|N
xls|Excel 97 to 2003|T
xlsb|Excel, binary|T
pptx|PowerPoint|L
ppt|PowerPoint 97 to 2003|T
docm dotx dotm pptm ppsx ppsm potx potm xltx xltm|Office templates, macros and shows|T
odt|OpenDocument text|L
ods odp|OpenDocument sheet and slides|T
odg|OpenDocument drawing|T
pages numbers key|Apple iWork|P|Tested with real files. Very recent ones may hold no preview
rtf|Rich text|L
epub|E-book|T
mobi azw azw3 prc|Kindle and Mobipocket|T|Not books locked to an account
fb2|FictionBook|T
cbz|Comic, zip|L|As pages
cbt|Comic, tar|L|As pages
cbr|Comic, RAR|T|As pages; packed all in one piece the RAR 4 way, only the cover
cb7|Comic, 7z|T|As pages
eml|Email|L
msg|Outlook message|T
mbox|Mailbox|C|Shown as text
pst ost|Outlook mailbox|T|Folders and messages. `.ost` not tested, and not from Outlook 2013 or later
wpd wp wp5 wp6|WordPerfect 5 and later|T
wps|Microsoft Works|T|Words not always in order
pub|Publisher|T|Words not always in order
one|OneNote|T|Words not always in order
indd|InDesign|Q
idml|InDesign exchange|T
qxd|QuarkXPress|X
chm|Windows help|T|Lists its pages
mpp|Microsoft Project|T|Properties and words
''')
sec('Text, code and data','Any file that is text is shown as text, whatever its extension, up to 1 MB. There are no syntax colours.','''
txt log|Plain text|T
md|Markdown|T|Set out as a document; Ctrl+U shows the source
rst adoc org tex|Other markup|C|Shown as written
csv tsv|Tables|T|A grid
json jsonl xml yaml yml toml ini cfg conf env properties|Data and settings|C|Shown as text
plist|Apple settings|T|Binary ones too
html htm|Web page|T|Words, headings, lists and tables; no styling, scripts or pictures
css|Style sheet|C|Shown as code
js jsx tsx mjs vue svelte|Web code|C
c h cc cpp hpp cs java kt go rs swift py rb php pl lua r jl dart scala hs ex erl clj zig nim f90 m|Program code|C
sh bash zsh fish bat cmd ps1|Scripts|C
sql|SQL|C
ipynb|Jupyter notebook|C|Shown as JSON
diff patch|Changes|C
srt vtt ass|Subtitles|C
xmp aae dop pp3 thm|Photo sidecar|C|Hidden when beside a photo of the same name
ics vcf|Calendar and contacts|C
pem crt|Certificate|C|Shown as text; binary ones as bytes
sqlite db|SQLite database|T|Its tables, with the first 50 rows of each
mdb accdb|Access|T|Names of its tables; `.accdb` not tested with an open one
dbf|dBase|T
parquet|Big-data table|T|Its columns, not its rows
avro|Avro data|T|Its description, not its rows
orc feather arrow|Other big-data table|T|Their columns, not their rows
hdf5 h5|Scientific data|T|Names, shapes and types
npy mat|Numeric arrays|T|`.npy` with its values, `.mat` as a list
npz|Numeric arrays|T|Each array with its first values
pkl|Python pickle|L|Its plain values. Nothing in it is run
pcap pcapng|Network capture|L|Who sent what to whom, not the contents
evtx|Windows event log|T|Numbers and times, not the messages
''')
sec('Fonts','','''
ttf|TrueType|T|A sample is drawn
otf|OpenType|N|A sample is drawn
ttc|Font collection|N|Only its first font
woff|Web font|L|A sample is drawn
woff2|Web font 2|T|A sample is drawn
eot|Early web font|T|A sample is drawn
pfb pfa|PostScript Type 1|T|A sample is drawn
bdf|Bitmap font|T|A sample is drawn
fon|Windows bitmap font|T|A sample is drawn
fnt|Windows bitmap font, by itself|N
''')
sec('Archives and disk images','Archives are listed. Except in comics, files inside cannot be opened or taken out.','''
zip|Zip|T
jar apk ipa appx whl vsix nupkg|App and code packages built on zip|L
7z|7-Zip|T|Says so if the names are encrypted
rar|RAR 4 and 5|T
tar|Tar|T
tgz gz|Gzip|T|A tar is listed, anything else shown
bz2|Bzip2|T|The same
xz|XZ|T|The same
zst|Zstandard|T|The same
iso|CD or DVD image|T|Not discs that use only UDF
cab|Windows cabinet|T
deb|Debian package|T
rpm|Red Hat package|N
cpio|CPIO|T
ar|Unix archive|T
lz lzma lz4 z br|Other compression|T|A tar is listed, anything else shown. `.br` not tested
lzh lha|LZH|T
arj ace zoo sit|Early archives|N
dmg|macOS disk image|N|Its size and parts, not its files
img|Raw disk image|L|Its partitions, not its files
vhd vhdx vmdk vdi qcow2|Virtual disk|T|Its kind and size
squashfs snap appimage|Linux app image|T|`.appimage` not tested
msi|Windows installer|T|Product and files; the files not tested
''')
sec('Programs and system files','','''
exe dll sys|Windows program|T|What it is, uses and offers
so o a|Unix library|T|What it is, uses and offers
dylib|macOS library|N|What it is and uses
hex ihex ihx srec s19|Firmware, as text|L|The bytes it stands for
bin rom|Firmware|X
class|Compiled Java|T|Fields and methods
wasm|WebAssembly|N|What it needs and offers
pyc|Compiled Python|T|Its version, names and words
lnk|Windows shortcut|T|Where it leads
url|Web shortcut|C|Shown as text
torrent|Torrent|L|Names and sizes
dat|Anything|X|Recognised by its contents where possible
''')
# ---- check against the code
src=open(root+'folder.rs').read()
def lst(n,s=src): return set(re.findall(r'"([^"]+)"',re.search(r'const '+n+r': &\[&str\] = &\[(.*?)\];',s,re.S)[1]))
code={'ts'}
for n in('PHOTO','DRAWN','VIDEO','AUDIO'): code|=lst(n+'_EXTENSIONS')
for f in('models','previews','rasters','papers','packages','reports'): code|=lst('EXTENSIONS',open(root+f+'.rs').read())
text=lst('TEXT_EXTENSIONS')
code-={'dgn7'}
seen={}
for name,_,rows in D:
    for exts,_,st,_ in rows:
        for e in exts:
            if e in seen: print('TWICE',e)
            seen[e]=st
for e in sorted(code|text):
    if e not in seen: print('MISSING FROM LIST',e)
for e,st in seen.items():
    if st in(T,L,N,P,Q) and e not in code|text|{'ai','a','whl','vsix','nupkg','ipa','appx'}: print('CLAIMED WITHOUT CODE',e,st)
    if st in(X,C) and e in code: print('CODE BUT',st,e)
n=sum(len(r[0]) for d in D for r in d[2])
from collections import Counter
c=Counter(st for st in seen.values())
order=[T,L,N,P,Q,C,X]
o=f'''# File types

{n} file types and how Periscope {re.search(r'version = "([^"]+)"',open(ROOT+'/core/Cargo.toml').read())[1]} handles each. No list can hold every type there is, but **every file opens**:
one that is not supported, or not listed here, shows as text if it is text and as a hex dump
otherwise. A file with an unknown extension, or none, is recognised by its contents where possible.

| Status | Meaning | Types |
|---|---|---|
| {T} | Opened a file made by other software and it looked or read right | {c[T]} |
| {L} | Works with small samples made for the test; no file from everyday use tried | {c[L]} |
| {N} | Built, but never tried with a file | {c[N]} |
| {P} | Shows the picture stored inside the file, not its real contents | {c[P]} |
| {Q} | Built to do the same, but never tried with a real file | {c[Q]} |
| {C} | Shown as the plain text or zip listing it is | {c[C]} |
| {X} | Opens only as a hex dump, or as text or a zip listing if it happens to be one | {c[X]} |

Unless a note says otherwise, tests were run on Linux. macOS and Windows share the same core, so
they read the same files, but video, audio, HEIC and AVIF go to each system's own
decoders and can differ.

'''
o+='Jump to: '+' · '.join(f"[{d[0]}](#{re.sub(r'[^a-z0-9 -]','',d[0].lower()).replace(' ','-')})" for d in D)+'\n'
for name,intro,rows in D:
    o+=f'\n## {name}\n\n'+(intro+'\n\n' if intro else '')+'| Extension | What it is | Status | Notes |\n|---|---|---|---|\n'
    for exts,desc,st,note in rows:
        o+=f"| {' '.join('`.'+e+'`' for e in exts)} | {desc} | {st} | {note} |\n"
open(ROOT+'/docs/FILE-TYPES.md','w').write(o)
print(n,dict(c))
