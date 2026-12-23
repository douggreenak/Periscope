//! Shared core of Periscope: folder browsing, image decoding and caching.

mod decode;
mod ffi;
mod folder;
mod loader;

pub use decode::{decode, Error, Frame, Image};
pub use folder::{kind_of, natural_cmp, Folder, MediaKind};
pub use loader::{Loader, PixelOrder};
