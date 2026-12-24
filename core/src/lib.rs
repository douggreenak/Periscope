//! Shared core of Periscope: folder browsing, image decoding and caching.

mod decode;
mod develop;
mod disk;
mod ffi;
mod folder;
mod info;
mod loader;
mod pixels;
mod preview;
mod psd;
mod update;

pub use decode::{decode, Error, Frame, Image};
pub use folder::{kind_of, natural_cmp, Folder, MediaKind, Sort};
pub use info::info;
pub use loader::{Loader, PixelOrder};
pub use preview::{embedded_preview, thumbnail};
pub use update::{check as check_for_update, download as download_update, Package, Update};
