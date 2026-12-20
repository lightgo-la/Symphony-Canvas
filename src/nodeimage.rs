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

/// Most pictures held when zoomed-out tiles ask for more.
const MAX_ON_TILES: usize = 200;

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
    /// The egui pass that last drew each ready picture: tiles past the limit take the place
    /// of the ones drawn longest ago.
    used: HashMap<usize, u64>,
    /// A pass in which no picture could be freed: the rest of its tiles need not look again.
    full_in: Option<u64>,
    /// Tests that are not about the thread get their image in the frame that asks.
    #[cfg(test)]
    threaded: bool,
    /// The largest side a picture is decoded at; 0 is a card's `CARD_SIDE`.
    side: u32,
}

/// A card shows its picture small: 640 px is sharp there and quick to decode.
const CARD_SIDE: u32 = 640;
/// A picture on the canvas is resized up to the whole view: decoded sharper.
pub(crate) const CANVAS_SIDE: u32 = 2048;

/// The largest picture side a card decodes. A crafted header can claim a huge size; the
/// release build aborts on a panic or an out-of-memory, so the decoder must refuse it first.
pub(crate) const MAX_SIDE: u32 = 16_384;
/// The most one decode may allocate: up to MAX_DECODING run at once, so this keeps them under
/// 1 GiB together (still room for a 64 MP photo).
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

/// A picture file, within the limits above.
pub(crate) fn read(path: &str) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    reader.limits(limits());
    reader.decode().ok()
}

fn decode(path: &str, side: u32) -> Option<egui::ColorImage> {
    let img = read(path)?;
    // `thumbnail` also enlarges. A card's picture always was (to 640 px); a canvas picture
    // stays its own size when smaller: enlarged to 2048 px, a small one took 16 MB.
    let img = if side == CARD_SIDE || img.width() > side || img.height() > side {
        img.thumbnail(side, side)
    } else {
        img
    };
    let rgba = img.to_rgba8();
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
    /// A cache whose pictures are decoded up to `side` pixels.
    pub(crate) fn with_side(side: u32) -> Self {
        Self {
            side,
            ..Self::default()
        }
    }

    fn side(&self) -> u32 {
        if self.side == 0 { CARD_SIDE } else { self.side }
    }

    /// The node's image for this frame, starting its decode when needed.
    pub(crate) fn load(&mut self, ctx: &egui::Context, node_id: usize, path: &str) -> NodeImage {
        if let Some((cached, handle)) = self.ready.get(&node_id)
            && cached == path
        {
            self.used.insert(node_id, ctx.cumulative_pass_nr());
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
                    // The thread ended without an answer (a debug-build panic; the release
                    // build aborts instead, which is why `limits` refuses huge files first).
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
            let decoded = decode(path, self.side());
            return self.finish(ctx, key, decoded);
        }
        if self.decoding.len() >= MAX_DECODING {
            // A card scrolled away mid-decode never asks again, so its finished slot would
            // stay taken and every later picture would read "loading" forever.
            self.collect_finished(ctx);
        }
        if self.decoding.len() >= MAX_DECODING {
            return NodeImage::Loading;
        }
        let (tx, rx) = mpsc::channel();
        let (file, repaint, side) = (path.to_string(), ctx.clone(), self.side());
        std::thread::spawn(move || {
            let _ = tx.send(decode(&file, side));
            repaint.request_repaint();
        });
        self.decoding.insert(node_id, (path.to_string(), rx));
        NodeImage::Loading
    }

    /// The same for a card drawn as a tile: zoomed out, thousands can be in view at once, and
    /// each picture holds over a megabyte of graphics memory. Past the limit, a picture no
    /// tile drew of late makes room; with none, no picture.
    pub(crate) fn load_for_tile(
        &mut self,
        ctx: &egui::Context,
        node_id: usize,
        path: &str,
    ) -> Option<egui::TextureHandle> {
        if self.ready.len() + self.decoding.len() >= MAX_ON_TILES
            && !self.ready.contains_key(&node_id)
            && !self.decoding.contains_key(&node_id)
            && !self.free_oldest(ctx)
        {
            return None;
        }
        match self.load(ctx, node_id, path) {
            NodeImage::Ready(tex) => Some(tex),
            NodeImage::Loading | NodeImage::Missing => None,
        }
    }

    /// Drops the picture drawn longest ago, when neither this pass nor the one before drew
    /// it. The limit was never freed before: once 200 pictures were held, every other tile
    /// showed its symbol for the rest of the session, wherever the view went.
    fn free_oldest(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.cumulative_pass_nr();
        if self.full_in == Some(now) {
            return false;
        }
        let recent = now.saturating_sub(1);
        let oldest = self
            .ready
            .keys()
            .map(|id| (self.used.get(id).copied().unwrap_or(0), *id))
            .filter(|(at, _)| *at < recent)
            .min();
        let Some((_, id)) = oldest else {
            // Every picture held was drawn just now: later tiles of this pass find the same.
            self.full_in = Some(now);
            return false;
        };
        self.ready.remove(&id);
        self.used.remove(&id);
        true
    }

    /// Frees the slots of decodes that ended, keeping their pictures for when the card
    /// comes back into view.
    fn collect_finished(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        for (node_id, (path, rx)) in &self.decoding {
            match rx.try_recv() {
                Ok(decoded) => done.push((*node_id, path.clone(), decoded)),
                Err(TryRecvError::Disconnected) => done.push((*node_id, path.clone(), None)),
                Err(TryRecvError::Empty) => {}
            }
        }
        for (node_id, path, decoded) in done {
            self.decoding.remove(&node_id);
            self.finish(ctx, (node_id, path), decoded);
        }
    }

    fn finish(
        &mut self,
        ctx: &egui::Context,
        key: (usize, String),
        decoded: Option<egui::ColorImage>,
    ) -> NodeImage {
        let Some(color) = decoded else {
            // Only waits that ran out go: clearing them all let 257 or more missing pictures
            // be tried again at once, every frame, with a thread and a repaint each.
            if self.failed.len() > 256 {
                self.failed.retain(|_, at| at.elapsed() < RETRY_AFTER);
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
        self.used.insert(node_id, ctx.cumulative_pass_nr());
        NodeImage::Ready(handle)
    }

    pub(crate) fn remove(&mut self, node_id: &usize) {
        self.ready.remove(node_id);
        self.used.remove(node_id);
        self.decoding.remove(node_id);
    }

    pub(crate) fn clear(&mut self) {
        self.ready.clear();
        self.used.clear();
        self.decoding.clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: impl Fn(&usize) -> bool) {
        self.ready.retain(|id, _| keep(id));
        self.used.retain(|id, _| keep(id));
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
    fn tiles_stop_loading_pictures_at_the_limit() {
        let ctx = egui::Context::default();
        let path = png("tiles", 2);
        let mut images = NodeImages::default();
        let shown = (0..MAX_ON_TILES + 20)
            .filter(|id| images.load_for_tile(&ctx, *id, &path).is_some())
            .count();
        assert_eq!(shown, MAX_ON_TILES);
        assert!(images.load_for_tile(&ctx, 3, &path).is_some(), "kept");
        // A card laid out in full still gets its own.
        assert!(matches!(
            images.load(&ctx, 9999, &path),
            NodeImage::Ready(_)
        ));
        let _ = std::fs::remove_file(&path);
    }

    /// Ends one egui pass, as a frame of the app does.
    fn pass(ctx: &egui::Context) {
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
    }

    /// C3: tiles that left the view give their pictures' places to the ones that came in;
    /// the ones drawn in this pass keep theirs.
    #[test]
    fn tiles_in_view_take_the_places_of_tiles_that_left_it() {
        let ctx = egui::Context::default();
        let path = png("tiles_move", 2);
        let mut images = NodeImages::default();
        pass(&ctx);
        for id in 0..MAX_ON_TILES {
            assert!(images.load_for_tile(&ctx, id, &path).is_some());
        }
        // The same pass: every picture is in view, none is dropped for a new one.
        assert!(images.load_for_tile(&ctx, 5000, &path).is_none());
        assert_eq!(images.ready.len(), MAX_ON_TILES);
        // The view moves on: the first 200 tiles are out of it for a couple of frames.
        pass(&ctx);
        pass(&ctx);
        let shown = (1000..1000 + MAX_ON_TILES)
            .filter(|id| images.load_for_tile(&ctx, *id, &path).is_some())
            .count();
        assert_eq!(shown, MAX_ON_TILES, "the new tiles got no pictures");
        assert!(images.ready.len() <= MAX_ON_TILES);
        assert!(!images.contains_key(&0), "the oldest went first");
        let _ = std::fs::remove_file(&path);
    }

    /// C10: past 256 missing pictures, the ones still waiting keep waiting. Clearing the
    /// whole list made every one of them try again each frame.
    #[test]
    fn many_missing_pictures_all_keep_their_wait() {
        let ctx = egui::Context::default();
        let mut images = NodeImages::default();
        let gone = "C:/definitely/not/here.png";
        for id in 0..300 {
            assert!(matches!(images.load(&ctx, id, gone), NodeImage::Missing));
        }
        let waiting = (0..300)
            .filter(|id| images.failed.contains_key(&(*id, gone.to_string())))
            .count();
        assert_eq!(waiting, 300);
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
    fn a_canvas_picture_is_decoded_sharper_and_never_enlarged() {
        let small = png_sized("canvas_small", 16, 8);
        let big = png_sized("canvas_big", 3000, 1500);
        let size = |path: &str, side: u32| decode(path, side).unwrap().size;
        assert_eq!(size(&small, CANVAS_SIDE), [16, 8]);
        assert_eq!(size(&big, CANVAS_SIDE), [2048, 1024]);
        // A card's as before: fit to 640 px, a small one too.
        assert_eq!(size(&big, CARD_SIDE), [640, 320]);
        assert_eq!(size(&small, CARD_SIDE), [640, 320]);
        let _ = std::fs::remove_file(&small);
        let _ = std::fs::remove_file(&big);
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
    fn cards_that_stopped_asking_do_not_hold_the_decode_slots() {
        let ctx = egui::Context::default();
        let path = png("scrolled_away", 8);
        let mut images = on_a_thread();
        for id in 0..MAX_DECODING {
            assert!(matches!(images.load(&ctx, id, &path), NodeImage::Loading));
        }
        // Their decodes end (an 8 px picture takes far less than this); the cards scrolled
        // out of view and never ask again.
        std::thread::sleep(Duration::from_millis(1500));
        assert!(matches!(
            settled(&mut images, &ctx, 99, &path),
            NodeImage::Ready(_)
        ));
        // The finished pictures were kept, not thrown away.
        assert!((0..MAX_DECODING).all(|id| images.contains_key(&id)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_picture_past_the_size_limit_is_refused_not_decoded() {
        // Small on disk, but wider than any card picture needs: the decoder must say no
        // before it allocates, since the release build cannot recover from running out.
        let wide = png_sized("too_wide", MAX_SIDE + 1, 1);
        let fits = png_sized("fits", 64, 1);
        let (refused, decoded) = (decode(&wide, CARD_SIDE), decode(&fits, CARD_SIDE));
        let _ = std::fs::remove_file(&wide);
        let _ = std::fs::remove_file(&fits);
        assert!(refused.is_none(), "a side past MAX_SIDE is refused");
        assert!(decoded.is_some(), "a normal picture still decodes");
        assert_eq!(limits().max_alloc, Some(MAX_ALLOC));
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
