use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use crate::decode::{decode, Error, Image};
use crate::disk::{Store, WORTH_KEEPING};
use crate::pixels::swap_red_blue;

/// Byte order of the pixels handed out: GTK and macOS take RGBA, Windows BGRA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelOrder {
    Rgba,
    Bgra,
}

const MB: usize = 1024 * 1024;
const THUMBNAIL_BYTES: usize = 96 * MB;

/// Room for full pictures: less where the computer has under 16 GB.
fn cache_bytes() -> usize {
    (crate::memory::total() / 24).clamp(160 * MB, 640 * MB)
}

/// Room for some thirty screen-sized pictures, or ten on a small computer.
fn quick_bytes() -> usize {
    (crate::memory::total() / 32).clamp(128 * MB, 384 * MB)
}

/// The system's own decoder, for formats the core leaves to it. Given a path and
/// the longest side wanted, it returns pixels in the loader's order.
pub type Fallback = Box<dyn Fn(&Path, u32) -> Option<Image> + Send + Sync>;
/// The longest side to ask of it for the picture at its full size.
pub const FULL: u32 = 16_384;
const WORKERS: usize = 2;
/// Pictures being decoded at once for the screen. A second one lets the newest
/// request start without waiting for the one it replaced.
const FOREGROUND: usize = 2;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    modified: Option<SystemTime>,
    length: u64,
}

impl Key {
    fn new(path: &Path) -> Key {
        let meta = std::fs::metadata(path).ok();
        Key {
            path: path.to_path_buf(),
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            length: meta.map_or(0, |m| m.len()),
        }
    }
}

#[derive(Default)]
struct State {
    /// Finished pictures, least recently used first, each with its copy for
    /// the screen if one was made.
    cache: Vec<(Key, Arc<Image>, Option<Arc<Image>>)>,
    /// The longest side of the screen in its own pixels; 0 if not said.
    screen: u32,
    /// Keys being decoded right now.
    busy: HashMap<Key, ()>,
    queue: VecDeque<PathBuf>,
    closed: bool,
    thumbnails: Vec<((Key, u32), Arc<Image>)>,
    /// Counts calls to `load`; only the latest is still wanted.
    latest: u64,
    /// Calls to `load` that are decoding.
    foreground: usize,
    /// Screen-sized pictures for flipping through, least recently used first,
    /// each with whether it is all the file holds.
    quick: Vec<(Key, Arc<Image>, bool)>,
    quick_busy: HashSet<Key>,
    /// Quick pictures to make, most urgent first.
    ahead: VecDeque<PathBuf>,
    /// Thumbnails the system's decoder is making.
    small_busy: HashSet<(Key, u32)>,
    /// Calls into the system's decoder now running.
    system_running: usize,
    /// Counts the calls into it for the screen; only the latest still waits.
    system_urgent: u64,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    order: PixelOrder,
    store: Option<Store>,
    fallback: OnceLock<Fallback>,
    /// Set if the system's decoder is slow and hungry; see
    /// [`Loader::set_heavy_fallback`].
    heavy: AtomicBool,
}

/// Decodes pictures, remembers recent ones and reads neighbours ahead of time.
pub struct Loader {
    shared: Arc<Shared>,
    /// Exports under way, and whether they were all told to stop.
    exporting: AtomicUsize,
    stop: AtomicBool,
}

impl Loader {
    pub fn new(order: PixelOrder) -> Loader {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            order,
            store: Store::user(),
            fallback: OnceLock::new(),
            heavy: AtomicBool::new(false),
        });
        for _ in 0..WORKERS {
            let shared = shared.clone();
            std::thread::spawn(move || worker(&shared));
        }
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        for _ in 0..cores.saturating_sub(2).clamp(2, 6) {
            let shared = shared.clone();
            std::thread::spawn(move || reader(&shared));
        }
        Loader {
            shared,
            exporting: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        }
    }

    /// Sets the decoder for what the core cannot read. Only the first counts.
    pub fn set_fallback(&self, fallback: Fallback) {
        let _ = self.shared.fallback.set(fallback);
    }

    /// As `set_fallback`, for a decoder that takes seconds and hundreds of
    /// megabytes for one photo. Few calls to it then run at once, and what it
    /// makes is kept: full pictures from `load`, and `system_thumbnail`.
    pub fn set_heavy_fallback(&self, fallback: Fallback) {
        self.shared.heavy.store(true, Ordering::SeqCst);
        self.set_fallback(fallback);
    }

    /// A picture to show without any wait, if one is ready: the full one, or a
    /// screen-sized one. The flag says there is nothing more to load.
    pub fn quick_ready(&self, path: &Path) -> Option<(Arc<Image>, bool)> {
        let key = Key::new(path);
        let state = self.shared.state.lock().unwrap();
        state.ready(&key)
    }

    /// As `quick_ready`, but makes the picture if need be. Blocks.
    pub fn quick(&self, path: &Path) -> Result<(Arc<Image>, bool), Error> {
        self.shared.quick(path, false)
    }

    /// Says how long the screen's longest side is, in its own pixels. Much
    /// larger pictures then get a copy that size made as they are decoded, which
    /// is far quicker to draw than the whole of them.
    pub fn set_screen(&self, long: u32) {
        self.shared.state.lock().unwrap().screen = long;
    }

    /// The copy for the screen of a picture that is kept in full, if it is large
    /// enough to have one. Takes a moment should it still need making.
    pub fn screen_copy(&self, path: &Path) -> Option<Arc<Image>> {
        let key = Key::new(path);
        let (image, screen) = {
            let state = self.shared.state.lock().unwrap();
            let (_, image, copy) = state.cache.iter().find(|(k, ..)| *k == key)?;
            if copy.is_some() {
                return copy.clone();
            }
            (image.clone(), state.screen)
        };
        let made = for_screen(&image, screen)?;
        let mut state = self.shared.state.lock().unwrap();
        if let Some((.., copy)) = state.cache.iter_mut().find(|(k, ..)| *k == key) {
            *copy = Some(made.clone());
        }
        Some(made)
    }

    /// Replaces the list of quick pictures to make, most urgent first.
    pub fn read_ahead(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut state = self.shared.state.lock().unwrap();
        state.ahead = paths.into_iter().collect();
        self.shared.changed.notify_all();
    }

    /// Returns the picture on screen now, decoding it unless it is cached or
    /// on its way. Blocks, so call it from a background thread.
    ///
    /// Only the latest call matters: an older one that has not started decoding
    /// gives up with [`Error::Failed`], so that holding an arrow key does not
    /// queue up every picture passed.
    pub fn load(&self, path: &Path) -> Result<Arc<Image>, Error> {
        let ticket = {
            let mut state = self.shared.state.lock().unwrap();
            state.latest += 1;
            self.shared.changed.notify_all();
            state.latest
        };
        self.shared.load(path, Some(ticket), true)
    }

    /// Saves a file in another format; see [`crate::export()`]. Pictures that the
    /// core cannot read go through the system's decoder. Blocks.
    pub fn export(
        &self,
        path: &Path,
        id: &str,
        folder: &Path,
        progress: crate::Progress,
    ) -> Result<PathBuf, String> {
        let system = |path: &Path| {
            let image = self.shared.fallback.get()?(path, FULL)?;
            // Swapping twice gives the usual order again.
            Some(self.shared.ordered(image))
        };
        self.exporting.fetch_add(1, Ordering::SeqCst);
        let result = crate::export(path, id, folder, Some(&system), &mut |done| {
            !self.stop.load(Ordering::SeqCst) && progress(done)
        });
        self.exporting.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// How many exports are under way.
    pub fn exporting(&self) -> usize {
        self.exporting.load(Ordering::SeqCst)
    }

    /// Stops them all, for the app to close, and waits a moment for them to
    /// clear up after themselves.
    pub fn stop_exports(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while self.exporting() > 0 && start.elapsed().as_secs() < 3 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Lets go of every picture kept, for an app that stays open out of sight.
    pub fn rest(&self) {
        let mut state = self.shared.state.lock().unwrap();
        state.queue.clear();
        state.ahead.clear();
        // Freed after the lock is, as there may be a gigabyte.
        let kept = (
            std::mem::take(&mut state.cache),
            std::mem::take(&mut state.quick),
            std::mem::take(&mut state.thumbnails),
        );
        drop(state);
        drop(kept);
    }

    /// How many threads are worth making thumbnails on.
    pub fn thumbnail_threads() -> usize {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        (cores / 2).clamp(2, 6)
    }

    /// A small picture for a strip or grid, cached. Blocks.
    pub fn thumbnail(&self, path: &Path, max: u32) -> Result<Arc<Image>, Error> {
        let key = (Key::new(path), max);
        {
            let state = self.shared.state.lock().unwrap();
            if let Some((_, image)) = state.thumbnails.iter().find(|(k, _)| *k == key) {
                return Ok(image.clone());
            }
        }
        // A picture already decoded for the screen only needs shrinking.
        let ready = self.shared.state.lock().unwrap().ready(&key.0);
        let image = match ready {
            // Already in the loader's order.
            Some((picture, _)) => {
                Arc::new(crate::preview::shrink_first(&picture, max.clamp(16, 2048))?)
            }
            None => Arc::new(self.shared.ordered(self.shared.small(&key.0, max)?)),
        };
        let mut state = self.shared.state.lock().unwrap();
        state.keep_thumbnail(key, image.clone());
        Ok(image)
    }

    /// A thumbnail by way of the system's decoder, for a file `thumbnail` could
    /// not read. Kept like any other, and made once however many ask. Blocks.
    pub fn system_thumbnail(&self, path: &Path, max: u32) -> Result<Arc<Image>, Error> {
        let shared = &*self.shared;
        let key = (Key::new(path), max);
        let mut state = shared.state.lock().unwrap();
        loop {
            if let Some((_, image)) = state.thumbnails.iter().find(|(k, _)| *k == key) {
                return Ok(image.clone());
            }
            if !state.small_busy.contains(&key) {
                break;
            }
            state = shared.changed.wait(state).unwrap();
        }
        state.small_busy.insert(key.clone());
        drop(state);
        let _busy = SmallBusy(shared, key.clone());

        let (file, start) = (&key.0, Instant::now());
        let image = shared.system(path, max, false)?;
        // The store keeps the usual order; swapping twice gives it back.
        if let Some(store) = shared
            .store
            .as_ref()
            .filter(|_| start.elapsed() >= WORTH_KEEPING)
        {
            let usual = shared.ordered(image.clone());
            store.write(path, file.modified, file.length, max, &usual);
        }
        let image = Arc::new(image);
        let mut state = shared.state.lock().unwrap();
        state.keep_thumbnail(key.clone(), image.clone());
        Ok(image)
    }

    /// Replaces the read-ahead list; the first path is the most urgent.
    pub fn prefetch(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut state = self.shared.state.lock().unwrap();
        state.queue = paths.into_iter().collect();
        self.shared.changed.notify_all();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().closed = true;
        self.shared.changed.notify_all();
    }
}

impl State {
    fn ready(&self, key: &Key) -> Option<(Arc<Image>, bool)> {
        if let Some((_, image, _)) = self.cache.iter().find(|(k, ..)| k == key) {
            return Some((image.clone(), true));
        }
        let (_, image, complete) = self.quick.iter().find(|(k, ..)| k == key)?;
        Some((image.clone(), *complete))
    }

    /// Adds a full picture, dropping the oldest beyond the budget.
    fn keep(&mut self, key: Key, image: Arc<Image>, copy: Option<Arc<Image>>) {
        self.cache.retain(|(k, ..)| k.path != key.path);
        self.cache.push((key, image, copy));
        let size = |(_, image, copy): &(Key, Arc<Image>, Option<Arc<Image>>)| {
            image.bytes() + copy.as_ref().map_or(0, |c| c.bytes())
        };
        let mut total: usize = self.cache.iter().map(size).sum();
        while total > cache_bytes() && self.cache.len() > 1 {
            total -= size(&self.cache.remove(0));
        }
    }

    fn keep_thumbnail(&mut self, key: (Key, u32), image: Arc<Image>) {
        self.thumbnails.push((key, image));
        let mut total: usize = self.thumbnails.iter().map(|(_, i)| i.bytes()).sum();
        while total > THUMBNAIL_BYTES && self.thumbnails.len() > 1 {
            total -= self.thumbnails.remove(0).1.bytes();
        }
    }

    fn keep_quick(&mut self, key: Key, image: Arc<Image>, complete: bool) {
        self.quick.retain(|(k, ..)| k.path != key.path);
        self.quick.push((key, image, complete));
        let mut total: usize = self.quick.iter().map(|(_, i, _)| i.bytes()).sum();
        while total > quick_bytes() && self.quick.len() > 1 {
            total -= self.quick.remove(0).1.bytes();
        }
    }
}

/// A copy of a still picture to fit the screen, where the picture is so much
/// larger that drawing all of it would be felt.
fn for_screen(image: &Image, screen: u32) -> Option<Arc<Image>> {
    let long = image.width.max(image.height);
    if screen == 0 || image.frames.len() != 1 || long <= screen.saturating_add(screen / 4) {
        return None;
    }
    crate::preview::shrink_first(image, screen)
        .ok()
        .map(Arc::new)
}

/// A small picture of a file, made anew. Of a video, one of its frames.
fn thumbnail(path: &Path, max: u32) -> Result<Image, Error> {
    if crate::folder::kind_of(path) != crate::folder::MediaKind::Video {
        return crate::preview::thumbnail(path, max);
    }
    let png = crate::export::media::frame(path, max).ok_or(Error::Unsupported)?;
    let picture = image::load_from_memory_with_format(&png, image::ImageFormat::Png);
    let picture = picture.map_err(|e| Error::Failed(e.to_string()))?;
    Ok(crate::decode::finish(picture, None))
}

/// Releases a system thumbnail's claim even if the decoder panics.
struct SmallBusy<'a>(&'a Shared, (Key, u32));

impl Drop for SmallBusy<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().small_busy.remove(&self.1);
        self.0.changed.notify_all();
    }
}

/// Gives back a place at the system's decoder.
struct Place<'a>(&'a Shared);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().system_running -= 1;
        self.0.changed.notify_all();
    }
}

/// Releases a quick picture's claim even if a decoder panics.
struct QuickBusy<'a>(&'a Shared, Key);

impl Drop for QuickBusy<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().quick_busy.remove(&self.1);
        self.0.changed.notify_all();
    }
}

/// Clears the busy mark even if a decoder panics, so no caller waits forever.
struct Busy<'a>(&'a Shared, Key, bool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.busy.remove(&self.1);
        state.foreground -= usize::from(self.2);
        drop(state);
        self.0.changed.notify_all();
    }
}

impl Shared {
    fn ordered(&self, mut image: Image) -> Image {
        if self.order == PixelOrder::Bgra {
            for frame in &mut image.frames {
                swap_red_blue(&mut frame.pixels);
            }
        }
        image
    }

    fn copy_of(&self, image: &Image) -> Option<Arc<Image>> {
        let screen = self.state.lock().unwrap().screen;
        for_screen(image, screen)
    }

    /// Asks the system's decoder, waiting for a place if it is a heavy one.
    /// The picture for the screen (`urgent`) has a place more than the rest, and
    /// stops waiting once another has been asked for.
    fn system(&self, path: &Path, max: u32, urgent: bool) -> Result<Image, Error> {
        let fallback = self.fallback.get().ok_or(Error::Unsupported)?;
        let _place = if self.heavy.load(Ordering::SeqCst) {
            let usual = if crate::memory::total() >= 12_000 * MB {
                2
            } else {
                1
            };
            let room = usual + usize::from(urgent);
            let mut state = self.state.lock().unwrap();
            state.system_urgent += u64::from(urgent);
            let ticket = state.system_urgent;
            self.changed.notify_all();
            loop {
                if urgent && state.system_urgent != ticket {
                    return Err(Error::Failed("no longer wanted".into()));
                }
                if state.system_running < room {
                    break;
                }
                state = self.changed.wait(state).unwrap();
            }
            state.system_running += 1;
            Some(Place(self))
        } else {
            None
        };
        fallback(path, max).ok_or(Error::Unsupported)
    }

    /// `ahead` is set for pictures made before anyone asks to see them.
    fn quick(&self, path: &Path, ahead: bool) -> Result<(Arc<Image>, bool), Error> {
        let key = Key::new(path);
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(ready) = state.ready(&key) {
                // Asked for again, so the last to be dropped.
                if let Some(at) = state.quick.iter().position(|(k, ..)| *k == key) {
                    let entry = state.quick.remove(at);
                    state.quick.push(entry);
                }
                return Ok(ready);
            }
            if !state.quick_busy.contains(&key) {
                break;
            }
            state = self.changed.wait(state).unwrap();
        }
        state.quick_busy.insert(key.clone());
        drop(state);
        let _busy = QuickBusy(self, key.clone());

        let made = std::panic::catch_unwind(|| crate::preview::quick(path))
            .unwrap_or_else(|_| Err(Error::Failed("the decoder crashed".into())));
        let (image, complete) = match made {
            Ok((image, complete)) => (self.ordered(image), complete),
            // A heavy decoder is as slow for a smaller picture, so the one
            // for the screen is made in full, once.
            Err(Error::Unsupported) if !ahead && self.heavy.load(Ordering::SeqCst) => {
                return Ok((self.load(path, None, true)?, true));
            }
            Err(Error::Unsupported) => {
                (self.system(path, crate::preview::QUICK_MAX, !ahead)?, false)
            }
            Err(e) => return Err(e),
        };
        let image = Arc::new(image);
        let copy = self.copy_of(&image).filter(|_| complete);
        let mut state = self.state.lock().unwrap();
        // A complete picture is the full one: no need to decode it again.
        if complete {
            state.keep(key, image.clone(), copy);
        } else {
            state.keep_quick(key, image.clone(), false);
        }
        Ok((image, complete))
    }

    /// A thumbnail from disk, or a new one that is saved if it was slow.
    fn small(&self, key: &Key, max: u32) -> Result<Image, Error> {
        let Key {
            path,
            modified,
            length,
        } = key;
        let store = self.store.as_ref();
        if let Some(kept) = store.and_then(|s| s.read(path, *modified, *length, max)) {
            return Ok(kept);
        }
        let start = Instant::now();
        // A decoder bug must not take the app down from a background thread.
        let image = std::panic::catch_unwind(|| thumbnail(path, max))
            .unwrap_or_else(|_| Err(Error::Failed("the decoder crashed".into())))?;
        if let Some(store) = store.filter(|_| start.elapsed() >= WORTH_KEEPING) {
            store.write(path, *modified, *length, max, &image);
        }
        Ok(image)
    }

    /// `ticket` is set for `Loader::load`; `urgent` for anything on screen.
    fn load(&self, path: &Path, ticket: Option<u64>, urgent: bool) -> Result<Arc<Image>, Error> {
        let key = Key::new(path);
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(at) = state.cache.iter().position(|(k, ..)| *k == key) {
                let entry = state.cache.remove(at);
                let image = entry.1.clone();
                state.cache.push(entry);
                return Ok(image);
            }
            if ticket.is_some_and(|t| t != state.latest) {
                return Err(Error::Failed("no longer wanted".into()));
            }
            let full = ticket.is_some() && state.foreground >= FOREGROUND;
            if !full && !state.busy.contains_key(&key) {
                break;
            }
            state = self.changed.wait(state).unwrap();
        }
        state.busy.insert(key.clone(), ());
        state.foreground += usize::from(ticket.is_some());
        drop(state);
        let busy = Busy(self, key.clone(), ticket.is_some());

        // A decoder bug must show as a broken file, not take the app down.
        let decoded = std::panic::catch_unwind(|| decode(path))
            .unwrap_or_else(|_| Err(Error::Failed("the decoder crashed".into())));
        let image = match decoded {
            Ok(image) => self.ordered(image),
            Err(Error::Unsupported) if self.heavy.load(Ordering::SeqCst) => {
                self.system(path, FULL, urgent)?
            }
            Err(e) => return Err(e),
        };
        let image = Arc::new(image);

        let copy = self.copy_of(&image);
        self.state.lock().unwrap().keep(key, image.clone(), copy);
        drop(busy);
        Ok(image)
    }
}

fn worker(shared: &Shared) {
    loop {
        let path = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.closed {
                    return;
                }
                if let Some(path) = state.queue.pop_front() {
                    break path;
                }
                state = shared.changed.wait(state).unwrap();
            }
        };
        // Errors are reported when the picture is actually asked for.
        let _ = shared.load(&path, None, false);
    }
}

/// Makes the quick pictures that are coming up.
fn reader(shared: &Shared) {
    loop {
        let path = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.closed {
                    return;
                }
                if let Some(path) = state.ahead.pop_front() {
                    break path;
                }
                state = shared.changed.wait(state).unwrap();
            }
        };
        let _ = shared.quick(&path, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_request_waits_for_a_slot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        image::RgbaImage::new(4, 4).save(&path).unwrap();
        let loader = Arc::new(Loader::new(PixelOrder::Rgba));
        // Pretend both slots are taken by slow pictures.
        loader.shared.state.lock().unwrap().foreground = FOREGROUND;
        let spawn = || {
            let (loader, path) = (loader.clone(), path.clone());
            std::thread::spawn(move || loader.load(&path).is_ok())
        };
        let first = spawn();
        while loader.shared.state.lock().unwrap().latest < 1 {
            std::thread::yield_now();
        }
        let second = spawn();
        // The first gives up as soon as the second arrives.
        assert!(!first.join().unwrap());
        loader.shared.state.lock().unwrap().foreground = 0;
        loader.shared.changed.notify_all();
        assert!(second.join().unwrap());
        assert_eq!(loader.shared.state.lock().unwrap().foreground, 0);
    }
}
