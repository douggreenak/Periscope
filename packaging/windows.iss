; Installer for Windows. Compiled by the release workflow:
;   iscc /DVersion=1.2.3 packaging\windows.iss
[Setup]
AppId={{6B0E0B6E-6C3B-4B8A-9C55-5B0F6E0E7A21}
AppName=Periscope
AppVersion={#Version}
AppPublisher=Periscope
AppPublisherURL=https://github.com/douggreenak/Periscope
DefaultDirName={autopf}\Periscope
DisableProgramGroupPage=yes
; Installs for the current user, so no administrator is needed.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Periscope-{#Version}-windows-x64-setup
SetupIconFile=..\windows\Periscope\Periscope.ico
UninstallDisplayIcon={app}\Periscope.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes

[Files]
Source: "..\windows\build\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Periscope"; Filename: "{app}\Periscope.exe"
Name: "{autodesktop}\Periscope"; Filename: "{app}\Periscope.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

; Offers Periscope under "Open with" and in Default apps. It does not take over
; any file type by itself.
[Registry]
Root: HKA; Subkey: "Software\Classes\Periscope.Media"; ValueType: string; ValueData: "Periscope file"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Periscope.Media\DefaultIcon"; ValueType: string; ValueData: "{app}\Periscope.exe,0"
Root: HKA; Subkey: "Software\Classes\Periscope.Media\shell\open\command"; ValueType: string; ValueData: """{app}\Periscope.exe"" ""%1"""
; Removed last on uninstall, once the key under it has gone.
Root: HKA; Subkey: "Software\Periscope"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Periscope\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Periscope"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Periscope\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Fast viewer for every kind of file"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Periscope"; ValueData: "Software\Periscope\Capabilities"; Flags: uninsdeletevalue
#define FileType(str Ext) \
  'Root: HKA; Subkey: "Software\Classes\.' + Ext + '\OpenWithProgids"; ValueType: string; ValueName: "Periscope.Media"; ValueData: ""; Flags: uninsdeletevalue' + NewLine + \
  'Root: HKA; Subkey: "Software\Periscope\Capabilities\FileAssociations"; ValueType: string; ValueName: ".' + Ext + '"; ValueData: "Periscope.Media"'
#emit FileType("jpg")
#emit FileType("jpeg")
#emit FileType("png")
#emit FileType("gif")
#emit FileType("bmp")
#emit FileType("webp")
#emit FileType("tif")
#emit FileType("tiff")
#emit FileType("svg")
#emit FileType("ico")
#emit FileType("heic")
#emit FileType("heif")
#emit FileType("avif")
#emit FileType("jxl")
#emit FileType("psd")
#emit FileType("psb")
#emit FileType("cr2")
#emit FileType("cr3")
#emit FileType("nef")
#emit FileType("arw")
#emit FileType("dng")
#emit FileType("raf")
#emit FileType("orf")
#emit FileType("rw2")
#emit FileType("pef")
#emit FileType("3fr")
#emit FileType("mp4")
#emit FileType("mov")
#emit FileType("m4v")
#emit FileType("mkv")
#emit FileType("webm")
#emit FileType("avi")
#emit FileType("mpg")
#emit FileType("mpeg")
#emit FileType("wmv")
#emit FileType("3gp")
#emit FileType("ogv")
#emit FileType("mp3")
#emit FileType("m4a")
#emit FileType("aac")
#emit FileType("flac")
#emit FileType("wav")
#emit FileType("ogg")
#emit FileType("opus")
#emit FileType("wma")
#emit FileType("aif")
#emit FileType("aiff")
#emit FileType("stl")
#emit FileType("obj")
#emit FileType("3mf")
#emit FileType("f3d")
#emit FileType("f3z")
#emit FileType("pdf")
#emit FileType("ttf")
#emit FileType("otf")
#emit FileType("ttc")
#emit FileType("txt")
#emit FileType("md")
#emit FileType("log")
#emit FileType("csv")
#emit FileType("json")
#emit FileType("xml")
#emit FileType("yaml")
#emit FileType("yml")
#emit FileType("toml")
#emit FileType("ini")
#emit FileType("zip")
#emit FileType("tar")
#emit FileType("tgz")
#emit FileType("docx")
#emit FileType("xlsx")
#emit FileType("pptx")
#emit FileType("odt")
#emit FileType("ply")
#emit FileType("off")
#emit FileType("amf")
#emit FileType("gltf")
#emit FileType("glb")
#emit FileType("dxf")
#emit FileType("gcode")
#emit FileType("step")
#emit FileType("stp")
#emit FileType("iges")
#emit FileType("igs")
#emit FileType("dwg")
#emit FileType("sldprt")
#emit FileType("sldasm")
#emit FileType("slddrw")
#emit FileType("ipt")
#emit FileType("iam")
#emit FileType("blend")
#emit FileType("eps")
#emit FileType("ai")
#emit FileType("kra")
#emit FileType("ora")
#emit FileType("sketch")
#emit FileType("fcstd")
#emit FileType("skp")
#emit FileType("woff")
#emit FileType("7z")
#emit FileType("rar")
#emit FileType("gz")
#emit FileType("bz2")
#emit FileType("xz")
#emit FileType("zst")
#emit FileType("iso")
#emit FileType("cab")
#emit FileType("doc")
#emit FileType("xls")
#emit FileType("ppt")
#emit FileType("msg")
#emit FileType("rtf")
#emit FileType("ods")
#emit FileType("odp")
#emit FileType("epub")
#emit FileType("eml")
#emit FileType("sqlite")
#emit FileType("jp2")
#emit FileType("j2k")
#emit FileType("dds")
#emit FileType("tga")
#emit FileType("pcx")
#emit FileType("sgi")
#emit FileType("ras")
#emit FileType("xpm")
#emit FileType("icns")
#emit FileType("wmf")
#emit FileType("emf")
#emit FileType("fits")
#emit FileType("dcm")
#emit FileType("dpx")
#emit FileType("xcf")
#emit FileType("aseprite")
#emit FileType("fbx")
#emit FileType("dae")
#emit FileType("3ds")
#emit FileType("lwo")
#emit FileType("wrl")
#emit FileType("x3d")
#emit FileType("usda")
#emit FileType("vox")
#emit FileType("las")
#emit FileType("pcd")
#emit FileType("3dm")
#emit FileType("rvt")
#emit FileType("rfa")
#emit FileType("catpart")
#emit FileType("max")
#emit FileType("dwf")
#emit FileType("dgn")
#emit FileType("gbr")
#emit FileType("drl")
#emit FileType("plt")
#emit FileType("hpgl")
#emit FileType("shp")
#emit FileType("geojson")
#emit FileType("kml")
#emit FileType("gpx")
#emit FileType("cbz")
#emit FileType("cbr")
#emit FileType("cbt")
#emit FileType("mobi")
#emit FileType("azw3")
#emit FileType("fb2")
#emit FileType("xps")
#emit FileType("wpd")
#emit FileType("wps")
#emit FileType("pub")
#emit FileType("vsd")
#emit FileType("vsdx")
#emit FileType("one")
#emit FileType("chm")
#emit FileType("woff2")
#emit FileType("pfb")
#emit FileType("bdf")
#emit FileType("lzh")
#emit FileType("arj")
#emit FileType("lz4")
#emit FileType("torrent")
#emit FileType("pcap")
#emit FileType("dbf")
#emit FileType("parquet")
#emit FileType("npy")
#emit FileType("h5")
#emit FileType("mid")

[Run]
Filename: "{app}\Periscope.exe"; Description: "Open Periscope"; Flags: nowait postinstall skipifsilent
