//! Card and result images, decoded off the UI thread.
//!
//! A large photo took long enough to decode that the window stalled the first time its card
//! came into view. Only the texture upload, which needs the context, stays on the UI thread.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;

/// How many images decode at once: opening a canvas full of photos starts no more threads.
const MAX_DECODING: usize = 4;
/// A file that does not decode (missing, broken, still being written) waits this long.
const RETRY_AFTER: Duration = Duration::from_secs(3);

pub(crate) enum NodeImage {
    Ready(egui::TextureHandle),
    Loading,
    Missing,
}

#[derive(Default)]
pub(crate) struct NodeImages {
    ready: HashMap<usize, (String, egui::TextureHandle)>,
    decoding: HashMap<usize, (String, Receiver<Option<egui::ColorImage>>)>,
    failed: HashMap<(usize, String), Instant>,
    /// Tests that are not about the thread get their image in the frame that asks.
    #[cfg(test)]
    threaded: bool,
}

fn decode(path: &str) -> Option<egui::ColorImage> {
    let rgba = image::open(path).ok()?.thumbnail(640, 640).to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return None;
    }
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

impl NodeImages {
    /// The node's image for this frame, starting its decode when needed.
    pub(crate) fn load(&mut self, ctx: &egui::Context, node_id: usize, path: &str) -> NodeImage {
        if let Some((cached, handle)) = self.ready.get(&node_id)
            && cached == path
        {
            return NodeImage::Ready(handle.clone());
        }
        let key = (node_id, path.to_string());
        if self
            .failed
            .get(&key)
            .is_some_and(|at| at.elapsed() < RETRY_AFTER)
        {
            return NodeImage::Missing;
        }
        if let Some((decoding, rx)) = self.decoding.get(&node_id) {
            if decoding == path {
                let decoded = match rx.try_recv() {
                    Ok(decoded) => decoded,
                    Err(TryRecvError::Empty) => return NodeImage::Loading,
                    // The decoder panicked on the file: same as a file that does not decode.
                    Err(TryRecvError::Disconnected) => None,
                };
                self.decoding.remove(&node_id);
                return self.finish(ctx, key, decoded);
            }
            // The card moved on to another picture.
            self.decoding.remove(&node_id);
        }
        #[cfg(test)]
        if !self.threaded {
            let decoded = decode(path);
            return self.finish(ctx, key, decoded);
        }
        if self.decoding.len() >= MAX_DECODING {
            return NodeImage::Loading;
        }
        let (tx, rx) = mpsc::channel();
        let (file, repaint) = (path.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(decode(&file));
            repaint.request_repaint();
        });
        self.decoding.insert(node_id, (path.to_string(), rx));
        NodeImage::Loading
    }

    fn finish(
        &mut self,
        ctx: &egui::Context,
        key: (usize, String),
        decoded: Option<egui::ColorImage>,
    ) -> NodeImage {
        let Some(color) = decoded else {
            if self.failed.len() > 256 {
                self.failed.clear();
            }
            self.failed.insert(key, Instant::now());
            return NodeImage::Missing;
        };
        self.failed.remove(&key);
        let (node_id, path) = key;
        let handle = ctx.load_texture(
            format!("node-img-{node_id}"),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.ready.insert(node_id, (path, handle.clone()));
        NodeImage::Ready(handle)
    }

    pub(crate) fn remove(&mut self, node_id: &usize) {
        self.ready.remove(node_id);
        self.decoding.remove(node_id);
    }

    pub(crate) fn clear(&mut self) {
        self.ready.clear();
        self.decoding.clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: impl Fn(&usize) -> bool) {
        self.ready.retain(|id, _| keep(id));
        self.decoding.retain(|id, _| keep(id));
    }

    #[cfg(test)]
    pub(crate) fn get(&self, node_id: &usize) -> Option<&(String, egui::TextureHandle)> {
        self.ready.get(node_id)
    }

    #[cfg(test)]
    pub(crate) fn contains_key(&self, node_id: &usize) -> bool {
        self.ready.contains_key(node_id)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_a_thread() -> NodeImages {
        NodeImages {
            threaded: true,
            ..Default::default()
        }
    }

    fn png(tag: &str, side: u32) -> String {
        png_sized(tag, side, side)
    }

    fn png_sized(tag: &str, width: u32, height: u32) -> String {
        let path =
            std::env::temp_dir().join(format!("pc_nodeimage_{}_{tag}.png", std::process::id()));
        image::RgbaImage::new(width, height).save(&path).unwrap();
        path.display().to_string()
    }

    /// Keeps asking until the answer is no longer "loading".
    fn settled(images: &mut NodeImages, ctx: &egui::Context, id: usize, path: &str) -> NodeImage {
        let started = Instant::now();
        loop {
            match images.load(ctx, id, path) {
                NodeImage::Loading => {
                    assert!(started.elapsed() < Duration::from_secs(10), "no answer");
                    std::thread::yield_now();
                }
                done => return done,
            }
        }
    }

    #[test]
    fn the_first_frame_only_starts_the_decode() {
        let ctx = egui::Context::default();
        let path = png("first", 8);
        let mut images = on_a_thread();
        assert!(matches!(images.load(&ctx, 1, &path), NodeImage::Loading));
        assert!(!images.contains_key(&1), "not decoded on this thread");
        assert!(matches!(
            settled(&mut images, &ctx, 1, &path),
            NodeImage::Ready(_)
        ));
        assert!(images.contains_key(&1));
        assert!(images.decoding.is_empty());
        assert!(matches!(images.load(&ctx, 1, &path), NodeImage::Ready(_)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_file_that_does_not_decode_waits_before_the_next_try() {
        let ctx = egui::Context::default();
        let mut images = on_a_thread();
        let gone = "C:/definitely/not/here.png";
        assert!(matches!(
            settled(&mut images, &ctx, 1, gone),
            NodeImage::Missing
        ));
        // Would start a new decode (Loading) if it were not waiting.
        assert!(matches!(images.load(&ctx, 1, gone), NodeImage::Missing));
        assert!(images.decoding.is_empty());
    }

    #[test]
    fn a_new_picture_replaces_the_one_still_decoding() {
        let ctx = egui::Context::default();
        // Different shapes: every image is scaled to fit 640 px.
        let (a, b) = (png("swap_a", 8), png_sized("swap_b", 16, 8));
        let mut images = on_a_thread();
        assert!(matches!(images.load(&ctx, 1, &a), NodeImage::Loading));
        assert!(matches!(
            settled(&mut images, &ctx, 1, &b),
            NodeImage::Ready(_)
        ));
        let (path, texture) = images.get(&1).unwrap();
        assert_eq!(path, &b);
        assert_eq!(texture.size(), [640, 320], "b's pixels, not a's");
        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
    }

    #[test]
    fn only_a_few_decode_at_once() {
        let ctx = egui::Context::default();
        let path = png("many", 8);
        let mut images = on_a_thread();
        for id in 0..MAX_DECODING + 5 {
            images.load(&ctx, id, &path);
        }
        assert_eq!(images.decoding.len(), MAX_DECODING);
        // The rest start as the first ones end.
        for id in 0..MAX_DECODING + 5 {
            assert!(matches!(
                settled(&mut images, &ctx, id, &path),
                NodeImage::Ready(_)
            ));
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn removing_a_card_drops_its_decode() {
        let ctx = egui::Context::default();
        let path = png("removed", 8);
        let mut images = on_a_thread();
        images.load(&ctx, 1, &path);
        images.remove(&1);
        assert!(images.decoding.is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
