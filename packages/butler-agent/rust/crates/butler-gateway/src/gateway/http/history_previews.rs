//! Fetch and persist a preview only when a browser card requests it.
use super::{
    favicons::{disk, policy},
    image_fetch,
};
use image::{ImageFormat, ImageReader, imageops::FilterType};
use reqwest::{Url, header::HeaderValue};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, Semaphore};

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const CACHE_LIMIT: u64 = 20 * 1024 * 1024;
const FORMATS: [&str; 2] = ["jpg", "miss"];

pub(super) struct Previews {
    root: Option<PathBuf>,
    keys: [Arc<Mutex<()>>; 32],
    outbound: Semaphore,
    writes: Arc<Mutex<()>>,
}

impl Previews {
    pub(super) fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            keys: std::array::from_fn(|_| Arc::new(Mutex::new(()))),
            outbound: Semaphore::new(4),
            writes: Arc::new(Mutex::new(())),
        }
    }

    pub(super) async fn load(
        &self,
        recorded: &str,
        agent: Option<&HeaderValue>,
    ) -> Option<Vec<u8>> {
        let url = Url::parse(recorded).ok()?;
        let key = disk::key(recorded);
        let slot = usize::from_str_radix(&key[..2], 16).ok()? % self.keys.len();
        let guard = self.keys[slot].clone().lock_owned().await;
        if let Some(root) = self.root.clone() {
            let key = key.clone();
            if let Some(image) = tokio::task::spawn_blocking(move || cached(&root, &key))
                .await
                .ok()?
            {
                return image;
            }
        }
        let _permit = self.outbound.acquire().await.ok()?;
        let fetched = tokio::time::timeout(
            Duration::from_millis(3500),
            image_fetch::request(
                url,
                None,
                agent,
                INPUT_LIMIT,
                false,
                "browser-preview",
                || {},
            ),
        )
        .await
        .ok()
        .flatten();
        let image = match fetched {
            Some((bytes, _)) => tokio::task::spawn_blocking(move || jpeg(bytes))
                .await
                .ok()?,
            None => None,
        };
        if let Some(root) = self.root.clone() {
            let write = self.writes.clone().lock_owned().await;
            let copy = image.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let (_guard, _write) = (guard, write);
                let (bytes, ext) = copy
                    .as_deref()
                    .map_or((&[][..], "miss"), |bytes| (bytes, "jpg"));
                disk::write(&root, &key, bytes, ext, &FORMATS, CACHE_LIMIT)
            })
            .await;
        }
        image
    }
}

fn cached(root: &Path, key: &str) -> Option<Option<Vec<u8>>> {
    let path = root.join(format!("{key}.jpg"));
    if fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= CACHE_LIMIT) {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(CACHE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 <= CACHE_LIMIT
            && policy::raster(&bytes) == Some(("image/jpeg", "jpg"))
        {
            return Some(Some(bytes));
        }
    }
    let miss = fs::metadata(root.join(format!("{key}.miss"))).ok()?;
    (miss.is_file() && miss.modified().ok()?.elapsed().ok()? <= Duration::from_hours(24))
        .then_some(None)
}

fn jpeg(bytes: Vec<u8>) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    if image.width() > 640 {
        image = image.resize(640, image.height(), FilterType::Triangle);
    }
    let image = image::DynamicImage::ImageRgb8(image.to_rgb8());
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Jpeg).ok()?;
    Some(out.into_inner())
}
