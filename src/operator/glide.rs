//! A slide change in the middle part, as numbers: how each slide looks, where the frame is and how far the pane is
//! scrolled, between the slide that was live and the one that is.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const LENGTH: Duration = Duration::from_millis(260);
/// The outputs draw a slide change in this time, two refreshes at 120 Hz: a frame of the motion within it makes theirs
/// late.
const HOLD: Duration = Duration::from_millis(17);
/// With *Reduce motion*: everything is in its place at once, the frame and the tags fade in.
const FADE: Duration = Duration::from_millis(160);
const FADE_FROM: f32 = 0.35;
/// Sizes words are drawn at between small and large are whole steps of this share of the large one: GPUI keeps the
/// glyphs of every size it drew.
const SIZE_STEPS: f32 = 200.;

/// How much a slide is each of these, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lit {
    pub large: f32,
    pub live: f32,
    pub next: f32,
}

/// All slides at one moment. The frame's place is counted in columns and rows, so it stays on its row while the rows
/// change height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// Those that aren't all zero.
    lit: BTreeMap<usize, Lit>,
    pub column: f32,
    pub row: f32,
    /// Red at 1, neutral at 0.
    pub red: f32,
    /// How visible the frame is.
    pub shown: f32,
}

impl Pose {
    /// `framed` is the slide in the frame: the live one, else the next.
    pub fn of(live: Option<usize>, next: Option<usize>, cleared: bool, columns: usize) -> Pose {
        let framed = live.or(next);
        let mut lit = BTreeMap::new();
        for (ix, is) in [(framed, Lit { large: 1., ..Lit::default() }), (live, Lit { large: 1., live: 1., next: 0. })] {
            ix.map(|ix| lit.insert(ix, is));
        }
        if let Some(ix) = next.filter(|_| next != live) {
            lit.entry(ix).or_default().next = 1.;
        }
        let at = framed.unwrap_or(0);
        Pose {
            lit,
            column: (at % columns) as f32,
            row: (at / columns) as f32,
            red: if live.is_some() && !cleared { 1. } else { 0. },
            shown: if framed.is_some() { 1. } else { 0. },
        }
    }

    pub fn lit(&self, ix: usize) -> Lit {
        self.lit.get(&ix).copied().unwrap_or_default()
    }

    fn mix(&self, to: &Pose, t: f32) -> Pose {
        let lit = self.lit.keys().chain(to.lit.keys()).map(|&ix| {
            let (a, b) = (self.lit(ix), to.lit(ix));
            (ix, Lit { large: mix(a.large, b.large, t), live: mix(a.live, b.live, t), next: mix(a.next, b.next, t) })
        });
        Pose {
            lit: lit.collect(),
            column: mix(self.column, to.column, t),
            row: mix(self.row, to.row, t),
            red: mix(self.red, to.red, t),
            shown: mix(self.shown, to.shown, t),
        }
    }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// cubic-bezier(.2, 0, 0, 1), the kit's curve for things that move.
fn ease(x: f32) -> f32 {
    if x <= 0. {
        return 0.;
    }
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..20 {
        let u = (low + high) / 2.;
        if 0.6 * u * (1. - u) * (1. - u) + u * u * u < x { low = u } else { high = u }
    }
    let u = (low + high) / 2.;
    3. * u * u * (1. - u) + u * u * u
}

/// The share of the large size that a slide's words are drawn at. `small` itself at rest.
pub fn word_scale(small: f32, large: f32) -> f32 {
    match large {
        0. => small,
        1. => 1.,
        _ => (mix(small, 1., large) * SIZE_STEPS).round() / SIZE_STEPS,
    }
}

/// The height of each row of slides while its words are small, and while they are large.
#[derive(Default)]
pub struct Rows(pub Vec<(f32, f32)>);

impl Rows {
    /// Where each row starts, and after them where the last one ends.
    pub fn tops(&self, pose: &Pose) -> Vec<f32> {
        let mut end = 0.;
        let mut tops = Vec::with_capacity(self.0.len() + 1);
        tops.push(end);
        for (ix, &(small, large)) in self.0.iter().enumerate() {
            end += if small == large { small } else { mix(small, large, pose.lit(ix).large) };
            tops.push(end);
        }
        tops
    }
}

/// The frame's top and height among rows starting at `tops`.
pub fn framed(tops: &[f32], row: f32) -> (f32, f32) {
    let last = tops.len().saturating_sub(2);
    let (a, t) = ((row.max(0.) as usize).min(last), row.fract());
    let b = (a + 1).min(last);
    let height = |ix: usize| tops[ix + 1] - tops[ix];
    (mix(tops[a], tops[b], t), mix(height(a), height(b), t))
}

/// Rows of which something is between `from` and `to`.
pub fn in_view(tops: &[f32], from: f32, to: f32) -> std::ops::Range<usize> {
    let rows = tops.len().saturating_sub(1);
    let first = tops[..rows].partition_point(|&top| top <= from).saturating_sub(1);
    first..tops[..rows].partition_point(|&top| top < to).max(first)
}

/// The least scroll from `y` that shows rows `row` to `next`, with some of the row before when it goes up.
pub fn reveal(tops: &[f32], row: usize, next: usize, y: f32, view: f32) -> f32 {
    const BEFORE: f32 = 40.;
    let last = tops.len().saturating_sub(2);
    let (top, end) = (tops[row.min(last)], tops[next.min(last) + 1]);
    let y = if end > y + view { (end - view).min(top) } else { y };
    clamp_scroll(tops, if top < y { top - BEFORE } else { y }, view)
}

pub fn clamp_scroll(tops: &[f32], y: f32, view: f32) -> f32 {
    y.min(tops.last().map_or(0., |end| end - view)).max(0.)
}

struct Run {
    from: Pose,
    to: Pose,
    /// Until the operator scrolls.
    scroll: Option<(f32, f32)>,
    /// `HOLD` after the first frame, which is as things were; None until that is drawn.
    start: Option<Instant>,
    fade: bool,
}

/// What the middle part shows now, and where it is going.
#[derive(Default)]
pub struct Glide {
    pub pose: Pose,
    pub y: f32,
    /// Of the frame and the tags.
    pub opacity: f32,
    run: Option<Run>,
}

impl Glide {
    pub fn moving(&self) -> bool {
        self.run.is_some()
    }

    /// Something other than its opacity changes from frame to frame.
    pub fn travels(&self) -> bool {
        self.run.as_ref().is_some_and(|run| !run.fade)
    }

    /// How long nothing moves yet.
    pub fn held(&self, now: Instant) -> Option<Duration> {
        let start = self.run.as_ref()?.start?;
        start.checked_duration_since(now).filter(|left| !left.is_zero())
    }

    pub fn goal(&self) -> &Pose {
        self.run.as_ref().map_or(&self.pose, |run| &run.to)
    }

    pub fn goal_y(&self) -> f32 {
        self.run.as_ref().and_then(|run| run.scroll).map_or(self.y, |scroll| scroll.1)
    }

    pub fn rest(&mut self, pose: Pose, y: f32) {
        *self = Glide { pose, y, opacity: 1., run: None };
    }

    /// Where the motion under way ends, at once.
    pub fn finish(&mut self) {
        self.rest(self.goal().clone(), self.goal_y());
    }

    /// The row the frame is on, or on its way to, is in view once nothing moves.
    pub fn ends_in_view(&self, rows: &Rows, view: f32) -> bool {
        let (goal, y) = (self.goal(), self.goal_y());
        goal.shown > 0. && in_view(&rows.tops(goal), y, y + view).contains(&(goal.row as usize))
    }

    /// The operator scrolled to `y`: a motion under way leaves the scrolling to them.
    pub fn scrolled(&mut self, y: f32) {
        self.y = y;
        self.run.iter_mut().for_each(|run| run.scroll = None);
    }

    /// From what is on screen now to `to`, scrolled to `y`. A scroll of more than `view` starts that far from its end,
    /// and the frame no further off than `rows`, those in view where it starts.
    pub fn go(&mut self, to: Pose, y: f32, view: f32, rows: impl Fn(f32) -> std::ops::Range<usize>, fade: bool) {
        let (mut from, mut to) = (self.pose.clone(), to);
        let start = self.y.clamp(y - view, y + view);
        if start != self.y {
            let rows = rows(start);
            from.row = from.row.clamp(rows.start as f32, rows.end.max(rows.start) as f32);
        }
        if from.shown == 0. {
            from = Pose { column: to.column, row: to.row, red: to.red, ..from };
        }
        if to.shown == 0. {
            to = Pose { column: from.column, row: from.row, red: from.red, ..to };
        }
        self.run = Some(Run { from, to, scroll: Some((start, y)), start: None, fade });
    }

    pub fn step(&mut self, now: Instant) {
        let Some(run) = &mut self.run else { return };
        let since = now.saturating_duration_since(*run.start.get_or_insert(now + HOLD));
        let done = (since.as_secs_f32() / if run.fade { FADE } else { LENGTH }.as_secs_f32()).min(1.);
        let t = if run.fade { 1. } else { ease(done) };
        if let Some((from, to)) = run.scroll {
            self.y = mix(from, to, t);
        }
        self.opacity = if run.fade { mix(FADE_FROM, 1., done) } else { 1. };
        if done == 1. || run.fade {
            self.pose = run.to.clone();
        } else {
            self.pose = run.from.mix(&run.to, t);
        }
        if done == 1. {
            self.y = run.scroll.map_or(self.y, |scroll| scroll.1);
            self.run = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: f32 = 300.;

    fn at(ix: usize) -> Pose {
        Pose::of(Some(ix), Some(ix + 1), false, 1)
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Slides of 50 points, 100 while live.
    fn rows(count: usize) -> Rows {
        Rows(vec![(50., 100.); count])
    }

    fn go(glide: &mut Glide, rows: &Rows, to: usize) {
        let pose = at(to);
        let y = reveal(&rows.tops(&pose), to, to + 1, glide.y, VIEW);
        let now = rows.tops(&glide.pose);
        glide.go(pose, y, VIEW, |y| in_view(&now, y, y + VIEW), false);
    }

    fn shows(glide: &Glide, rows: &Rows, ix: usize) -> bool {
        let tops = rows.tops(&glide.pose);
        tops[ix] >= glide.y - 1. && tops[ix + 1] <= glide.y + VIEW + 1.
    }

    fn resting(ix: usize) -> Glide {
        let mut glide = Glide::default();
        glide.rest(at(ix), 0.);
        glide
    }

    #[test]
    fn the_live_slide_has_the_frame_and_else_the_next_one() {
        let pose = Pose::of(Some(3), Some(4), false, 1);
        assert_eq!((pose.row, pose.red, pose.shown), (3., 1., 1.));
        assert_eq!(pose.lit(3), Lit { large: 1., live: 1., next: 0. });
        assert_eq!(pose.lit(4), Lit { large: 0., live: 0., next: 1. });
        assert_eq!(pose.lit(5), Lit::default());
        let pose = Pose::of(None, Some(4), false, 3);
        assert_eq!((pose.column, pose.row, pose.red), (1., 1., 0.));
        assert_eq!(pose.lit(4), Lit { large: 1., live: 0., next: 1. });
        // Cleared: Next brings the same slide back.
        let pose = Pose::of(Some(3), Some(3), true, 1);
        assert_eq!((pose.red, pose.lit(3)), (0., Lit { large: 1., live: 1., next: 0. }));
        assert_eq!(Pose::of(None, None, false, 1).shown, 0.);
    }

    #[test]
    fn a_change_starts_where_things_are_and_ends_in_its_place() {
        let (rows, t0) = (rows(10), Instant::now());
        let mut glide = resting(0);
        go(&mut glide, &rows, 1);
        glide.step(t0 + ms(50) - HOLD);
        assert_eq!((glide.pose.row, glide.pose.lit(0).large), (0., 1.), "the first frame is the old one");
        assert_eq!(glide.held(t0 + ms(50) - HOLD), Some(HOLD), "and the outputs draw after it");
        assert_eq!(glide.held(t0 + ms(50)), None);
        let mut before = 0.;
        for frame in 1..26 {
            glide.step(t0 + ms(50 + frame * 10));
            assert!(glide.pose.row >= before && glide.moving());
            before = glide.pose.row;
            let (old, new) = (glide.pose.lit(0).large, glide.pose.lit(1).large);
            assert!((old + new - 1.).abs() < 1e-3, "one shrinks as the other grows");
        }
        glide.step(t0 + ms(310));
        assert!(!glide.moving() && glide.pose == at(1));
    }

    #[test]
    fn a_press_during_a_change_goes_on_from_what_is_on_screen() {
        let (rows, t0) = (rows(30), Instant::now());
        let mut glide = resting(0);
        go(&mut glide, &rows, 1);
        glide.step(t0 - HOLD);
        for press in 2..20 {
            glide.step(t0 + ms(press as u64 * 80));
            let (pose, y) = (glide.pose.clone(), glide.y);
            go(&mut glide, &rows, press);
            glide.step(t0 + ms(press as u64 * 80 + 8));
            assert!(glide.pose.row == pose.row && glide.y == y, "nothing jumps");
        }
        glide.step(t0 + ms(5000));
        assert_eq!(glide.pose, at(19));
        let tops = rows.tops(&glide.pose);
        assert_eq!(glide.y, reveal(&tops, 19, 20, glide.y, VIEW), "the live row and the next are in view");
        assert!(tops[19] >= glide.y && tops[21] <= glide.y + VIEW);
    }

    #[test]
    fn a_change_of_the_rows_finds_the_motion_at_its_end() {
        let (rows, t0) = (rows(40), Instant::now());
        let mut glide = resting(0);
        go(&mut glide, &rows, 39);
        glide.step(t0 - HOLD);
        glide.step(t0 + ms(20));
        assert!(!shows(&glide, &rows, 39) && glide.ends_in_view(&rows, VIEW));
        glide.finish();
        assert!(glide.pose == at(39) && shows(&glide, &rows, 39) && !glide.moving());
        // The operator had scrolled away from it.
        glide.scrolled(0.);
        assert!(!glide.ends_in_view(&rows, VIEW));
    }

    #[test]
    fn a_far_jump_passes_no_more_than_a_view() {
        let (rows, t0) = (rows(500), Instant::now());
        for (from, to) in [(0, 499), (499, 0), (10, 300)] {
            let mut glide = resting(from);
            let there = rows.tops(&at(from));
            glide.y = reveal(&there, from, from + 1, 0., VIEW);
            go(&mut glide, &rows, to);
            glide.step(t0 - HOLD);
            let first = rows.tops(&glide.pose);
            let seen = in_view(&first, glide.y, glide.y + VIEW);
            assert!(to.abs_diff(seen.start) < 16, "{from} to {to}: starts at {seen:?}");
            assert!((seen.start as f32..=seen.end as f32).contains(&glide.pose.row), "{from} to {to}: {}", glide.pose.row);
            glide.step(t0 + LENGTH);
            assert!(glide.pose == at(to) && glide.y == reveal(&rows.tops(&at(to)), to, to + 1, glide.y, VIEW));
        }
    }

    #[test]
    fn with_reduce_motion_nothing_moves() {
        let (rows, t0) = (rows(30), Instant::now());
        let mut glide = resting(0);
        let y = reveal(&rows.tops(&at(20)), 20, 21, 0., VIEW);
        glide.go(at(20), y, VIEW, |_| 0..0, true);
        assert!(!glide.travels());
        glide.step(t0 - HOLD);
        for frame in 0..17 {
            glide.step(t0 + ms(frame * 10));
            assert!(glide.pose == at(20) && glide.y == y);
            assert!((glide.opacity - (FADE_FROM + (1. - FADE_FROM) * frame as f32 / 16.)).abs() < 1e-3);
        }
        assert!(!glide.moving());
    }

    #[test]
    fn the_operators_own_scroll_is_left_alone() {
        let (rows, t0) = (rows(30), Instant::now());
        let mut glide = resting(0);
        go(&mut glide, &rows, 20);
        glide.step(t0 - HOLD);
        glide.scrolled(77.);
        glide.step(t0 + ms(100));
        assert_eq!(glide.y, 77.);
        glide.step(t0 + LENGTH);
        assert!(glide.y == 77. && glide.pose == at(20) && !glide.moving());
    }

    #[test]
    fn a_frame_that_comes_or_goes_does_so_in_its_place() {
        let t0 = Instant::now();
        let none = Pose::of(None, None, false, 1);
        let mut glide = Glide::default();
        glide.rest(none.clone(), 0.);
        glide.go(at(5), 0., VIEW, |_| 0..9, false);
        glide.step(t0 - HOLD);
        glide.step(t0 + ms(30));
        assert!(glide.pose.row == 5. && glide.pose.shown > 0. && glide.pose.shown < 1.);
        glide.step(t0 + LENGTH);
        glide.go(none, 0., VIEW, |_| 0..9, false);
        glide.step(t0 - HOLD);
        glide.step(t0 + ms(30));
        assert!(glide.pose.row == 5. && glide.pose.shown < 1.);
    }

    #[test]
    fn words_are_drawn_at_few_sizes() {
        let small = 18. / 21.;
        assert_eq!((word_scale(small, 0.), word_scale(small, 1.)), (small, 1.));
        let sizes: std::collections::BTreeSet<u32> =
            (0..=10_000).map(|n| word_scale(small, n as f32 / 10_000.).to_bits()).collect();
        assert!((25..=35).contains(&sizes.len()), "{}", sizes.len());
    }

    #[test]
    fn the_curve_is_the_kits() {
        assert!(ease(0.) < 1e-3 && ease(1.) > 0.999);
        // As a browser has it.
        for (x, y) in [(0.1, 0.156), (0.25, 0.607), (0.5, 0.878)] {
            assert!((ease(x) - y).abs() < 1e-3, "{x}: {}", ease(x));
        }
    }

    #[test]
    fn rows_in_view() {
        let tops = rows(10).tops(&at(1));
        assert_eq!(tops[..4], [0., 50., 150., 200.]);
        assert_eq!(in_view(&tops, 0., 50.), 0..1);
        assert_eq!(in_view(&tops, 50., 151.), 1..3);
        assert_eq!(in_view(&tops, 540., 900.), 9..10);
        assert_eq!(in_view(&[0.], 0., 100.), 0..0);
        assert_eq!(framed(&tops, 0.5), (25., 75.));
        assert_eq!(framed(&tops, 9.), (500., 50.));
        assert_eq!(clamp_scroll(&tops, 900., 300.), 250.);
        assert_eq!(clamp_scroll(&tops, 100., 600.), 0.);
    }
}
