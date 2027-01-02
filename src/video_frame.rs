//! Free of OS calls, so its tests run on every system. No `crate::` paths: the backends include it with `#[path]`, and
//! so do the tests that include them.
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Pixels. Smaller copies (thumbnails, NEXT, small previews) refresh at most every `SMALL_EVERY`.
const SMALL: u32 = 640 * 360;
const SMALL_EVERY: Duration = Duration::from_millis(66);

/// `drawn`: device pixels.
pub fn copy_size(video: (u32, u32), drawn: (f32, f32)) -> (u32, u32) {
    let scale = (drawn.0 / video.0 as f32).max(drawn.1 / video.1 as f32);
    // Not positive (or NaN, from an empty box): the smallest copy.
    let scale = if scale > 0.0 { scale.min(1.0) } else { 0.0 };
    let side = |n: u32| (n as f32 * scale).round().max(1.0) as u32;
    (side(video.0), side(video.1))
}

pub fn refresh_every(size: (u32, u32)) -> Duration {
    if size.0 * size.1 < SMALL { SMALL_EVERY } else { Duration::ZERO }
}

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

/// Each view with the frame it drew and when it may draw the next.
pub struct Viewers<V>(Vec<(V, u64, Instant)>);

impl<V> Default for Viewers<V> {
    fn default() -> Self {
        Viewers(Vec::new())
    }
}

impl<V: Copy + PartialEq> Viewers<V> {
    /// A view drawing the video at two sizes in one go (thumbnail and preview) is redrawn as often as the bigger one
    /// needs.
    pub fn drew(&mut self, view: V, frame: u64, now: Instant, every: Duration) {
        let next = now + every;
        match self.0.iter_mut().find(|(v, ..)| *v == view) {
            Some((_, drawn, due)) if *drawn == frame => *due = (*due).min(next),
            Some(entry) => *entry = (view, frame, next),
            None => self.0.push((view, frame, next)),
        }
    }

    /// For a view that shows the video without drawing it (Black covers it): `take` redraws it, for the keep-alive,
    /// but no new frame does. A view that draws it too keeps its place.
    pub fn keep(&mut self, view: V, now: Instant) {
        if !self.0.iter().any(|(v, ..)| *v == view) {
            self.0.push((view, u64::MAX, now));
        }
    }

    /// Those that drew an older frame and whose copy may refresh. They leave the list until they draw again.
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

    pub fn take(&mut self) -> Vec<V> {
        self.0.drain(..).map(|(view, ..)| view).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Clip {
    /// 0 (silent) to 1 (the file's own level).
    pub volume: f32,
    /// Where a video starts, in ms from the start of its file. No frame or sound from before it gets out: each backend
    /// keeps the player paused until it is there, on every pass of a loop.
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
    /// From and to, in seconds. An end past the file's is the file's, and times that leave nothing to play (damaged,
    /// or the file was replaced) play all of it.
    pub fn span(&self, length: f64) -> (f64, f64) {
        let from = self.start_ms as f64 / 1000.;
        let to = if self.end_ms == 0 { length } else { length.min(self.end_ms as f64 / 1000.) };
        if to - from >= SHORTEST { (from, to) } else { (0., length) }
    }
}

/// How far a showing is. In seconds, from the start of its `Clip`'s part.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub at: f64,
    pub length: f64,
    pub paused: bool,
    pub ended: bool,
}

impl Progress {
    pub fn plays(&self) -> bool {
        !self.paused && !self.ended
    }
}

/// Where a seek to `to` goes: there is a picture, and something left to play, a tenth of a second before the end.
pub fn short_of_end(to: f64, length: f64) -> f64 {
    to.min(length - 0.1).max(0.)
}

/// A media showing whose player was closed, as no view drew it: it takes no memory or processor, and goes on in time as if
/// it played unseen, as under Black.
#[derive(Clone, Copy, Debug)]
pub struct Closed {
    /// Of `since`.
    was: Progress,
    since: Instant,
    repeat: bool,
    /// What it plays of its file, though the media bin may say otherwise by now.
    clip: Clip,
}

impl Closed {
    pub fn new(was: Progress, repeat: bool, clip: Clip, now: Instant) -> Self {
        Closed { was, since: now, repeat, clip }
    }

    pub fn progress(&self, now: Instant) -> Progress {
        let Progress { at, length, .. } = self.was;
        if !self.was.plays() {
            return self.was;
        }
        let at = at + now.saturating_duration_since(self.since).as_secs_f64();
        if at < length {
            Progress { at, ..self.was }
        } else if self.repeat {
            Progress { at: at % length, ..self.was }
        } else {
            Progress { at: length, ended: true, ..self.was }
        }
    }

    /// As the players do: played after its end, it starts over.
    pub fn set_paused(&mut self, paused: bool, now: Instant) {
        let was = self.progress(now);
        let at = if was.ended && !paused { 0. } else { was.at };
        (self.was, self.since) = (Progress { at, paused, ended: was.ended && paused, ..was }, now);
    }

    /// One that has ended plays on from there.
    pub fn seek(&mut self, to: f64, now: Instant) {
        let was = self.progress(now);
        let at = short_of_end(to, was.length);
        (self.was, self.since) = (Progress { at, paused: was.paused && !was.ended, ended: false, ..was }, now);
    }

    /// Where its next player starts, and whether it plays. One that has ended plays its last moment, and ends again.
    pub fn opens(&self, now: Instant) -> (f64, bool) {
        let was = self.progress(now);
        (if was.ended { short_of_end(was.length, was.length) } else { was.at }, was.ended || !was.paused)
    }

    pub fn clip(&self, volume: f32) -> Clip {
        Clip { volume, ..self.clip }
    }
}

/// Those closed last, by path and take: the live one, also under the logo, and the ones cued since are among them.
#[derive(Default)]
pub struct ClosedPlayers(HashMap<(PathBuf, u64), Closed>);

const CLOSED: usize = 32;

impl ClosedPlayers {
    pub fn insert(&mut self, key: (PathBuf, u64), closed: Closed) {
        if self.0.len() >= CLOSED
            && let Some(oldest) = self.0.iter().min_by_key(|(_, closed)| closed.since).map(|(key, _)| key.clone())
        {
            self.0.remove(&oldest);
        }
        self.0.insert(key, closed);
    }

    pub fn get(&self, key: &(PathBuf, u64)) -> Option<&Closed> {
        self.0.get(key)
    }

    pub fn get_mut(&mut self, key: &(PathBuf, u64)) -> Option<&mut Closed> {
        self.0.get_mut(key)
    }

    pub fn remove(&mut self, key: &(PathBuf, u64)) -> Option<Closed> {
        self.0.remove(key)
    }
}

/// A looping background no view has drawn for this long, only kept (Black or media covers it), is paused. Longer
/// than the once-a-second redraw of a macOS output's video layer (`KEEP_ALIVE`), which still draws it.
pub const HOLD: Duration = Duration::from_millis(1500);

pub struct Hold {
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
    /// True when it was held, so it plays on.
    pub fn drawn(&mut self, now: Instant) -> bool {
        self.seen = now;
        std::mem::take(&mut self.held)
    }

    /// True when it should be paused now: a `background` nobody drew for `HOLD`.
    pub fn kept(&mut self, now: Instant, background: bool) -> bool {
        let pause = background && !self.held && now.saturating_duration_since(self.seen) >= HOLD;
        self.held |= pause;
        pause
    }
}

/// How soon a background that failed is tried again, by the next view that draws it: its file may be back by then, or the
/// graphics device.
const TRY_AGAIN: Duration = Duration::from_secs(3);

/// When a video last failed.
#[derive(Clone, Copy, Default)]
pub struct Failed(Option<Instant>);

impl Failed {
    /// Whether to log it: not each time a bad file is tried. `played`: it had shown a picture since it was opened.
    pub fn failed(&mut self, now: Instant, played: bool) -> bool {
        self.0.replace(now).is_none() || played
    }

    pub fn over(&self, now: Instant) -> bool {
        self.0.is_some_and(|at| now.saturating_duration_since(at) >= TRY_AGAIN)
    }
}

#[cfg(test)]
mod tests {
    // tests/video.rs (harness = false) builds this with cfg(test) but drops the #[test]s.
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn a_seek_to_the_end_leaves_a_picture_and_something_to_play() {
        assert_eq!(short_of_end(3., 10.), 3.);
        assert_eq!(short_of_end(10., 10.), 9.9);
        assert_eq!(short_of_end(-1., 10.), 0.);
        assert_eq!(short_of_end(0.05, 0.05), 0.);
    }

    #[test]
    fn copies_are_the_drawn_size_but_never_bigger_than_the_video() {
        assert_eq!(copy_size((1920, 1080), (1920., 1080.)), (1920, 1080));
        assert_eq!(copy_size((1920, 1080), (3840., 2160.)), (1920, 1080));
        assert_eq!(copy_size((1920, 1080), (480., 270.)), (480, 270));
        assert_eq!(copy_size((1920, 1080), (64., 36.)), (64, 36));
        // A 4:3 video covering a 16:9 box is drawn wider than the box; the shape is the video's.
        assert_eq!(copy_size((1440, 1080), (960., 720.)), (960, 720));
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
        assert_eq!(pack_rows(&mapped[..8], 8, 8, 1), mapped[..8]);
    }

    #[test]
    fn a_frame_without_alpha_is_made_opaque() {
        let clear = [10u8, 20, 30, 0].repeat(4);
        assert_eq!(pack_rows(&clear, 8, 8, 2), [10, 20, 30, 255].repeat(4));
        let opaque = [10u8, 20, 30, 255].repeat(4);
        assert_eq!(pack_rows(&opaque, 8, 8, 2), opaque);
    }

    #[test]
    fn views_redraw_for_a_newer_frame_when_their_copy_may_refresh() {
        let now = Instant::now();
        let mut viewers = Viewers::default();
        viewers.drew('o', 1, now, Duration::ZERO);
        viewers.drew('t', 1, now, SMALL_EVERY);
        assert!(viewers.due(1, now).is_empty());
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
        viewers.drew('p', 1, now, Duration::ZERO);
        viewers.keep('p', now);
        assert_eq!(viewers.due(2, now), ['p']);
        assert_eq!(viewers.take(), ['o']);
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
        assert_eq!(span(12_000, 65_000, 30.), (12., 30.));
        assert_eq!(span(12_000, 65_000, 10.), (0., 10.));
        assert_eq!(span(65_000, 12_000, 90.), (0., 90.));
        assert_eq!(span(12_000, 12_000, 90.), (0., 90.));
        assert_eq!(span(12_000, 12_001, 90.), (0., 90.));
        assert_eq!(span(u64::MAX, u64::MAX, 90.), (0., 90.));
        assert_eq!(span(0, 0, 0.04), (0., 0.04));
    }

    #[test]
    fn a_closed_showing_goes_on_in_time_unless_paused() {
        let (now, secs) = (Instant::now(), Duration::from_secs);
        let clip = Clip { volume: 0.5, start_ms: 2000, end_ms: 12_000 };
        let closed = |paused, repeat| Closed::new(Progress { at: 4., length: 10., paused, ended: false }, repeat, clip, now);
        let is = |closed: &Closed, after| {
            let Progress { at, paused, ended, .. } = closed.progress(now + secs(after));
            (at, paused, ended)
        };
        assert_eq!(is(&closed(true, false), 60), (4., true, false));
        assert_eq!(closed(true, false).opens(now + secs(60)), (4., false));
        assert_eq!(is(&closed(false, false), 3), (7., false, false));
        assert_eq!(closed(false, false).opens(now + secs(3)), (7., true));
        assert_eq!(is(&closed(false, true), 28), (2., false, false));
        assert_eq!(is(&closed(false, false), 6), (10., false, true));
        assert_eq!(closed(false, false).opens(now + secs(60)), (9.9, true));
        assert_eq!(closed(false, false).clip(1.), Clip { volume: 1., ..clip });
    }

    #[test]
    fn a_closed_showing_is_paused_and_moved_as_an_open_one() {
        let (now, secs) = (Instant::now(), Duration::from_secs);
        let mut closed = Closed::new(Progress { at: 4., length: 10., paused: false, ended: false }, false, Clip::default(), now);
        let mut then = |change: &dyn Fn(&mut Closed, Instant), at: u64| {
            change(&mut closed, now + secs(at));
            let Progress { at, paused, ended, .. } = closed.progress(now + secs(at + 1));
            (at, paused, ended)
        };
        assert_eq!(then(&|c, now| c.set_paused(true, now), 2), (6., true, false));
        assert_eq!(then(&|c, now| c.seek(3., now), 20), (3., true, false));
        assert_eq!(then(&|c, now| c.set_paused(false, now), 30), (4., false, false));
        assert_eq!(then(&|c, now| c.seek(5., now), 90), (6., false, false), "sent back after its end, it plays on from there");
        assert_eq!(then(&|c, now| c.set_paused(false, now), 190), (1., false, false), "played after its end, it starts over");
    }

    #[test]
    fn few_closed_showings_are_kept() {
        let (now, mut closed) = (Instant::now(), ClosedPlayers::default());
        let was = Progress { at: 1., length: 10., paused: true, ended: false };
        for n in 0..CLOSED as u64 + 5 {
            closed.insert((PathBuf::new(), n), Closed::new(was, false, Clip::default(), now + Duration::from_secs(n)));
        }
        assert!(closed.0.len() == CLOSED && closed.get(&(PathBuf::new(), 4)).is_none());
        assert!(closed.remove(&(PathBuf::new(), 5)).is_some());
    }

    #[test]
    fn a_bad_file_is_tried_now_and_then_and_logged_once() {
        let now = Instant::now();
        let mut failure = Failed::default();
        assert!(!failure.over(now + TRY_AGAIN));
        assert!(failure.failed(now, false));
        assert!(!failure.over(now + TRY_AGAIN / 2) && failure.over(now + TRY_AGAIN));
        assert!(!failure.failed(now + TRY_AGAIN, false));
        assert!(!failure.over(now + TRY_AGAIN * 3 / 2) && failure.over(now + TRY_AGAIN * 2));
        assert!(failure.failed(now + TRY_AGAIN * 9, true), "it played in between, so this is news");
    }

    #[test]
    fn a_kept_background_pauses_until_drawn_again() {
        let now = Instant::now();
        let mut hold = Hold { seen: now, held: false };
        assert!(!hold.kept(now + HOLD / 2, true));
        assert!(hold.kept(now + HOLD, true));
        assert!(!hold.kept(now + HOLD * 3, true));
        assert!(hold.drawn(now + HOLD * 4));
        assert!(!hold.drawn(now + HOLD * 4));
        assert!(!hold.kept(now + HOLD * 10, false));
    }
}
