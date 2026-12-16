//! The arithmetic of the Windows video backend ([video_windows.rs](video_windows.rs)), kept apart and
//! free of OS calls so its tests run on every system: what size to copy a frame at, how often a small
//! copy refreshes, which views to redraw for a new frame, packing a texture's rows; and when a background
//! nobody draws pauses (`Hold`) and how a media-bin file plays (`Clip`), which every backend uses. No `crate::` paths: the backends include it
//! with `#[path]`, and so do the tests that include them.
use std::time::{Duration, Instant};

/// Copies smaller than this many pixels (thumbnails, NEXT, small previews) refresh at most every
/// `SMALL_EVERY`, about 15 frames a second.
const SMALL: u32 = 640 * 360;
const SMALL_EVERY: Duration = Duration::from_millis(66);

/// The size to copy a `video`-sized frame at to draw it `drawn` device pixels big: the drawn size,
/// never larger than the video, its shape kept, at least 1×1.
pub fn copy_size(video: (u32, u32), drawn: (f32, f32)) -> (u32, u32) {
    let scale = (drawn.0 / video.0 as f32).max(drawn.1 / video.1 as f32);
    // Not positive (or NaN, from an empty box): the smallest copy.
    let scale = if scale > 0.0 { scale.min(1.0) } else { 0.0 };
    let side = |n: u32| (n as f32 * scale).round().max(1.0) as u32;
    (side(video.0), side(video.1))
}

/// How long a copy of `size` stays before a newer frame replaces it: none for big ones.
pub fn refresh_every(size: (u32, u32)) -> Duration {
    if size.0 * size.1 < SMALL { SMALL_EVERY } else { Duration::ZERO }
}

/// `height` rows of `row` bytes from a mapped texture whose rows start `pitch` bytes apart, packed.
/// Made opaque if the GPU left alpha at 0, which would draw the frame invisible.
pub fn pack_rows(mapped: &[u8], pitch: usize, row: usize, height: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(row * height);
    for y in 0..height {
        pixels.extend_from_slice(&mapped[y * pitch..y * pitch + row]);
    }
    // The video processor's documented default is opaque; one pixel in the middle checks it.
    let middle = (height / 2 * row + row / 2) & !3;
    if pixels.get(middle + 3) == Some(&0) {
        pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|px| px[3] = 255);
    }
    pixels
}

/// The views that drew a video: each with the frame it drew and when it may draw the next.
pub struct Viewers<V>(Vec<(V, u64, Instant)>);

impl<V> Default for Viewers<V> {
    fn default() -> Self {
        Viewers(Vec::new())
    }
}

impl<V: Copy + PartialEq> Viewers<V> {
    /// `view` drew `frame` from a copy that refreshes `every` so often. A view drawing the video at
    /// two sizes in one go (thumbnail and preview) is redrawn as often as the bigger one needs.
    pub fn drew(&mut self, view: V, frame: u64, now: Instant, every: Duration) {
        let next = now + every;
        match self.0.iter_mut().find(|(v, ..)| *v == view) {
            Some((_, drawn, due)) if *drawn == frame => *due = (*due).min(next),
            Some(entry) => *entry = (view, frame, next),
            None => self.0.push((view, frame, next)),
        }
    }

    /// `view` shows the video without drawing it (Black covers it): `take` redraws it, for the keep-alive,
    /// but no new frame does. A view that draws it too keeps its place.
    pub fn keep(&mut self, view: V, now: Instant) {
        if !self.0.iter().any(|(v, ..)| *v == view) {
            self.0.push((view, u64::MAX, now));
        }
    }

    /// The views to redraw now that the video is at `frames` frames: those that drew an older frame
    /// and whose copy may refresh. They leave the list until they draw again.
    pub fn due(&mut self, frames: u64, now: Instant) -> Vec<V> {
        let mut due = vec![];
        self.0.retain(|&(view, drawn, next)| {
            let redraw = drawn < frames && next <= now;
            if redraw {
                due.push(view);
            }
            !redraw
        });
        due
    }

    /// Every view, to redraw once more when the video fails.
    pub fn take(&mut self) -> Vec<V> {
        self.0.drain(..).map(|(view, ..)| view).collect()
    }
}

/// How a media-bin file plays, wherever it is used: set once, kept with the file.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Clip {
    /// 0 (silent) to 1 (the file's own level).
    pub volume: f32,
    /// Where a video starts, in ms from the start of its file.
    pub start_ms: u64,
    /// Where it ends, or loops, in ms from the start of its file; 0 = at the file's end.
    pub end_ms: u64,
}

impl Default for Clip {
    fn default() -> Self {
        Clip { volume: 1., start_ms: 0, end_ms: 0 }
    }
}

/// The least of a file worth playing, in seconds: times closer together than this are damaged.
const SHORTEST: f64 = 0.1;

impl Clip {
    /// The part it plays of a file `length` seconds long: from and to, in seconds. An end past the file's is the
    /// file's, and times that leave nothing to play (damaged, or the file was replaced) play all of it.
    pub fn span(&self, length: f64) -> (f64, f64) {
        let from = self.start_ms as f64 / 1000.;
        let to = if self.end_ms == 0 { length } else { length.min(self.end_ms as f64 / 1000.) };
        if to - from >= SHORTEST { (from, to) } else { (0., length) }
    }
}

/// A looping background no view has drawn for this long, only kept (Black or media covers it), is paused. Longer
/// than the once-a-second redraw of a macOS output's video layer (`KEEP_ALIVE`), which still draws it.
pub const HOLD: Duration = Duration::from_millis(1500);

/// Pausing a looping background (take 0, silent) that views only keep, and playing it on from there
/// when one draws it again: under Black or a picture nothing decodes it.
pub struct Hold {
    /// When a view last drew it.
    seen: Instant,
    /// Paused by this, not by anyone else.
    held: bool,
}

impl Default for Hold {
    fn default() -> Self {
        Hold { seen: Instant::now(), held: false }
    }
}

impl Hold {
    /// A view drew it: true when it was held, so it plays on.
    pub fn drawn(&mut self, now: Instant) -> bool {
        self.seen = now;
        std::mem::take(&mut self.held)
    }

    /// A view kept it: true when it should be paused now, being a `background` nobody drew for `HOLD`.
    pub fn kept(&mut self, now: Instant, background: bool) -> bool {
        let pause = background && !self.held && now.saturating_duration_since(self.seen) >= HOLD;
        self.held |= pause;
        pause
    }
}

#[cfg(test)]
mod tests {
    // tests/video.rs (harness = false) builds this with cfg(test) but drops the #[test]s.
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn copies_are_the_drawn_size_but_never_bigger_than_the_video() {
        // The output at the video's size, a 4K output, a preview, a thumbnail.
        assert_eq!(copy_size((1920, 1080), (1920., 1080.)), (1920, 1080));
        assert_eq!(copy_size((1920, 1080), (3840., 2160.)), (1920, 1080));
        assert_eq!(copy_size((1920, 1080), (480., 270.)), (480, 270));
        assert_eq!(copy_size((1920, 1080), (64., 36.)), (64, 36));
        // A 4:3 video covering a 16:9 box is drawn wider than the box; the shape is the video's.
        assert_eq!(copy_size((1440, 1080), (960., 720.)), (960, 720));
        // Rounding keeps at least one pixel; an empty or collapsed box gets the smallest copy.
        assert_eq!(copy_size((1920, 1080), (0.4, 0.2)), (1, 1));
        assert_eq!(copy_size((1920, 1080), (0., 0.)), (1, 1));
        assert_eq!(copy_size((1920, 1080), (f32::NAN, f32::NAN)), (1, 1));
    }

    #[test]
    fn small_copies_refresh_at_a_lower_rate() {
        assert_eq!(refresh_every((1920, 1080)), Duration::ZERO);
        assert_eq!(refresh_every((640, 360)), Duration::ZERO);
        assert_eq!(refresh_every((480, 270)), SMALL_EVERY);
        assert_eq!(refresh_every((64, 36)), SMALL_EVERY);
    }

    #[test]
    fn rows_are_packed_without_the_padding() {
        // Two rows of two BGRA pixels, each row padded to 12 bytes.
        let mapped = [1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 0, 7, 8, 9, 255, 10, 11, 12, 255, 0, 0, 0, 0];
        assert_eq!(pack_rows(&mapped, 12, 8, 2), [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]);
        // Unpadded rows come out as they were.
        assert_eq!(pack_rows(&mapped[..8], 8, 8, 1), mapped[..8]);
    }

    #[test]
    fn a_frame_without_alpha_is_made_opaque() {
        let clear = [10u8, 20, 30, 0].repeat(4);
        assert_eq!(pack_rows(&clear, 8, 8, 2), [10, 20, 30, 255].repeat(4));
        // Opaque frames keep every byte.
        let opaque = [10u8, 20, 30, 255].repeat(4);
        assert_eq!(pack_rows(&opaque, 8, 8, 2), opaque);
    }

    #[test]
    fn views_redraw_for_a_newer_frame_when_their_copy_may_refresh() {
        let now = Instant::now();
        let mut viewers = Viewers::default();
        viewers.drew('o', 1, now, Duration::ZERO);
        viewers.drew('t', 1, now, SMALL_EVERY);
        // No newer frame: nobody.
        assert!(viewers.due(1, now).is_empty());
        // A newer frame: the output at once; the thumbnail once its copy may refresh, and only once.
        assert_eq!(viewers.due(2, now), ['o']);
        assert!(viewers.due(2, now).is_empty() && viewers.due(3, now + SMALL_EVERY / 2).is_empty());
        assert_eq!(viewers.due(3, now + SMALL_EVERY), ['t']);
        assert!(viewers.due(4, now + SMALL_EVERY).is_empty());
    }

    #[test]
    fn a_view_drawing_two_sizes_redraws_as_often_as_the_bigger_needs() {
        let now = Instant::now();
        let mut viewers = Viewers::default();
        viewers.drew('w', 5, now, SMALL_EVERY);
        viewers.drew('w', 5, now, Duration::ZERO);
        viewers.drew('w', 5, now, SMALL_EVERY);
        assert_eq!(viewers.due(6, now), ['w']);
        // Drawing a newer frame replaces what it drew before.
        viewers.drew('w', 6, now, Duration::ZERO);
        viewers.drew('w', 7, now, SMALL_EVERY);
        assert!(viewers.due(8, now).is_empty());
        assert_eq!(viewers.take(), ['w']);
        assert!(viewers.due(9, now + SMALL_EVERY).is_empty());
    }

    #[test]
    fn a_view_keeping_a_video_under_black_is_redrawn_only_for_the_keep_alive() {
        let now = Instant::now();
        let mut viewers = Viewers::default();
        viewers.keep('o', now);
        assert!(viewers.due(1, now).is_empty() && viewers.due(u64::MAX - 1, now).is_empty());
        // A view drawing it as well (a preview beside the black one) is still redrawn for new frames.
        viewers.drew('p', 1, now, Duration::ZERO);
        viewers.keep('p', now);
        assert_eq!(viewers.due(2, now), ['p']);
        assert_eq!(viewers.take(), ['o']);
        // Black lifted: drawing it again, it is redrawn for new frames.
        viewers.keep('o', now);
        viewers.drew('o', 3, now, Duration::ZERO);
        assert_eq!(viewers.due(4, now), ['o']);
    }

    #[test]
    fn a_clip_plays_its_part_of_the_file_or_all_of_it() {
        let span = |start_ms, end_ms, length| Clip { start_ms, end_ms, ..Clip::default() }.span(length);
        assert_eq!(span(0, 0, 90.), (0., 90.));
        assert_eq!(span(12_000, 0, 90.), (12., 90.));
        assert_eq!(span(0, 65_000, 90.), (0., 65.));
        assert_eq!(span(12_000, 65_000, 90.), (12., 65.));
        // The file was replaced by a shorter one: to its end, or whole when it ends before the start.
        assert_eq!(span(12_000, 65_000, 30.), (12., 30.));
        assert_eq!(span(12_000, 65_000, 10.), (0., 10.));
        // Damaged: never nothing, nor a loop of a few milliseconds.
        assert_eq!(span(65_000, 12_000, 90.), (0., 90.));
        assert_eq!(span(12_000, 12_000, 90.), (0., 90.));
        assert_eq!(span(12_000, 12_001, 90.), (0., 90.));
        assert_eq!(span(u64::MAX, u64::MAX, 90.), (0., 90.));
        // A file shorter than that still plays.
        assert_eq!(span(0, 0, 0.04), (0., 0.04));
    }

    #[test]
    fn a_kept_background_pauses_until_drawn_again() {
        let now = Instant::now();
        let mut hold = Hold { seen: now, held: false };
        // Drawn a moment ago (a preview beside the black output): it plays on.
        assert!(!hold.kept(now + HOLD / 2, true));
        // Nobody drew it for HOLD: paused once, not again.
        assert!(hold.kept(now + HOLD, true));
        assert!(!hold.kept(now + HOLD * 3, true));
        // Drawn again: it plays on, once.
        assert!(hold.drawn(now + HOLD * 4));
        assert!(!hold.drawn(now + HOLD * 4));
        // A media video, or one with sound, is never paused by this.
        assert!(!hold.kept(now + HOLD * 10, false));
    }
}
