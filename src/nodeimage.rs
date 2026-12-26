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
/// The most graphics memory the pictures of one cache hold together. A picture on the canvas
/// takes up to 16 MB, and every one ever looked at stayed until the document changed: a
/// hundred photos were over a gigabyte (12-24, E4).
const MAX_HELD: usize = 400 * 1024 * 1024;

pub(crate) enum NodeImage {
    Ready(egui::TextureHandle),
    Loading,
    Missing,
}

/// A decoded picture.
struct Held {
    path: String,
    tex: egui::TextureHandle,
    /// The side it was decoded up to; `u32::MAX` when there is no more in the file.
    side: u32,
    /// The side it was last drawn at, in pixels.
    drawn: u32,
    /// The egui pass that last drew it: the ones drawn longest ago make room.
    used: u64,
    /// Too large for how it is drawn, while memory is short: decoded again at its size.
    shrink: bool,
}

/// A picture on its way: its file, the side it is decoded up to, and where it arrives.
struct Decoding {
    path: String,
    side: u32,
    rx: Receiver<Option<Decoded>>,
}

/// The pixels, and whether they are all the file has.
type Decoded = (egui::ColorImage, bool);

#[derive(Default)]
pub(crate) struct NodeImages {
    ready: HashMap<usize, Held>,
    decoding: HashMap<usize, Decoding>,
    failed: HashMap<(usize, String), Instant>,
    /// A pass in which no picture could be freed: the rest of its tiles need not look again.
    full_in: Option<u64>,
    /// The last pass that drew a picture still on its way.
    waited_in: Option<u64>,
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
/// The sides a canvas picture is decoded up to, by how large it is drawn: a board of photos
/// zoomed out to be seen whole held each of them at `CANVAS_SIDE`.
const CANVAS_STEPS: [u32; 3] = [512, 1024, CANVAS_SIDE];

/// The largest picture side a card decodes. A crafted header can claim a huge size; the
/// release build aborts on a panic or an out-of-memory, so the decoder must refuse it first.
pub(crate) const MAX_SIDE: u32 = 16_384;
/// The most one decode may allocate: up to MAX_DECODING run at once, so this keeps them under
/// 1 GiB together (still room for a 64 MP photo).
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

/// The main window's pass, in a window of its own too: each window counts its own, and a
/// picture shown in a young one looked like the one drawn longest ago.
fn pass_nr(ctx: &egui::Context) -> u64 {
    ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT)
}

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

fn decode(path: &str, side: u32) -> Option<Decoded> {
    let img = read(path)?;
    // `thumbnail` also enlarges. A card's picture always was (to 640 px); a canvas picture
    // stays its own size when smaller: enlarged to 2048 px, a small one took 16 MB.
    let whole = img.width() <= side && img.height() <= side;
    let img = if side == CARD_SIDE || !whole {
        img.thumbnail(side, side)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return None;
    }
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some((pixels, whole))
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

    /// The side a picture drawn `drawn` pixels large is decoded up to.
    fn step(&self, drawn: u32) -> u32 {
        if self.side() == CARD_SIDE {
            return CARD_SIDE;
        }
        CANVAS_STEPS
            .into_iter()
            .find(|s| *s >= drawn)
            .unwrap_or(CANVAS_SIDE)
    }

    /// The node's image for this frame, starting its decode when needed.
    pub(crate) fn load(&mut self, ctx: &egui::Context, node_id: usize, path: &str) -> NodeImage {
        self.load_drawn(ctx, node_id, path, f32::MAX)
    }

    /// The same for a picture drawn `points` large: no sharper than that needs. One drawn
    /// larger later is decoded again, the one there is showing until then.
    pub(crate) fn load_drawn(
        &mut self,
        ctx: &egui::Context,
        node_id: usize,
        path: &str,
        points: f32,
    ) -> NodeImage {
        let drawn = (points * ctx.pixels_per_point()).ceil() as u32;
        let step = self.step(drawn);
        let now = pass_nr(ctx);
        let mut shown = None;
        if let Some(held) = self.ready.get_mut(&node_id)
            && held.path == path
        {
            held.used = now;
            held.drawn = drawn;
            if held.side >= step && !held.shrink {
                return NodeImage::Ready(held.tex.clone());
            }
            shown = Some(held.tex.clone());
        }
        let got = self.ask(ctx, node_id, path, step);
        if matches!(got, NodeImage::Loading) {
            self.waited_in = Some(now);
        }
        match (got, shown) {
            (NodeImage::Ready(tex), _) => NodeImage::Ready(tex),
            (NodeImage::Missing, Some(tex)) => {
                // The file is gone since: what there is stays, and is not asked for again.
                if let Some(held) = self.ready.get_mut(&node_id) {
                    (held.side, held.shrink) = (u32::MAX, false);
                }
                NodeImage::Ready(tex)
            }
            (_, Some(tex)) => NodeImage::Ready(tex),
            (got, None) => got,
        }
    }

    /// Whether a picture drawn in the last pass or this one is still on its way.
    pub(crate) fn waiting(&self, ctx: &egui::Context) -> bool {
        self.waited_in.is_some_and(|at| at + 1 >= pass_nr(ctx))
    }

    /// The picture decoded up to `side`, or what its decode has come to.
    fn ask(&mut self, ctx: &egui::Context, node_id: usize, path: &str, side: u32) -> NodeImage {
        let key = (node_id, path.to_string());
        if self
            .failed
            .get(&key)
            .is_some_and(|at| at.elapsed() < RETRY_AFTER)
        {
            return NodeImage::Missing;
        }
        if let Some(on_its_way) = self.decoding.get(&node_id) {
            if on_its_way.path == path {
                let decoded = match on_its_way.rx.try_recv() {
                    Ok(decoded) => decoded,
                    Err(TryRecvError::Empty) => return NodeImage::Loading,
                    // The thread ended without an answer (a debug-build panic; the release
                    // build aborts instead, which is why `limits` refuses huge files first).
                    Err(TryRecvError::Disconnected) => None,
                };
                // At the side it was asked for: one drawn larger since is asked for again.
                let side = on_its_way.side;
                self.decoding.remove(&node_id);
                return self.finish(ctx, key, side, decoded);
            }
            // The card moved on to another picture.
            self.decoding.remove(&node_id);
        }
        #[cfg(test)]
        if !self.threaded {
            let decoded = decode(path, side);
            return self.finish(ctx, key, side, decoded);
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
        let (file, repaint) = (path.to_string(), ctx.clone());
        crate::aside::spawn("card-picture", move || {
            let _ = tx.send(decode(&file, side));
            repaint.request_repaint();
        });
        let path = path.to_string();
        self.decoding.insert(node_id, Decoding { path, side, rx });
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
        let now = pass_nr(ctx);
        if self.full_in == Some(now) {
            return false;
        }
        let recent = now.saturating_sub(1);
        let oldest = self
            .ready
            .iter()
            .map(|(id, held)| (held.used, *id))
            .filter(|(at, _)| *at < recent)
            .min();
        let Some((_, id)) = oldest else {
            // Every picture held was drawn just now: later tiles of this pass find the same.
            self.full_in = Some(now);
            return false;
        };
        self.ready.remove(&id);
        true
    }

    fn held(&self) -> usize {
        self.ready.values().map(|h| h.tex.byte_size()).sum()
    }

    /// Past the limit, the pictures drawn longest ago go. When all of them are in view, the
    /// ones decoded larger than they are drawn are decoded again at their size.
    fn make_room(&mut self, ctx: &egui::Context) {
        while self.held() > MAX_HELD {
            if !self.free_oldest(ctx) {
                break;
            }
        }
        if self.held() <= MAX_HELD {
            return;
        }
        for id in self.ready.keys().copied().collect::<Vec<_>>() {
            let Some(held) = self.ready.get(&id) else {
                continue;
            };
            let [w, h] = held.tex.size();
            let large = w.max(h) as u32 > self.step(held.drawn);
            if let Some(held) = self.ready.get_mut(&id) {
                held.shrink |= large;
            }
        }
    }

    /// Frees the slots of decodes that ended, keeping their pictures for when the card
    /// comes back into view.
    fn collect_finished(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        for (node_id, on_its_way) in &self.decoding {
            let decoded = match on_its_way.rx.try_recv() {
                Ok(decoded) => decoded,
                Err(TryRecvError::Disconnected) => None,
                Err(TryRecvError::Empty) => continue,
            };
            done.push((*node_id, on_its_way.path.clone(), on_its_way.side, decoded));
        }
        for (node_id, path, side, decoded) in done {
            self.decoding.remove(&node_id);
            self.finish(ctx, (node_id, path), side, decoded);
        }
    }

    fn finish(
        &mut self,
        ctx: &egui::Context,
        key: (usize, String),
        side: u32,
        decoded: Option<Decoded>,
    ) -> NodeImage {
        let Some((color, whole)) = decoded else {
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
        let drawn = self.ready.get(&node_id).map_or(side, |h| h.drawn);
        let held = Held {
            path,
            tex: handle.clone(),
            side: if whole { u32::MAX } else { side },
            drawn,
            used: pass_nr(ctx),
            shrink: false,
        };
        self.ready.insert(node_id, held);
        self.make_room(ctx);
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
    pub(crate) fn get(&self, node_id: &usize) -> Option<(&String, &egui::TextureHandle)> {
        self.ready.get(node_id).map(|h| (&h.path, &h.tex))
    }

    /// Decodes on a thread, as outside tests.
    #[cfg(test)]
    pub(crate) fn on_threads(&mut self) {
        self.threaded = true;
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
        let size = |path: &str, side: u32| decode(path, side).unwrap().0.size;
        assert_eq!(size(&small, CANVAS_SIDE), [16, 8]);
        assert_eq!(size(&big, CANVAS_SIDE), [2048, 1024]);
        // A card's as before: fit to 640 px, a small one too.
        assert_eq!(size(&big, CARD_SIDE), [640, 320]);
        assert_eq!(size(&small, CARD_SIDE), [640, 320]);
        let _ = std::fs::remove_file(&small);
        let _ = std::fs::remove_file(&big);
    }

    /// Asks for `ids` in one pass at `points` large each, until none is on its way.
    fn drawn(images: &mut NodeImages, ctx: &egui::Context, ids: &[usize], path: &str, points: f32) {
        for _ in 0..3 {
            pass(ctx);
            for id in ids {
                images.load_drawn(ctx, *id, path, points);
            }
        }
    }

    /// 12-24, E4: a canvas picture is decoded for the size it is drawn at, and again when it
    /// is drawn larger; until that comes, the one there is shows.
    #[test]
    fn a_canvas_picture_is_as_sharp_as_it_is_drawn() {
        let ctx = egui::Context::default();
        let path = png_sized("steps", 3000, 1500);
        let mut images = NodeImages::with_side(CANVAS_SIDE);
        let size = |images: &NodeImages| images.get(&1).unwrap().1.size();
        drawn(&mut images, &ctx, &[1], &path, 200.0);
        assert_eq!(size(&images), [512, 256]);
        drawn(&mut images, &ctx, &[1], &path, 900.0);
        assert_eq!(size(&images), [1024, 512]);
        // Drawn small again, it stays: only short memory takes it down.
        drawn(&mut images, &ctx, &[1], &path, 100.0);
        assert_eq!(size(&images), [1024, 512]);
        // On a thread, the old one shows while the sharper is on its way.
        images.on_threads();
        let NodeImage::Ready(tex) = images.load_drawn(&ctx, 1, &path, 4000.0) else {
            panic!("nothing shown while the sharper one is decoded");
        };
        assert_eq!(tex.size(), [1024, 512]);
        assert!(images.waiting(&ctx));
        let started = Instant::now();
        while size(&images) != [2048, 1024] {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no sharper one"
            );
            pass(&ctx);
            images.load_drawn(&ctx, 1, &path, 4000.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        pass(&ctx);
        images.load_drawn(&ctx, 1, &path, 4000.0);
        pass(&ctx);
        pass(&ctx);
        assert!(!images.waiting(&ctx));
        // The file gone, what there is stays.
        std::fs::remove_file(&path).unwrap();
        images.ready.get_mut(&1).unwrap().side = 512;
        images.threaded = false;
        assert!(matches!(
            images.load_drawn(&ctx, 1, &path, 4000.0),
            NodeImage::Ready(_)
        ));
        assert_eq!(images.ready[&1].side, u32::MAX, "asked for again and again");
    }

    /// 12-24, E4: a small picture is whole at the first step, and is never asked for again.
    #[test]
    fn a_small_canvas_picture_is_decoded_once() {
        let ctx = egui::Context::default();
        let path = png_sized("whole", 40, 20);
        let mut images = NodeImages::with_side(CANVAS_SIDE);
        drawn(&mut images, &ctx, &[1], &path, 30.0);
        let first = images.get(&1).unwrap().1.id();
        drawn(&mut images, &ctx, &[1], &path, 4000.0);
        let (_, tex) = images.get(&1).unwrap();
        assert_eq!((tex.id(), tex.size()), (first, [40, 20]));
        let _ = std::fs::remove_file(&path);
    }

    /// 12-24, E4: pictures looked at one after another do not pile up, and with more in view
    /// than there is room for, each comes down to the size it is drawn at.
    #[test]
    fn canvas_pictures_stay_within_their_memory() {
        let ctx = egui::Context::default();
        // 2048 x 2048 decoded: 16 MB each, 25 of them the limit.
        let path = png_sized("held", 2100, 2100);
        let mut images = NodeImages::with_side(CANVAS_SIDE);
        for id in 0..32 {
            drawn(&mut images, &ctx, &[id], &path, 2000.0);
            assert!(images.held() <= MAX_HELD, "{} held at {id}", images.held());
        }
        assert!(images.contains_key(&31) && !images.contains_key(&0));
        // All 32 in view at once, large: none is dropped from under the person.
        images.clear();
        let all: Vec<usize> = (0..32).collect();
        drawn(&mut images, &ctx, &all, &path, 2000.0);
        assert_eq!(images.ready.len(), 32);
        assert!(images.held() > MAX_HELD);
        // Zoomed out to see them all: the next one that comes brings the rest down.
        drawn(&mut images, &ctx, &all, &path, 300.0);
        images.load_drawn(&ctx, 99, &path, 300.0);
        drawn(&mut images, &ctx, &all, &path, 300.0);
        assert!(images.held() <= MAX_HELD, "{} held", images.held());
        assert_eq!(images.ready.len(), 33);
        let _ = std::fs::remove_file(&path);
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
