//! Kinds of files a person would pick between, for the settings that make
//! Periscope the default program.

/// A name, and the extensions that belong under it.
pub type Group = (&'static str, &'static [&'static str]);

/// Types better left to what runs or edits them, such as programs and web
/// pages, are not offered. No type is in two groups.
pub const GROUPS: &[Group] = &[
    (
        "Pictures",
        &[
            "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "jxl", "tif", "tiff",
            "bmp", "svg", "ico", "icns", "psd", "psb", "jp2", "jxr", "tga", "dds", "exr", "hdr",
            "qoi", "bpg", "ppm", "pcx", "xcf", "kra", "ora", "sai", "sai2", "wmf", "emf", "eps",
            "pict", "fits", "dcm", "dpx",
        ],
    ),
    (
        "Camera RAW",
        &[
            "cr2", "cr3", "crw", "nef", "nrw", "arw", "sr2", "srf", "dng", "raf", "orf", "rw2",
            "rwl", "pef", "srw", "x3f", "3fr", "fff", "iiq", "erf", "kdc", "dcr", "mef", "mos",
            "mrw", "gpr", "ari",
        ],
    ),
    (
        "Videos",
        &[
            "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "mts", "m2ts",
            "3gp", "ogv", "vob", "mxf",
        ],
    ),
    (
        "Sound",
        &[
            "mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "wma", "aiff", "aif", "caf", "amr",
        ],
    ),
    (
        "3D Models",
        &[
            "stl", "obj", "3mf", "ply", "off", "amf", "gltf", "glb", "fbx", "dae", "3ds", "lwo",
            "wrl", "x3d", "usdz", "abc", "vox", "las", "laz", "e57", "pcd", "gcode",
        ],
    ),
    (
        "CAD and Maps",
        &[
            "step", "stp", "iges", "igs", "dxf", "dwg", "f3d", "sldprt", "sldasm", "slddrw", "ipt",
            "iam", "3dm", "skp", "fcstd", "rvt", "gbr", "drl", "plt", "shp", "geojson", "kml",
            "gpx",
        ],
    ),
    (
        "PDFs, Books and Comics",
        &[
            "pdf", "epub", "djvu", "mobi", "azw3", "fb2", "xps", "cbz", "cbr", "cb7", "cbt",
        ],
    ),
    (
        "Documents",
        &[
            "docx", "doc", "odt", "rtf", "wpd", "xlsx", "xls", "ods", "pptx", "ppt", "odp", "vsdx",
            "msg", "eml",
        ],
    ),
    (
        "Text and Data",
        &[
            "txt", "md", "log", "csv", "tsv", "json", "xml", "yaml", "toml", "ini", "sqlite",
            "parquet",
        ],
    ),
    (
        "Archives",
        &[
            "zip", "7z", "rar", "tar", "tgz", "gz", "bz2", "xz", "zst", "cab", "iso", "lzh", "arj",
        ],
    ),
    (
        "Fonts",
        &["ttf", "otf", "ttc", "woff", "woff2", "pfb", "bdf"],
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    #[test]
    fn every_type_is_known_and_listed_once() {
        let mut seen = HashSet::new();
        for (name, types) in super::GROUPS {
            assert!(!types.is_empty(), "{name}");
            for ext in *types {
                assert!(crate::folder::is_known(ext), "{ext} is not known");
                assert!(seen.insert(ext), "{ext} is listed twice");
            }
        }
    }
}
