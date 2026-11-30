//! Pictures of the map: backgrounds and token images, fetched from the game
//! server (the GM's own over loopback, a player's GM over pinned TLS),
//! decoded on a thread of their own and kept as textures.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::api::{Api, Asset};
use crate::remote::Remote;

/// The longest side of a texture; larger pictures are scaled down.
const MAX_SIDE: u32 = 4096;
/// Pictures fetched at once.
const MAX_LOADING: usize = 4;
/// How long a picture that failed waits before the next try.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// Where pictures come from.
pub enum Source {
    /// The GM's own server; the GM uploads pictures to the campaign.
    Local { api: Api, campaign_id: String },
    /// A GM's server reached with an invite.
    Remote(Remote),
}

impl Source {
    fn fetch(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        match self {
            Source::Local { api, .. } => api.get_bytes(url),
            Source::Remote(remote) => Ok(remote.get_bytes(url)?),
        }
    }
}

/// What an uploaded picture is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// The background of a scene.
    Background { scene_id: String },
    /// The picture of a token.
    Token { token_id: String },
}

/// A finished upload.
pub struct Uploaded {
    pub purpose: Purpose,
    pub result: anyhow::Result<Asset>,
}

enum Slot {
    Loading,
    Ready(TextureHandle),
    Failed(Instant),
}

/// Textures by asset id, loaded on demand.
pub struct Images {
    source: Option<Arc<Source>>,
    slots: HashMap<String, Slot>,
    loading: usize,
    tx: Sender<(String, Option<ColorImage>)>,
    rx: Receiver<(String, Option<ColorImage>)>,
    up_tx: Sender<Uploaded>,
    up_rx: Receiver<Uploaded>,
    /// Uploads under way.
    pub uploading: usize,
}

impl Default for Images {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        Self {
            source: None,
            slots: HashMap::new(),
            loading: 0,
            tx,
            rx,
            up_tx,
            up_rx,
            uploading: 0,
        }
    }
}

impl Images {
    pub fn with_source(source: Source) -> Self {
        Self {
            source: Some(Arc::new(source)),
            ..Self::default()
        }
    }

    /// The texture of an asset, or `None` while it loads or if it failed.
    pub fn get(&mut self, ctx: &egui::Context, asset_id: &str, url: &str) -> Option<TextureHandle> {
        self.receive(ctx);
        match self.slots.get(asset_id) {
            Some(Slot::Ready(t)) => return Some(t.clone()),
            Some(Slot::Loading) => return None,
            Some(Slot::Failed(at)) if at.elapsed() < RETRY_AFTER => {
                ctx.request_repaint_after(RETRY_AFTER - at.elapsed());
                return None;
            }
            _ => {}
        }
        let source = self.source.clone()?;
        if self.loading >= MAX_LOADING {
            return None;
        }
        self.loading += 1;
        self.slots.insert(asset_id.to_owned(), Slot::Loading);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let id = asset_id.to_owned();
        let url = url.to_owned();
        let spawned = thread::Builder::new().name("image".into()).spawn(move || {
            let image = source
                .fetch(&url)
                .map_err(|e| eprintln!("image {url}: {e:#}"))
                .ok()
                .and_then(|bytes| decode(&bytes));
            let _ = tx.send((id, image));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            self.loading -= 1;
            self.slots
                .insert(asset_id.to_owned(), Slot::Failed(Instant::now()));
        }
        None
    }

    /// Whether this client can upload pictures: the GM's own.
    pub fn can_upload(&self) -> bool {
        matches!(self.source.as_deref(), Some(Source::Local { .. }))
    }

    /// Uploads a picture on a thread; `uploads` returns the outcome.
    pub fn upload(
        &mut self,
        ctx: &egui::Context,
        purpose: Purpose,
        file_name: String,
        bytes: Vec<u8>,
    ) {
        let Some(source) = self.source.clone() else {
            return;
        };
        let kind = match purpose {
            Purpose::Background { .. } => "map",
            Purpose::Token { .. } => "token",
        };
        let tx = self.up_tx.clone();
        let ctx = ctx.clone();
        let spawned = thread::Builder::new().name("upload".into()).spawn(move || {
            let result = match &*source {
                Source::Local { api, campaign_id } => {
                    api.upload_asset(campaign_id, kind, &file_name, &bytes)
                }
                Source::Remote(_) => Err(anyhow::anyhow!("only the GM uploads pictures")),
            };
            let _ = tx.send(Uploaded { purpose, result });
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.uploading += 1;
        }
    }

    /// Uploads finished since the last call.
    pub fn uploads(&mut self) -> Vec<Uploaded> {
        let done: Vec<Uploaded> = self.up_rx.try_iter().collect();
        self.uploading = self.uploading.saturating_sub(done.len());
        done
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((id, image)) = self.rx.try_recv() {
            self.loading = self.loading.saturating_sub(1);
            let slot = match image {
                Some(image) => Slot::Ready(ctx.load_texture(
                    format!("asset-{id}"),
                    image,
                    TextureOptions::LINEAR,
                )),
                None => Slot::Failed(Instant::now()),
            };
            self.slots.insert(id, slot);
        }
    }
}

/// Decodes a picture, scaled down to `MAX_SIDE`.
pub fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes)
        .map_err(|e| eprintln!("image: {e}"))
        .ok()?;
    let image = if image.width().max(image.height()) > MAX_SIDE {
        image.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_scales_down_large_pictures() {
        let big = image::RgbaImage::from_pixel(MAX_SIDE * 2, 10, image::Rgba([10, 20, 30, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(big)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let decoded = decode(&png).unwrap();
        assert_eq!(decoded.size[0], MAX_SIDE as usize);
        assert!(decode(b"not a picture").is_none());
    }
}
