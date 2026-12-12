//! Card images: fetched on worker threads, cached on disk, shown as textures.
//!
//! The UI asks [`ImageCache::get`] every frame it wants a card; the first call
//! queues the download and returns [`ImageState::Loading`], later calls return
//! the texture. Downloaded files live in `<Temp>/CardImages` (the tool's Temp
//! folder from `mtga_core::paths`) under a hash of the URL, so a card is
//! fetched once across runs.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

/// Worker threads that download and decode images.
const WORKERS: usize = 3;
/// Decoded images are scaled down to at most this height; the preview never
/// shows them larger.
const MAX_HEIGHT: u32 = 560;
/// A failed fetch is tried again after this long (a hover after the network
/// came back).
const RETRY_AFTER: Duration = Duration::from_secs(30);
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// What the cache can show for a URL right now.
pub enum ImageState<'a> {
    Loading,
    Ready(&'a TextureHandle),
    Failed,
}

enum Slot {
    Loading,
    Ready(ColorImage),
    Failed(Instant),
}

type Shared = Arc<Mutex<HashMap<String, Slot>>>;

pub struct ImageCache {
    shared: Shared,
    textures: HashMap<String, TextureHandle>,
    jobs: Sender<String>,
}

impl ImageCache {
    /// Start the workers. `ctx` is used to wake the UI when an image arrives.
    pub fn new(ctx: &egui::Context, dir: PathBuf) -> Self {
        let shared: Shared = Arc::default();
        let (jobs, queue) = mpsc::channel::<String>();
        let queue = Arc::new(Mutex::new(queue));
        for n in 0..WORKERS {
            let (shared, queue, dir, ctx) =
                (shared.clone(), queue.clone(), dir.clone(), ctx.clone());
            let spawned = std::thread::Builder::new()
                .name(format!("card-images-{n}"))
                .spawn(move || worker(&shared, &queue, &dir, &ctx));
            if let Err(err) = spawned {
                log::warn!("could not start an image worker: {err}");
            }
        }
        Self {
            shared,
            textures: HashMap::new(),
            jobs,
        }
    }

    /// The image behind `url`, queueing a fetch the first time.
    pub fn get(&mut self, ctx: &egui::Context, url: &str) -> ImageState<'_> {
        if self.textures.contains_key(url) {
            return ImageState::Ready(&self.textures[url]);
        }
        let mut slots = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        match slots.get(url) {
            None => {
                slots.insert(url.to_string(), Slot::Loading);
                drop(slots);
                self.queue(url);
                ImageState::Loading
            }
            Some(Slot::Loading) => ImageState::Loading,
            Some(Slot::Failed(at)) if at.elapsed() >= RETRY_AFTER => {
                slots.insert(url.to_string(), Slot::Loading);
                drop(slots);
                self.queue(url);
                ImageState::Loading
            }
            Some(Slot::Failed(_)) => ImageState::Failed,
            Some(Slot::Ready(_)) => {
                let Some(Slot::Ready(image)) = slots.remove(url) else {
                    return ImageState::Loading;
                };
                drop(slots);
                let texture = ctx.load_texture(url, image, TextureOptions::LINEAR);
                self.textures.insert(url.to_string(), texture);
                ImageState::Ready(&self.textures[url])
            }
        }
    }

    fn queue(&self, url: &str) {
        if self.jobs.send(url.to_string()).is_err() {
            log::warn!("image workers are gone; {url} will not load");
        }
    }
}

fn worker(shared: &Shared, queue: &Mutex<Receiver<String>>, dir: &Path, ctx: &egui::Context) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FETCH_TIMEOUT))
        .build()
        .into();
    loop {
        let url = {
            let queue = queue.lock().unwrap_or_else(|e| e.into_inner());
            match queue.recv() {
                Ok(url) => url,
                Err(_) => return,
            }
        };
        let slot =
            match fetch_cached(dir, &url, |url| download(&agent, url)).and_then(|b| decode(&b)) {
                Ok(image) => Slot::Ready(image),
                Err(err) => {
                    log::warn!("card image {url}: {err}");
                    Slot::Failed(Instant::now())
                }
            };
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(url, slot);
        ctx.request_repaint();
    }
}

fn download(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_vec().map_err(|e| e.to_string())
}

/// 64-bit FNV-1a; stable across runs and Rust versions, unlike `DefaultHasher`.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// File name a URL is cached under.
pub fn cache_file_name(url: &str) -> String {
    format!("{:016x}.img", fnv1a(url))
}

/// The bytes behind `url`: the cached file when there is one, else `fetch`
/// and then cache the result. A failing cache write only loses the cache.
pub fn fetch_cached(
    dir: &Path,
    url: &str,
    fetch: impl FnOnce(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let path = dir.join(cache_file_name(url));
    if let Ok(bytes) = fs::read(&path)
        && !bytes.is_empty()
    {
        if decode(&bytes).is_ok() {
            return Ok(bytes);
        }
        let _ = fs::remove_file(&path); // damaged; fetch again
    }
    let bytes = fetch(url)?;
    decode(&bytes)?;
    if fs::create_dir_all(dir).is_ok() {
        let tmp = path.with_extension("part");
        if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
    Ok(bytes)
}

/// Decode and shrink an image to what the preview needs.
pub fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let mut image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if image.height() > MAX_HEIGHT {
        image = image.resize(u32::MAX, MAX_HEIGHT, image::imageops::FilterType::Triangle);
    }
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn cache_names_are_stable_and_distinct() {
        let a = cache_file_name("https://cards.scryfall.io/large/a.jpg?1");
        assert_eq!(
            a,
            cache_file_name("https://cards.scryfall.io/large/a.jpg?1")
        );
        assert_ne!(
            a,
            cache_file_name("https://cards.scryfall.io/large/a.jpg?2")
        );
        assert_eq!(a.len(), 16 + ".img".len());
        // Reference value, so a change of hash (and a silent cache wipe) is noticed.
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn second_fetch_comes_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Cell::new(0);
        let fetch = |_: &str| {
            calls.set(calls.get() + 1);
            Ok(png(4, 6))
        };
        let first = fetch_cached(dir.path(), "http://x/a.png", fetch).unwrap();
        let second = fetch_cached(dir.path(), "http://x/a.png", |_| Err("offline".into())).unwrap();
        assert_eq!(first, second);
        assert_eq!(calls.get(), 1);
        assert!(dir.path().join(cache_file_name("http://x/a.png")).exists());
    }

    #[test]
    fn damaged_cache_file_is_refetched() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(cache_file_name("u")), b"not an image").unwrap();
        let bytes = fetch_cached(dir.path(), "u", |_| Ok(png(2, 2))).unwrap();
        assert!(decode(&bytes).is_ok());
    }

    #[test]
    fn bad_download_is_an_error_and_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        assert!(fetch_cached(dir.path(), "u", |_| Ok(b"<html>".to_vec())).is_err());
        assert!(fetch_cached(dir.path(), "u", |_| Err("offline".into())).is_err());
        assert!(!dir.path().join(cache_file_name("u")).exists());
    }

    #[test]
    fn decode_shrinks_tall_images() {
        let small = decode(&png(10, 20)).unwrap();
        assert_eq!(small.resolution(), [10, 20]);
        let big = decode(&png(672, 936)).unwrap();
        assert_eq!(big.resolution()[1], MAX_HEIGHT as usize);
        assert!(big.resolution()[0] > 0 && big.resolution()[0] < 672);
    }
}
