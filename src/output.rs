use crate::layers::{self, Layers, Message};
use crate::media::{self, Shown};
use crate::theme::{Background, CaptionPosition, HAlign, LongLines, Theme, TransitionStyle, VAlign};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Starts a second-language line of `Live.text`, drawn under the line above in the theme's secondary style. UI that
/// shows slide text as text strips it with `plain_text`.
pub const SECONDARY: char = '\u{1f}';

pub fn plain_text(text: &str) -> String {
    text.replace(SECONDARY, "")
}

/// Empty `text` = cleared: caption and footer hidden, background kept. Whatever replaces it keeps the old `black` and
/// `layers`, or the screen un-blacks and the message, overlay and captions go.
#[derive(Clone, Default, PartialEq)]
pub struct Live {
    pub text: SharedString,
    pub caption: SharedString,
    pub footer: SharedString,
    /// One keeps its room even when only the first slide draws it, so the text stays put between slides.
    pub item_footer: SharedString,
    /// Every slide of the item (a song), which the theme's `one_size` fits together. Empty = fit `text` alone.
    pub group: Arc<[SharedString]>,
    /// A Bible passage: its line breaks aren't the author's, so it wraps whenever that sets it bigger, and a look may
    /// give it a theme of its own. Kept when the text is cleared: its background stays up.
    pub prose: bool,
    /// The most rows, a second language's counted apart; 0 = any number. Only a look sets it (`Look::apply`).
    pub rows: u8,
    /// Wrapped, every word stays whole and every row in sight: smaller, rather than a word broken or a row cut off.
    pub whole_words: bool,
    pub theme: Arc<Theme>,
    pub black: bool,
    /// When a running countdown reaches 0:00; the operator rewrites `text` as it ticks.
    pub countdown: Option<Instant>,
    pub test_pattern: bool,
    pub layers: Layers,
    pub media: Option<Arc<Shown>>,
}

impl Live {
    /// More than a background, when it isn't black.
    pub fn shows_something(&self) -> bool {
        let layers = &self.layers;
        !self.text.is_empty()
            || self.media.is_some()
            || self.test_pattern
            || layers.message.is_some()
            || layers.overlay.is_some()
            || layers.captions.is_some()
    }
}

pub struct OutputView {
    shown: Live,
    /// None = it is in place; with how strong its caption and footer already were.
    arriving: Option<(Instant, [f32; 2])>,
    /// Oldest first.
    leaving: Vec<Leaving>,
    /// On screen: `shown`'s, or the one before while that is `waiting`.
    media: Option<Arc<Shown>>,
    /// The slide whose background is on screen, likewise.
    under: Live,
    /// Fading out. Set only when the media or the background changes, so the same picture or video never dips or
    /// starts over.
    prev_media: Option<(Option<Arc<Shown>>, Instant)>,
    prev_bg: Option<(Live, Instant)>,
    /// Since when `shown` has a picture that isn't up.
    waiting: Option<Instant>,
    prev_message: Option<(Option<Arc<Message>>, Instant)>,
    black_fade: Option<(f32, Instant)>,
    /// No background at all, not even black: a Transparent look's clear window.
    clear: bool,
    by_hand: Option<ByHand>,
    parts: Option<Parts>,
    feed: EntityId,
}

/// Views GPUI redraws only when the output notifies them or while they move, so a video, ticker or caption frame
/// doesn't rebuild the slide text and its shadow and outline copies.
struct Parts {
    text: Entity<Part>,
    message: Entity<Part>,
    captions: Entity<Part>,
}

impl Parts {
    fn new(cx: &mut Context<OutputView>) -> Self {
        let view = cx.weak_entity();
        let mut part = |kind| cx.new(|_| Part { kind, view: view.clone() });
        let (text, message, captions) = (part(PartKind::Text), part(PartKind::Message), part(PartKind::Captions));
        let parts = Self { text, message, captions };
        let text = parts.text.downgrade();
        cx.observe_global::<Cued>(move |_, cx| _ = text.update(cx, |_, cx| cx.notify())).detach();
        parts
    }
}

struct Part {
    kind: PartKind,
    view: WeakEntity<OutputView>,
}

#[derive(PartialEq)]
pub struct Cue {
    feed: EntityId,
    /// What was up when the cue was made: once another slide is up the cue is an old one and isn't laid out.
    over: SharedString,
    next: Live,
}

impl Cue {
    pub fn new(feed: &Entity<Live>, next: Live, cx: &App) -> Self {
        Self { feed: feed.entity_id(), over: standing(feed.read(cx)), next }
    }

    fn fits(&self, feed: EntityId, shown: &Live) -> bool {
        self.feed == feed && self.over == standing(shown) && self.next.text != shown.text
    }

    /// The video Go starts, so its first picture is in the window by then. A theme's isn't open yet: only a video of its
    /// own is held on its first frame.
    fn video(&self, feed: EntityId, shown: &Live) -> Option<Arc<Shown>> {
        let own = self.next.media.as_ref().filter(|m| m.sound().is_some() && shown.media.as_ref() != Some(*m));
        own.filter(|_| self.feed == feed && self.over == standing(shown)).cloned()
    }
}

/// Not a countdown's: each tick would make the cue an old one.
fn standing(live: &Live) -> SharedString {
    if live.countdown.is_some() { SharedString::default() } else { live.text.clone() }
}

struct Cued(Vec<Cue>);

impl Global for Cued {}

/// Laid out unseen, so Go's first frame finds its lines shaped and glyphs drawn (5 to 15 ms for a slide never shown).
/// Call it while nothing moves: the layout costs the output a frame.
pub fn cue(cues: Vec<Cue>, cx: &mut App) {
    if cx.try_global::<Cued>().map_or(!cues.is_empty(), |c| c.0 != cues) {
        cx.set_global(Cued(cues));
    }
}

#[derive(Clone, Copy)]
enum PartKind {
    Text,
    Message,
    Captions,
}

struct Leaving {
    live: Live,
    moment: Moment,
    start: Instant,
    length: Duration,
}

/// Stepping faster drops the oldest, by then all but gone.
const LEAVING: usize = 3;

/// Black's fade. Text and backgrounds take their theme's `transition`.
const FADE: Duration = Duration::from_millis(400);
/// The longest a new picture not yet decoded sharp (a slide that wasn't cued) holds the old one up.
const PICTURE_WAIT: Duration = Duration::from_secs(1);

impl OutputView {
    /// `sound`: this output plays a media video's sound; only one output may. `clear`: a window opened transparent.
    pub fn new(live: Entity<Live>, sound: bool, clear: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&live, move |this, live, cx| {
            let new = live.read(cx).clone();
            if new == this.shown {
                return;
            }
            let now = Instant::now();
            let (text, _) = fades(&this.shown, &new);
            let repainted = new.media != this.shown.media || backdrop(&new) != backdrop(&this.shown);
            if new.layers.message != this.shown.layers.message {
                this.prev_message = Some((this.shown.layers.message.clone(), now));
            }
            if new.black != this.shown.black {
                this.black_fade = Some((this.black_level(), now));
            }
            if text {
                this.hand_over(&new, now, cx.reduce_motion());
            }
            if sound {
                crate::video::set_sound(heard(&new, cx), cx);
            }
            if let Some(parts) = &this.parts {
                let (old, layers) = (&this.shown.layers, &new.layers);
                let text = Live { layers: layers.clone(), ..this.shown.clone() } != new;
                let message = old.message != layers.message;
                // The captions sit past a message band on their edge.
                let captions = message || old.captions != layers.captions;
                for (part, changed) in [(&parts.text, text), (&parts.message, message), (&parts.captions, captions)] {
                    if changed {
                        part.update(cx, |_, cx| cx.notify());
                    }
                }
            }
            this.shown = new;
            if repainted {
                this.waiting = Some(now);
                this.keep_pictures(cx);
            }
            cx.notify();
        })
        .detach();
        let (shown, feed) = (live.read(cx).clone(), live.entity_id());
        let view = cx.entity_id();
        media::on_air(view, [&shown].map(on_air).into(), cx);
        cx.on_release(move |_, cx| media::output_closed(view, cx)).detach();
        if sound {
            cx.on_release(|_, cx| crate::video::set_sound(None, cx)).detach();
            cx.observe_global::<Muted>(|this, cx| crate::video::set_sound(heard(&this.shown, cx), cx)).detach();
            crate::video::set_sound(heard(&shown, cx), cx);
        }
        Self {
            media: shown.media.clone(),
            under: shown.clone(),
            shown,
            arriving: None,
            leaving: vec![],
            prev_media: None,
            prev_bg: None,
            waiting: None,
            prev_message: None,
            black_fade: None,
            clear,
            by_hand: None,
            parts: None,
            feed,
        }
    }

    pub fn placed_by_hand(self, by_hand: ByHand) -> Self {
        Self { by_hand: Some(by_hand), ..self }
    }

    /// `draw` drops each when it is done.
    fn changing(&self) -> bool {
        let moving = self.arriving.is_some() || !self.leaving.is_empty();
        let picture = self.waiting.is_some() || self.prev_media.is_some() || self.prev_bg.is_some();
        moving || picture || self.prev_message.is_some() || self.black_fade.is_some()
    }

    /// Puts up the media and background of `shown`, together, once `ready`. What is on screen stays fully up until
    /// then, however short the fade, rather than giving way to black or a soft copy; at most for `PICTURE_WAIT`.
    /// How far the media and the background have come in, 0 to 1.
    fn change_picture(&mut self, now: Instant, fade: Duration, ready: impl FnOnce(&Live) -> bool) -> (f32, f32) {
        // First: this may be the last draw until Black lifts, so what it hides changes at once.
        if self.black_fade.is_some_and(|(_, start)| now >= start + FADE) {
            self.black_fade = None;
        }
        let covered = self.shown.black && self.black_fade.is_none();
        let fade = if covered { Duration::ZERO } else { fade };
        if self.waiting.is_some_and(|since| !ready(&self.shown) && !covered && now < since + PICTURE_WAIT) {
            if self.text_waits()
                && let Some((start, _)) = &mut self.arriving
            {
                *start = now;
            }
        } else {
            self.waiting = None;
            let hidden = self.media.is_some() && self.prev_media.is_none();
            if self.media != self.shown.media {
                let old = std::mem::replace(&mut self.media, self.shown.media.clone());
                self.prev_media = Some((old, now));
            }
            // Media comes in over the old background, which changes unseen once hidden.
            if self.media.is_none() {
                let old = std::mem::replace(&mut self.under, self.shown.clone());
                if !hidden && fades(&old, &self.under).1 {
                    self.prev_bg = Some((old, now));
                }
            }
        }
        let come = |start: Instant| fraction(now.saturating_duration_since(start), fade);
        let media_t = self.prev_media.as_ref().map_or(1.0, |(_, start)| come(*start));
        if media_t >= 1.0 {
            self.prev_media = None;
            if self.media.is_some() && self.waiting.is_none() {
                self.under = self.shown.clone();
                self.prev_bg = None;
            }
        }
        let bg_t = self.prev_bg.as_ref().map_or(1.0, |(_, start)| come(*start));
        if bg_t >= 1.0 {
            self.prev_bg = None;
        }
        (media_t, bg_t)
    }

    /// The new words come with their picture, not over the old media.
    fn text_waits(&self) -> bool {
        self.waiting.is_some() && self.media.is_some()
    }

    /// Those on screen and the next one aren't dropped from the cache, or they would go black.
    fn keep_pictures(&self, cx: &mut Context<Self>) {
        let (old_media, old_bg) = (self.prev_media.as_ref().map(|m| &m.0), self.prev_bg.as_ref().map(|b| &b.0));
        let old = media::OnAir { media: old_media.cloned().flatten(), behind: old_bg.and_then(|old| on_air(old).behind) };
        let mut pictures = vec![media::OnAir { media: self.media.clone(), ..on_air(&self.under) }, old];
        pictures.extend(self.waiting.map(|_| on_air(&self.shown)));
        media::on_air(cx.entity_id(), pictures, cx);
    }

    /// Whether its next frame differs from its last with nothing new to show. A covered capture window is drawn only
    /// while this holds, `video::frames_wanted` asks, or the view is notified (`platform::keep_drawing`): anything else
    /// that moves would stream frozen.
    pub fn moving(&self, reduce_motion: bool) -> bool {
        let ticker = self.shown.layers.message.as_ref().is_some_and(|m| m.style.ticker);
        self.changing() || (ticker && !self.shown.black && !reduce_motion)
    }

    fn arrival(&self, reduce_motion: bool) -> Moment {
        let style = motion(self.shown.theme.transition_style, reduce_motion);
        match self.arriving {
            Some((_, from)) if self.text_waits() => Moment::arriving(style, 0.0, from),
            Some((start, from)) => Moment::arriving(style, progress(start, transition(&self.shown.theme)), from),
            None => Moment { style, ..Moment::REST },
        }
    }

    fn hand_over(&mut self, new: &Live, now: Instant, reduce_motion: bool) {
        let at = self.arrival(reduce_motion);
        let (held, strength) = (holds(&self.shown, new), [at.caption, at.footer]);
        // A held caption or footer goes on in `new` as it was; the leaving slide no longer draws it.
        let [caption, footer] = [0, 1].map(|i| if held[i] { 0.0 } else { strength[i] });
        let out = motion(new.theme.transition_style, reduce_motion);
        if self.leaving.len() == LEAVING {
            self.leaving.remove(0);
        }
        let moment = Moment { out, gone: 0.0, caption, footer, ..at };
        self.leaving.push(Leaving { live: self.shown.clone(), moment, start: now, length: transition(&new.theme) });
        self.arriving = Some((now, [0, 1].map(|i| if held[i] { strength[i] } else { 0.0 })));
    }

    fn black_level(&self) -> f32 {
        let target = if self.shown.black { 1.0 } else { 0.0 };
        match self.black_fade {
            Some((from, start)) => from + (target - from) * ease_in_out(progress(start, FADE)),
            None => target,
        }
    }
}

/// Fades play under Reduce Motion too; only movement stops (`motion`).
pub fn progress(start: Instant, fade: Duration) -> f32 {
    fraction(start.elapsed(), fade)
}

/// A zero-length fade is a cut: done at once.
fn fraction(elapsed: Duration, fade: Duration) -> f32 {
    if fade.is_zero() { 1.0 } else { (elapsed.as_secs_f32() / fade.as_secs_f32()).min(1.0) }
}

pub fn transition(theme: &Theme) -> Duration {
    match theme.transition_style {
        TransitionStyle::Cut => Duration::ZERO,
        _ => Duration::from_millis(theme.transition_ms.into()),
    }
}

fn motion(style: TransitionStyle, reduce_motion: bool) -> TransitionStyle {
    match style {
        TransitionStyle::Slide | TransitionStyle::Zoom | TransitionStyle::Rise if reduce_motion => TransitionStyle::Fade,
        style => style,
    }
}

/// Shares of the screen height.
const SLIDE: f32 = 0.06;
const RISE: f32 = 0.03;
/// Shares of the text's own size.
const ZOOM: f32 = 0.92;
const ZOOM_OUT: f32 = 1.04;
const ZOOM_STEPS: f32 = 200.0;
/// Every size text is drawn at is a power of this. GPUI keeps the glyphs of every size drawn until the window's scale
/// changes, so sizes of their own for each slide, and for each step of its zoom, would add more all service long.
const SIZE_STEP: f32 = 1.005;
/// The old text is gone by this share of the length, so it and the new are never both strongly visible.
const LEAVE: f32 = 0.25;

/// How far a slide has come in and gone out, each 0 to 1 of its transition, not eased.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    style: TransitionStyle,
    t: f32,
    out: TransitionStyle,
    /// 0 = it stays.
    gone: f32,
    caption: f32,
    footer: f32,
}

/// `rise`: below its place, a share of the screen height (negative = above); `scale`: a share of its own size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    opacity: f32,
    rise: f32,
    scale: f32,
}

impl Moment {
    const REST: Moment =
        Moment { style: TransitionStyle::Fade, t: 1.0, out: TransitionStyle::Fade, gone: 0.0, caption: 1.0, footer: 1.0 };

    /// `from`: how strong its caption and footer already were (1 = held from the slide before, `holds`), so they
    /// never dip.
    fn arriving(style: TransitionStyle, t: f32, from: [f32; 2]) -> Moment {
        let come = settle(Moment { t, ..Moment::REST }.came());
        let [caption, footer] = from.map(|f| f + (1.0 - f) * come);
        Moment { style, t, caption, footer, ..Moment::REST }
    }

    fn came(self) -> f32 {
        self.t.clamp(0.0, 1.0)
    }

    fn went(self) -> f32 {
        (self.gone / LEAVE).min(1.0)
    }

    fn left(self) -> f32 {
        (1.0 - self.went()).powi(2)
    }

    /// The test pattern only fades, whatever the style.
    fn fade(self) -> f32 {
        settle(self.came()) * self.left()
    }

    fn by_line(self) -> bool {
        self.style == TransitionStyle::Rise && self.t < 1.0
    }

    fn pose(self, line: usize, lines: usize) -> Pose {
        let e = settle(self.came());
        let fade = Pose { opacity: e, rise: 0.0, scale: 1.0 };
        let arrival = match self.style {
            TransitionStyle::Slide => Pose { rise: SLIDE * (1.0 - e), ..fade },
            TransitionStyle::Zoom => Pose { scale: ZOOM + (1.0 - ZOOM) * e, ..fade },
            TransitionStyle::Rise => {
                let e = settle(line_progress(self.came(), line, lines));
                Pose { opacity: e, rise: RISE * (1.0 - e), scale: 1.0 }
            }
            _ => fade,
        };
        // Leaving speeds up as it goes, so it is barely moving while it is still clearly visible.
        let u = self.went().powi(2);
        let (rise, scale) = match self.out {
            TransitionStyle::Slide => (-SLIDE * u, 1.0),
            TransitionStyle::Zoom => (0.0, 1.0 + (ZOOM_OUT - 1.0) * u),
            _ => (0.0, 1.0),
        };
        let scale = (arrival.scale * scale * ZOOM_STEPS).round() / ZOOM_STEPS;
        Pose { opacity: arrival.opacity * self.left(), rise: arrival.rise + rise, scale }
    }
}

fn settle(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// Unchanged caption and footer stay at full strength rather than fading against themselves.
fn holds(old: &Live, new: &Live) -> [bool; 2] {
    let t = &new.theme;
    let same = !old.text.is_empty()
        && !new.text.is_empty()
        && !old.test_pattern
        && !new.test_pattern
        && old.theme == new.theme
        && footer_room(old) == footer_room(new);
    // A caption next to the text moves with the text's height, unless the text keeps to that edge.
    let placed = match t.caption_position {
        CaptionPosition::Top | CaptionPosition::Bottom => true,
        CaptionPosition::AboveText => t.position == VAlign::Top,
        CaptionPosition::BelowText => t.position == VAlign::Bottom,
    };
    let kept = |a: &SharedString, b: &SharedString| same && !b.is_empty() && a == b;
    [placed && kept(&old.caption, &new.caption), kept(&old.footer, &new.footer)]
}

pub fn footer_room(live: &Live) -> bool {
    !live.item_footer.is_empty() || !live.footer.is_empty()
}

/// The last line ends at 1, so the whole slide still takes the theme's length.
fn line_progress(t: f32, line: usize, lines: usize) -> f32 {
    let gaps = lines.saturating_sub(1) as f32;
    let stagger = if gaps > 0.0 { (0.5 / gaps).min(0.15) } else { 0.0 };
    ((t - stagger * line as f32) / (1.0 - stagger * gaps)).clamp(0.0, 1.0)
}

/// (text, background). The background only when it really changes, so stepping through slides never restarts a video.
/// A countdown tick never fades; a message or overlay change leaves the text alone; an edit to the theme on screen
/// (same theme, same slide) repaints at once rather than fading at every slider step.
pub fn fades(old: &Live, new: &Live) -> (bool, bool) {
    let edited = old.theme.id == new.theme.id
        && old.theme != new.theme
        && (Live { theme: new.theme.clone(), black: new.black, layers: new.layers.clone(), ..old.clone() }) == *new;
    if edited {
        return (false, false);
    }
    let tick = old.countdown.is_some() && old.countdown == new.countdown;
    let digits = if tick { new.text.clone() } else { old.text.clone() };
    let text = (Live { black: new.black, text: digits, layers: new.layers.clone(), ..old.clone() }) != *new;
    let background = old.theme.background != new.theme.background
        || old.theme.dim != new.theme.dim
        || old.layers.hide_background != new.layers.hide_background;
    (text, background)
}

fn sound(live: &Live) -> Option<(&std::path::Path, u64)> {
    live.media.as_deref().filter(|_| !live.black).and_then(Shown::sound)
}

/// The showing of a video (`Shown.take`) the operator has muted: its next one is heard again.
struct Muted(u64);

impl Global for Muted {}

pub fn muted(take: u64, cx: &App) -> bool {
    cx.try_global::<Muted>().is_some_and(|muted| muted.0 == take)
}

/// One at a time. False for a showing that isn't muted changes nothing.
pub fn set_muted(take: u64, mute: bool, cx: &mut App) {
    if muted(take, cx) != mute {
        cx.set_global(Muted(if mute { take } else { 0 }));
    }
}

fn heard<'a>(live: &'a Live, cx: &App) -> Option<(&'a std::path::Path, u64)> {
    sound(live).filter(|(_, take)| !muted(*take, cx))
}

/// None = Clear background's black.
fn backdrop(live: &Live) -> Option<Arc<Theme>> {
    (!live.layers.hide_background).then(|| live.theme.clone())
}

pub fn on_air(live: &Live) -> media::OnAir {
    media::OnAir { media: live.media.clone(), behind: picture_behind(live).map(Into::into) }
}

/// Decoded sharp for an output of `px`, a video's first picture there, or it failed; asks for it. Media hides the
/// background.
fn ready(live: &Live, px: (f32, f32), window: &mut Window, cx: &mut App) -> bool {
    match (live.media.as_deref(), &live.theme.background) {
        (Some(media), _) => media::ready(media, px, window, cx),
        _ if live.layers.hide_background => true,
        (None, Background::Image(path)) => media::ready_file(path, px, true, cx),
        (None, Background::Video(path)) => crate::video::ready(path, 0, true, ObjectFit::Cover, window, cx),
        (None, Background::Color(_)) => true,
    }
}

/// (path, take, repeat): the background's shared looping take 0, then the media's.
fn videos(live: &Live) -> impl Iterator<Item = (&std::path::Path, u64, bool)> {
    background_video(live).into_iter().chain(live.media.as_deref().and_then(Shown::video))
}

/// The theme's picture, where it has one and it shows.
fn picture_behind(live: &Live) -> Option<&std::path::Path> {
    match &live.theme.background {
        Background::Image(path) if !live.layers.hide_background => Some(path),
        _ => None,
    }
}

fn background_video(live: &Live) -> Option<(&std::path::Path, u64, bool)> {
    match &live.theme.background {
        Background::Video(path) if !live.layers.hide_background => Some((path.as_path(), 0, true)),
        _ => None,
    }
}

/// `media::render` is opaque, so the background under it isn't built; its video plays on undrawn (`video::keep`), so it
/// is where it should be when the media goes.
fn under_media(live: &Live, motion: Motion, window: &mut Window, cx: &mut App) -> bool {
    if live.media.is_none() {
        return false;
    }
    if motion.plays() {
        keep_background(live, window, cx);
    }
    true
}

fn keep_background(live: &Live, window: &mut Window, cx: &mut App) {
    if let Some((path, take, repeat)) = background_video(live) {
        crate::video::keep(path, take, repeat, window, cx);
    }
}

/// Silent and undrawn, so they are where they should be when Black lifts rather than dropped as unseen and started
/// over.
fn keep_videos(live: &Live, window: &mut Window, cx: &mut App) {
    for (path, take, repeat) in videos(live) {
        crate::video::keep(path, take, repeat, window, cx);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sheet<'a> {
    Media(&'a Shown),
    /// The background, drawn again to fade over a video.
    Backdrop,
    Black,
}

/// Bottom first, with opacities: the new over the old. GPUI's `surface` ignores opacity, so a video goes underneath
/// while what it replaces fades off it, and video to video dips through black. `bare`: what shows where there is no
/// media; None in a clear window.
fn media_change<'a>(
    old: Option<&'a Shown>,
    new: Option<&'a Shown>,
    f: f32,
    bare: Option<Sheet<'a>>,
) -> Vec<(Sheet<'a>, f32)> {
    let still = |m: Option<&'a Shown>| m.filter(|m| !m.is_video()).map(Sheet::Media);
    let video = |m: Option<&'a Shown>| m.filter(|m| m.is_video()).map(Sheet::Media);
    let layers = match (video(old), video(new)) {
        (Some(_), Some(new)) => [Some((new, 1.0)), bare.map(|_| (Sheet::Black, 1.0 - f))],
        (None, Some(new)) => [Some((new, 1.0)), still(old).or(bare).map(|s| (s, 1.0 - f))],
        (Some(old), None) => match still(new).or(bare) {
            Some(s) => [Some((old, 1.0)), Some((s, f))],
            None => [None, None],
        },
        (None, None) => match still(new) {
            Some(s) => [still(old).map(|o| (o, 1.0)), Some((s, f))],
            None => [still(old).map(|o| (o, 1.0 - f)), None],
        },
    };
    layers.into_iter().flatten().collect()
}

fn render_backdrop(theme: Option<&Theme>, motion: Motion, radius: Pixels, window: &mut Window, cx: &mut App) -> Div {
    match theme {
        Some(theme) => render_background(theme, motion, radius, window, cx),
        None => div().size_full().rounded(radius).bg(black()),
    }
}

/// The room sees this button: plain, whatever the operator's window looks like.
fn fill_button(cx: &App) -> ButtonCustomVariant {
    let [fill, text, hover, active] = match gpui_kit::component::ActiveTheme::theme(cx).is_dark() {
        true => [0xfafafa, 0x171717, 0xf5f5f5, 0xe5e5e5],
        false => [0x171717, 0xfafafa, 0x262626, 0x0a0a0a],
    }
    .map(|colour| rgb(colour).into());
    ButtonCustomVariant::new(cx).color(fill).foreground(text).hover_foreground(text).hover(hover).active(active)
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.draw(window, cx);
        match &self.by_hand {
            Some(by_hand) => by_hand.decorate(drawn, window, cx),
            None => drawn.into_any_element(),
        }
    }
}

type Then = Box<dyn FnOnce(&mut App)>;

/// The outputs that have yet to draw a change, by their feeds, and what waits for the last of them.
#[derive(Default)]
struct Undrawn {
    feeds: Vec<EntityId>,
    then: Option<Then>,
}

impl Global for Undrawn {}

/// Runs `then` when the outputs with these `feeds` have each presented a frame. One wait at a time: the last asked for.
pub fn once_drawn(feeds: Vec<EntityId>, then: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    cx.set_global(Undrawn { feeds, then: Some(Box::new(then)) });
}

fn drawn(feed: EntityId, cx: &mut App) {
    if !cx.try_global::<Undrawn>().is_some_and(|undrawn| undrawn.feeds.contains(&feed)) {
        return;
    }
    let undrawn = cx.global_mut::<Undrawn>();
    undrawn.feeds.retain(|&other| other != feed);
    if let Some(then) = undrawn.then.take_if(|_| undrawn.feeds.is_empty()) {
        // Runs after this frame is presented.
        cx.defer(then);
    }
}

impl OutputView {
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        drawn(self.feed, cx);
        let size = window.viewport_size();
        let fade = transition(&self.shown.theme);
        let message_t = self.prev_message.as_ref().map_or(1.0, |(_, start)| progress(*start, FADE));
        let black_level = self.black_level();
        let px = (f32::from(size.width) * window.scale_factor(), f32::from(size.height) * window.scale_factor());
        media::output_drawn(cx.entity_id(), px, cx);
        let changes = |view: &Self| [view.waiting.is_some(), view.prev_media.is_some(), view.prev_bg.is_some()];
        let before = changes(self);
        let (media_t, bg_t) = self.change_picture(Instant::now(), fade, |live| ready(live, px, window, cx));
        if changes(self) != before {
            self.keep_pictures(cx);
        }
        self.leaving.retain(|l| progress(l.start, l.length) < 1.0);
        let new = self.arrival(cx.reduce_motion());
        if new.t >= 1.0 {
            self.arriving = None;
        }
        if message_t >= 1.0 {
            self.prev_message = None;
        }

        let layer = |el: Div| el.absolute().inset_0();
        let video = |live: &Live| background_video(live).is_some();
        let new_media = self.media.as_deref();
        let sheets = match &self.prev_media {
            Some((old, _)) => {
                let bare = match () {
                    _ if self.clear => None,
                    _ if video(&self.under) => Some(Sheet::Black),
                    _ => Some(Sheet::Backdrop),
                };
                media_change(old.as_deref(), new_media, ease_in_out(media_t), bare)
            }
            None => new_media.map(|m| (Sheet::Media(m), 1.0)).into_iter().collect(),
        };
        let all_black = self.shown.black && self.black_fade.is_none();
        let media_video = matches!(sheets.first(), Some((Sheet::Media(m), _)) if m.is_video());
        let background = self.prev_media.is_some() || self.under.media.is_none();
        let video_behind = background && (video(&self.under) || self.prev_bg.as_ref().is_some_and(|(old, _)| video(old)));
        // How much of the video is to be seen under what fades over it.
        let bg_seen = match &self.prev_bg {
            Some(_) if video(&self.under) => ease_in_out(bg_t),
            Some(_) => 1.0 - ease_in_out(bg_t),
            None => 1.0,
        };
        let over = if media_video { &sheets[1..] } else { &sheets[..] };
        let seen = over.iter().map(|(_, opacity)| 1.0 - opacity).product::<f32>() * (1.0 - black_level);
        let seen = if media_video { seen } else { seen * bg_seen };
        // A clear window's video is a part of it like any other: under it would be what is behind the window.
        let under = !self.clear
            && crate::video::goes_under((!all_black && (media_video || video_behind)).then_some(seen), window, cx);
        let motion = if under { Motion::Under } else { Motion::Plane };
        let root = div().size_full().relative().overflow_hidden().when(!self.clear && !under, |d| d.bg(black()));
        // All black: nothing underneath shows, so none of it is built (and a ticker asks for no frames);
        // its videos play on undrawn, so they are where they should be when Black lifts. Anything under Black
        // must stay right without being drawn. `qa::frame` counts every draw, this return's too.
        if all_black {
            crate::qa::frame(false, cx);
            keep_videos(&self.shown, window, cx);
            return root.child(layer(div().bg(black())));
        }
        let animating = self.changing();
        if animating {
            window.request_animation_frame();
        }
        crate::qa::frame(animating, cx);

        // A video ignores opacity (GPUI's `surface`, or `video::video_plane`'s layer), so it goes underneath while
        // the old background fades out, and video to video dips through black.
        let mut root = match &self.prev_bg {
            // A clear look's background never changes (`Look::apply`), so it never fades either.
            _ if self.clear => root,
            // Painted, the background would cover it.
            _ if under && media_video => {
                keep_background(&self.under, window, cx);
                root
            }
            // Media at rest hides the background, fading or not; while it comes or goes, it shows.
            _ if self.prev_media.is_none() && under_media(&self.under, motion, window, cx) => root,
            None => root.child(layer(render_backdrop(backdrop(&self.under).as_deref(), motion, Pixels::ZERO, window, cx))),
            Some((old, _)) => {
                let new_bg = layer(render_backdrop(backdrop(&self.under).as_deref(), motion, Pixels::ZERO, window, cx));
                let fade = ease_in_out(bg_t);
                let old_bg = layer(render_backdrop(backdrop(old).as_deref(), motion, Pixels::ZERO, window, cx));
                if !video(&self.under) {
                    root.child(old_bg).child(new_bg.opacity(fade))
                } else if !video(old) {
                    root.child(new_bg).child(old_bg.opacity(1.0 - fade))
                } else {
                    root.child(new_bg).child(layer(div().bg(black())).opacity(1.0 - fade))
                }
            }
        };
        for (sheet, opacity) in sheets {
            let drawn = match sheet {
                Sheet::Media(m) => media::render(m, size, motion, Pixels::ZERO, window, cx),
                Sheet::Backdrop => {
                    let new = render_backdrop(backdrop(&self.under).as_deref(), Motion::Plane, Pixels::ZERO, window, cx);
                    match self.prev_bg.as_ref().filter(|(old, _)| !video(old)) {
                        Some((old, _)) => {
                            let old = layer(render_backdrop(backdrop(old).as_deref(), Motion::Plane, Pixels::ZERO, window, cx));
                            div().size_full().child(old).child(layer(new).opacity(ease_in_out(bg_t)))
                        }
                        None => new,
                    }
                }
                Sheet::Black => div().size_full().bg(black()),
            };
            root = root.child(layer(drawn).opacity(opacity));
        }
        let parts = self.parts.get_or_insert_with(|| Parts::new(cx));
        let part = |part: &Entity<Part>| layer(div().child(part.clone().cached(StyleRefinement::default().size_full())));
        // The overlay, message and captions never fade with the text: captions change word by word.
        root.child(part(&parts.text))
            .when(!self.shown.test_pattern, |d| {
                d.children(self.shown.layers.overlay.as_ref().map(|o| layer(layers::render_overlay(o, size))))
                    .child(part(&parts.message))
                    .child(part(&parts.captions))
            })
            .when(black_level > 0.0, |d| d.child(layer(div().bg(black())).opacity(black_level)))
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render(["output_text", "output_message", "output_captions"][self.kind as usize], cx);
        let (size, layer) = (window.viewport_size(), |el: Div| el.absolute().inset_0());
        let root = div().size_full().relative();
        let Some(view) = self.view.upgrade() else { return root };
        // `OutputView::draw` has just dropped what finished moving or fading.
        let this = view.read(cx);
        match self.kind {
            PartKind::Text => {
                if crate::qa::on() && !this.shown.text.is_empty() {
                    let (w, h) = (f32::from(size.width), f32::from(size.height));
                    crate::qa::text_size(fitted(&this.shown, (w, h), line_width(window)).size / h);
                }
                if this.arriving.is_some() || !this.leaving.is_empty() {
                    window.request_animation_frame();
                }
                let new = this.arrival(cx.reduce_motion());
                let at_rest = this.arriving.is_none() && this.leaving.is_empty();
                let cued = cx.try_global::<Cued>().filter(|_| at_rest);
                let cue = cued.and_then(|c| c.0.iter().find(|c| c.fits(this.feed, &this.shown)));
                let video = cued.and_then(|c| c.0.iter().find_map(|c| c.video(this.feed, &this.shown)));
                let root = root.children(cue.map(|c| layer(render_text_at(&c.next, size, window, Moment::REST)).opacity(0.)))
                    .children(this.leaving.iter().map(|l| {
                        let moment = Moment { gone: progress(l.start, l.length), ..l.moment };
                        layer(render_text_at(&l.live, size, window, moment))
                    }))
                    .child(layer(render_text_at(&this.shown, size, window, new)));
                if let Some(video) = video {
                    media::ready(&video, (0.0, 0.0), window, cx);
                }
                root
            }
            PartKind::Message => {
                let t = this.prev_message.as_ref().map_or(1.0, |(_, start)| progress(*start, FADE));
                if t < 1.0 {
                    window.request_animation_frame();
                }
                let (fade, old) = (ease_in_out(t), this.prev_message.as_ref().and_then(|(old, _)| old.as_ref()));
                let new = this.shown.layers.message.as_ref();
                root.children(old.map(|m| layer(layers::render_message(m, size, Duration::ZERO, Pixels::ZERO, window, cx)).opacity(1.0 - fade)))
                    .children(new.map(|m| layer(layers::render_message(m, size, Duration::ZERO, Pixels::ZERO, window, cx)).opacity(fade)))
            }
            PartKind::Captions => {
                let l = &this.shown.layers;
                let captions = l.captions.as_ref();
                root.children(captions.map(|c| layer(layers::render_captions(c, l.message.as_deref(), size, window, cx))))
            }
        }
    }
}

/// Where the app can't place windows (`platform::places_windows` false: GNOME, X11), a projection window opens as an
/// ordinary window the operator drags onto its display and fills. Shared by the outputs and the stage display.
pub struct ByHand {
    /// The display it is meant for ("Display 2 · 1280×720"), if the app knows one that isn't the
    /// operator's own.
    to: Option<SharedString>,
    operator: AnyWindowHandle,
    focus: FocusHandle,
}

impl ByHand {
    /// `changed` runs (deferred) whenever the window fills its screen or leaves it.
    pub fn new<V: 'static>(
        to: Option<SharedString>,
        operator: AnyWindowHandle,
        changed: impl Fn(&mut App) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut filled = window.is_fullscreen();
        cx.observe_window_bounds(window, move |_, window, cx| {
            if window.is_fullscreen() != filled {
                filled = window.is_fullscreen();
                cx.defer(changed.clone());
                cx.notify();
            }
        })
        .detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        Self { to, operator, focus }
    }

    pub fn decorate(&self, drawn: Div, window: &Window, cx: &App) -> AnyElement {
        let operator = self.operator;
        let toggle = move |window: &mut Window, cx: &mut App| {
            let filling = !window.is_fullscreen();
            window.toggle_fullscreen();
            // Back to the operator's window, so its keys work and the hint never shows on the projector.
            if filling {
                _ = operator.update(cx, |_, window, _| window.activate_window());
            }
        };
        let key = crate::operator::key_label;
        let filled = window.is_fullscreen();
        let bar = (!filled).then(|| {
            let text = match &self.to {
                Some(display) => t!(
                    "Drag this window by this bar onto %{display}, then click Fill screen (or double-click, or \
                     %{key}).",
                    display = display,
                    key = key("f11")
                ),
                None => t!(
                    "Drag this window by this bar onto the projector, then click Fill screen (or double-click, or \
                     %{key}).",
                    key = key("f11")
                ),
            };
            gpui_kit::component::h_flex()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .gap_3()
                .px_3()
                .py_2()
                .bg(gpui_kit::hsla(0., 0., 0.08, 0.9))
                .text_color(white())
                .text_sm()
                .child(
                    div()
                        .id("move")
                        .flex_1()
                        .min_w_0()
                        .cursor_move()
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_move();
                        })
                        .child(text),
                )
                .child(
                    gpui_kit::component::button::Button::new("fill")
                        .small()
                        .rounded(px(20.))
                        .custom(fill_button(cx))
                        .label(t!("Fill screen"))
                        .on_click(move |_, window, cx| toggle(window, cx)),
                )
        });
        let hint = (filled && window.is_window_active()).then(|| {
            let text = t!("%{esc}, %{key} or a double-click: back to a window", esc = key("escape"), key = key("f11"));
            div()
                .absolute()
                .bottom_4()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(gpui_kit::hsla(0., 0., 0.08, 0.9))
                        .text_color(white())
                        .text_sm()
                        .child(text),
                )
        });
        div()
            .id("placed-by-hand")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .on_key_down(move |e: &KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                "f11" => toggle(window, cx),
                "escape" if window.is_fullscreen() => toggle(window, cx),
                _ => {}
            })
            .on_click(move |e, window, cx| {
                if e.click_count() == 2 {
                    toggle(window, cx);
                }
            })
            .child(drawn)
            .children(bar)
            .children(hint)
            .into_any_element()
    }
}

const LINE_HEIGHT: f32 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Full,
    /// An output's. This one, the preview and NEXT have videos on the OS's own layer where there is one
    /// (`video::video_plane`).
    Plane,
    /// An output's whose video goes under all it paints (`video::goes_under`): nothing is painted under the video.
    Under,
    Preview,
    /// Stills, but a media video's own take, cued paused on its first frame so Go starts it at once, is drawn as it is.
    Next,
    /// Stills; no player is opened.
    Still,
}

/// About 15 fps, as Windows and Linux redraw small copies.
const PREVIEW_EVERY: Duration = Duration::from_millis(66);

impl Motion {
    fn plays(self) -> bool {
        matches!(self, Motion::Full | Motion::Plane | Motion::Under | Motion::Preview)
    }

    pub fn every(self) -> Duration {
        if self == Motion::Preview { PREVIEW_EVERY } else { Duration::ZERO }
    }

    pub fn still(self, take: u64) -> bool {
        self == Motion::Still || (self == Motion::Next && take == 0)
    }
}

/// Everything is a proportion of `size`, so the operator's small previews look exactly like the output. GPUI clips to
/// rectangles only, so each layer that reaches a corner is drawn round.
pub fn render_rounded(live: &Live, size: Size<Pixels>, motion: Motion, radius: Pixels, window: &mut Window, cx: &mut App) -> Div {
    let slide = div().size_full().relative().overflow_hidden();
    // Only black is built, and its videos play on, as on the output.
    if live.black {
        if motion.plays() {
            keep_videos(live, window, cx);
        }
        return slide.child(div().absolute().inset_0().rounded(radius).bg(black()));
    }
    slide
        .when(!under_media(live, motion, window, cx), |d| {
            d.child(render_backdrop(backdrop(live).as_deref(), motion, radius, window, cx).absolute().inset_0())
        })
        .children(live.media.as_ref().map(|m| media::render(m, size, motion, radius, window, cx).absolute().inset_0()))
        .child(render_text(live, size, window).absolute().inset_0())
        .when(!live.test_pattern, |d| {
            let overlay = live.layers.overlay.as_ref().map(|o| layers::render_overlay(o, size));
            let message = live.layers.message.as_ref().map(|m| layers::render_message(m, size, motion.every(), radius, window, cx));
            let captions = live.layers.captions.as_ref().map(|c| {
                layers::render_captions(c, live.layers.message.as_deref(), size, window, cx)
            });
            d.children(overlay.into_iter().chain(message).chain(captions).map(|l| l.absolute().inset_0()))
        })
}

/// Whether a video plays in it, which `render_rounded` draws square.
pub fn plays_video(live: &Live, motion: Motion) -> bool {
    let background = matches!(backdrop(live), Some(theme) if matches!(theme.background, Background::Video(_)));
    let take = match &live.media {
        Some(shown) => shown.video().map(|(_, take, _)| take),
        None => background.then_some(0),
    };
    !live.black && take.is_some_and(|take| !motion.still(take))
}

/// The theme editor's Preview: `new`'s text coming in over `old`'s, `t` of the way (not eased).
pub fn render_transition(old: &Live, new: &Live, t: f32, size: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
    let style = motion(new.theme.transition_style, cx.reduce_motion());
    let held = holds(old, new);
    let [caption, footer] = held.map(|held| f32::from(!held));
    let leaving = Moment { out: style, gone: t, caption, footer, ..Moment::REST };
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .child(render_backdrop(backdrop(new).as_deref(), Motion::Full, Pixels::ZERO, window, cx).absolute().inset_0())
        .child(render_text_at(old, size, window, leaving).absolute().inset_0())
        .child(render_text_at(new, size, window, Moment::arriving(style, t, held.map(f32::from))).absolute().inset_0())
}

pub fn render_background(theme: &Theme, motion: Motion, radius: Pixels, window: &mut Window, cx: &mut App) -> Div {
    let base = div().size_full().relative().overflow_hidden().rounded(radius);
    let media = match &theme.background {
        Background::Color(color) => return base.bg(Hsla::from(rgb(*color))),
        Background::Image(path) => media::picture_file(path.clone(), ObjectFit::Cover, radius),
        Background::Video(path) if motion.still(0) => media::poster(path, ObjectFit::Cover, radius, window, cx),
        Background::Video(path) if motion == Motion::Full => crate::video::video_layer(path, window, cx),
        Background::Video(path) => crate::video::video_plane(path, 0, true, ObjectFit::Cover, motion.every(), window, cx),
    };
    let bare = motion == Motion::Under && matches!(theme.background, Background::Video(_));
    base.when(!bare, |d| d.bg(black()))
        .child(div().absolute().inset_0().child(media))
        .when(theme.dim > 0.0, |d| d.child(div().absolute().inset_0().rounded(radius).bg(black().opacity(theme.dim.min(1.0)))))
}

pub fn render_text(live: &Live, size: Size<Pixels>, window: &mut Window) -> Div {
    render_text_at(live, size, window, Moment::REST)
}

/// The caption, footer and test pattern only fade, whatever the style.
fn render_text_at(live: &Live, size: Size<Pixels>, window: &mut Window, moment: Moment) -> Div {
    if live.test_pattern {
        return render_test_pattern(size).opacity(moment.fade());
    }
    let t = &*live.theme;
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let Room { margin_x, margin_y, bottom, caption_size, caption_h } = room(live, w, h);
    let font = slide_font(t);
    let Fit { size: text_size, text, .. } = fitted(live, (w, h), line_width(window));
    let color = Hsla::from(rgb(t.text_color));
    let shown = !live.text.is_empty();
    let has_caption = shown && !live.caption.is_empty();
    let caption = || {
        let (align, opacity) = (t.caption_align.unwrap_or(t.align), moment.caption * moment.left());
        with_effects(live.caption.clone(), caption_size, t, align, h, rgb(t.caption_color).into(), opacity)
            .text_size(px(caption_size))
            .line_height(relative(LINE_HEIGHT))
            .opacity(opacity)
    };
    // A caption pinned to the top or bottom takes its room from the text box.
    let (text_top, text_bottom) = match t.caption_position {
        CaptionPosition::Top if has_caption => (margin_y + caption_h, bottom),
        CaptionPosition::Bottom if has_caption => (margin_y, bottom + caption_h),
        _ => (margin_y, bottom),
    };

    div()
        .size_full()
        .relative()
        .font_family(font.family.clone())
        .font_weight(font.weight)
        .when(t.italic, |d| d.italic())
        .child(
            div()
                .absolute()
                .top(px(text_top))
                .bottom(px(text_bottom))
                .left(px(margin_x))
                .right(px(margin_x))
                .flex()
                .flex_col()
                .map(|d| match t.position {
                    VAlign::Top => d.justify_start(),
                    VAlign::Middle => d.justify_center(),
                    VAlign::Bottom => d.justify_end(),
                })
                .when(has_caption && t.caption_position == CaptionPosition::AboveText, |d| {
                    d.child(caption().mb(px(caption_size * 0.6)))
                })
                .when(shown, |d| {
                    let area = (w - 2.0 * margin_x, h);
                    d.child(slide_text(text.clone(), text_size, t, area, color, moment, window))
                })
                .when(has_caption && t.caption_position == CaptionPosition::BelowText, |d| {
                    d.child(caption().mt(px(caption_size * 0.6)))
                }),
        )
        .when(has_caption && matches!(t.caption_position, CaptionPosition::Top | CaptionPosition::Bottom), |d| {
            let pinned = div().absolute().left(px(margin_x)).right(px(margin_x));
            d.child(match t.caption_position {
                CaptionPosition::Top => pinned.top(px(margin_y)),
                _ => pinned.bottom(px(bottom)),
            }
            .child(caption()))
        })
        .when(shown && !live.footer.is_empty(), |d| {
            let (footer_size, opacity) = (h * 0.027, moment.footer * moment.left());
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(margin_x))
                    .right(px(margin_x))
                    .h(px(bottom))
                    .flex()
                    .items_center()
                    .opacity(opacity)
                    .child(
                        with_effects(live.footer.clone(), footer_size, t, HAlign::Center, h, color.opacity(0.8), opacity)
                            .text_size(px(footer_size))
                            .line_height(relative(LINE_HEIGHT)),
                    ),
            )
        })
}

pub fn line_width(window: &Window) -> impl Fn(&str, &Font, f32) -> f32 {
    |line, font, at| {
        let (font, color) = (font.clone(), white());
        let run = TextRun { len: line.len(), font, color, background_color: None, underline: None, strikethrough: None };
        f32::from(window.text_system().shape_line(line.to_string().into(), px(at), &[run], None).width)
    }
}

/// Text smaller than this share of the screen's height (43 px of 1080) is hard to read from the back of a room.
const SMALL: f32 = 0.04;

/// Whether `live`'s own text (not its `group`'s) is so long that it is drawn small on a screen of this `aspect`. Small
/// because the theme says so is not.
pub fn too_small(live: &Live, aspect: f32, window: &Window) -> bool {
    let alone = Live { group: Arc::from([]), ..live.clone() };
    !live.text.is_empty() && fitted(&alone, (1080. * aspect, 1080.), line_width(window)).small(&live.theme)
}

/// In px.
struct Room {
    margin_x: f32,
    margin_y: f32,
    bottom: f32,
    caption_size: f32,
    caption_h: f32,
}

fn room(live: &Live, w: f32, h: f32) -> Room {
    let t = &live.theme;
    let (margin_x, margin_y) = (w * t.margin_x / 100., h * t.margin_y / 100.);
    let bottom = if footer_room(live) { margin_y.max(h * 0.10) } else { margin_y };
    let caption_size = h * t.caption_size / 100.;
    let caption_h = if live.caption.is_empty() { 0.0 } else { caption_size * (LINE_HEIGHT + 0.6) };
    Room { margin_x, margin_y, bottom, caption_size, caption_h }
}

/// `text` as drawn: in the theme's case, each line that wraps cut into rows (`balanced`).
#[derive(Clone, Debug, PartialEq)]
struct Fit {
    size: f32,
    text: SharedString,
    /// The size as a share of the screen's height, before `fit_text` shrinks it for a small screen's wider letters.
    share: f32,
}

impl Fit {
    fn small(&self, t: &Theme) -> bool {
        self.share < SMALL.min(t.max_text_size / 100. * 0.999)
    }
}

/// Remembered app-wide: every window draws on the main thread and the fit depends only on `FitKey`.
fn fitted(live: &Live, (w, h): (f32, f32), width: impl Fn(&str, &Font, f32) -> f32) -> Fit {
    let key = FitKey {
        text: live.text.clone(),
        group: live.group.clone(),
        theme: live.theme.clone(),
        prose: live.prose,
        rows: live.rows,
        whole_words: live.whole_words,
        footer_room: footer_room(live),
        caption: !live.caption.is_empty(),
        size: (w.to_bits(), h.to_bits()),
    };
    if let Some(fit) = FITS.with_borrow(|fits| fits.get(&key).cloned()) {
        return fit;
    }
    let fit = fit_text(live, (w, h), width);
    FITS.with_borrow_mut(|fits| {
        // A theme edit makes a new key at every slider step: forget them all now and then.
        if fits.len() >= FITS_KEPT {
            fits.clear();
        }
        fits.insert(key, fit.clone());
    });
    fit
}

thread_local! {
    static FITS: std::cell::RefCell<std::collections::HashMap<FitKey, Fit>> = Default::default();
}
const FITS_KEPT: usize = 256;

/// All `fit_text` reads, so a new input of `fit_text` belongs here too: the slide and its group, the whole theme
/// (fonts, sizes, margins, outline, case), whether a caption and a footer take room, prose, the most rows, whole words,
/// and the screen size.
#[derive(PartialEq)]
struct FitKey {
    text: SharedString,
    group: Arc<[SharedString]>,
    theme: Arc<Theme>,
    prose: bool,
    rows: u8,
    whole_words: bool,
    footer_room: bool,
    caption: bool,
    size: (u32, u32),
}

// A theme holding NaN never equals itself: its slides just miss and are fitted again.
impl Eq for FitKey {}

impl std::hash::Hash for FitKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (&self.text, self.group.len(), self.theme.id, self.size).hash(state);
    }
}

/// The largest size that fits (with `one_size`, every slide of the group), shrunk by how much wider the shown slide
/// sets there than at 100 px; long lines break where their widths at 100 px say, so the output and every preview
/// break alike.
fn fit_text(live: &Live, (w, h): (f32, f32), width: impl Fn(&str, &Font, f32) -> f32) -> Fit {
    let t = &*live.theme;
    let Room { margin_x, margin_y, bottom, caption_h, .. } = room(live, w, h);
    let max = h * t.max_text_size / 100.;
    // Outline copies stick out this many ems on every side.
    let outline = t.outline.map_or(0.0, |o| o.width.max(0.0) / 100.);
    // 4% slack under the box width absorbs shaping/rounding differences.
    let text_w = w - 2.0 * margin_x;
    let box_w = text_w * 0.96;
    let box_h = h - margin_y - bottom - caption_h - 2.0 * outline * max;
    let fonts = [slide_font(t), secondary_font(t)];
    let ratios = |text: &str, at: f32| line_ratios(text, t, &fonts, at, &width);
    let pieces = |line: &str| {
        let (mark, body) = marked(line);
        let (font, scale) = if mark.is_empty() { (&fonts[0], 1.0) } else { (&fonts[1], secondary_scale(t)) };
        Pieces::of(body, |text| width(text, font, 100.) / 100. * scale)
    };
    let long = if live.prose { LongLines::Big } else { t.long_lines };
    let fit = |text: &str, ratios: &[(f32, f32)]| {
        let lines: Vec<_> = ratios.iter().map(|(r, scale)| (r + 2.0 * outline * scale, *scale)).collect();
        let mut measured = None;
        let within = |size: f32| {
            (live.rows == 0 && !live.whole_words) || {
                let lines = measured.get_or_insert_with(|| text.lines().map(|l| (l.starts_with(SECONDARY), pieces(l))).collect::<Vec<_>>());
                let rows = |second: bool| lines.iter().filter(|l| l.0 == second).map(|l| l.1.rows(text_w / size)).sum::<Option<usize>>();
                let (Some(first), Some(second)) = (rows(false), rows(true)) else { return false };
                let height = (first as f32 + second as f32 * secondary_scale(t)) * size * t.line_spacing.max(0.5);
                (live.rows == 0 || first.max(second) <= live.rows.into()) && (!live.whole_words || height <= box_h)
            }
        };
        fit_font(&lines, box_w, box_h, max, t.line_spacing.max(0.5), long, within)
    };
    let mut text = cased(&live.text, t);
    let mut shown = ratios(&text, 100.);
    let group: &[SharedString] = if t.one_size { &live.group } else { &[] };
    let group = group.iter().map(|text| cased(text, t)).map(|text| fit(&text, &ratios(&text, 100.)));
    let mut size = group.fold(fit(&text, &shown), f32::min);
    if shown.iter().any(|(ems, _)| ems * size > text_w) {
        let mut rows = String::new();
        for (line, (ems, _)) in text.lines().zip(&shown) {
            let (mark, body) = marked(line);
            let cut = if ems * size > text_w { pieces(line).balanced(body, text_w / size) } else { None };
            for row in cut.unwrap_or_else(|| vec![body]) {
                rows.extend([mark, row, "\n"]);
            }
        }
        rows.pop();
        text = rows.into();
        shown = ratios(&text, 100.);
    }
    // Where a line or its only cut has a row fuller than `FULL`, up to 1.5% smaller makes room for it.
    if let Some(ems) = shown.iter().map(|l| l.0).filter(|ems| *ems * size <= text_w).reduce(f32::max) {
        size = size.min(text_w * FULL / ems);
    }
    // The system font sets small sizes wider (about 19% at 6 px): shrink by that so the text
    // takes the same share of the box as at 100 px, and wraps alike in the output and every preview.
    let widest = |ratios: &[(f32, f32)]| ratios.iter().map(|l| l.0).fold(0., f32::max);
    let shrunk = |at: f32| size / (widest(&ratios(&text, at)) / widest(&shown)).max(1.0);
    let mut small = shrunk(size);
    // And the smaller size sets them wider yet: measured again there, or a full row would wrap in a preview.
    if small < size * 0.99 {
        small = shrunk(small);
    }
    Fit { size: on_grid(small, f32::floor), text, share: size / h }
}

fn on_grid(size: f32, round: fn(f32) -> f32) -> f32 {
    if size <= 0.0 {
        return size;
    }
    let step = SIZE_STEP.ln();
    // The slack keeps a size already on the grid from flooring to the one below.
    (round(size.ln() / step + 0.01) * step).exp()
}

fn marked(line: &str) -> (&str, &str) {
    line.split_at(if line.starts_with(SECONDARY) { SECONDARY.len_utf8() } else { 0 })
}

/// The widest a cut row may be, as a share of the text box: a fuller one GPUI may wrap again, as it shapes the text
/// a little wider at some sizes.
const FULL: f32 = 0.985;

struct Pieces {
    /// Each piece's left edge on one long line, its width without the spaces after it, and its first byte.
    at: Vec<(f32, f32, usize)>,
    end: f32,
}

impl Pieces {
    fn of(line: &str, width: impl Fn(&str) -> f32) -> Pieces {
        let (space, mut pieces, mut start) = (width(" "), Pieces { at: vec![], end: 0.0 }, 0);
        for piece in layers::pieces(line) {
            let word = piece.trim_end_matches(' ');
            let w = width(word);
            pieces.at.push((pieces.end, w, start));
            pieces.end += w + space * (piece.len() - word.len()) as f32;
            start += piece.len();
        }
        pieces
    }

    /// As GPUI fills rows. None: a word is wider than a row, so it breaks within one.
    fn rows(&self, max: f32) -> Option<usize> {
        let (mut rows, mut first) = (1, 0);
        for (i, &(_, w, _)) in self.at.iter().enumerate() {
            if w > max {
                return None;
            }
            // It counts the spaces after a word as part of its row.
            let right = self.at.get(i + 1).map_or(self.end, |next| next.0);
            if i > first && right - self.at[first].0 > max {
                (rows, first) = (rows + 1, i);
            }
        }
        Some(rows)
    }

    /// Cut into as many rows as GPUI would take but about equally long, none of a single word where another break
    /// avoids it. None = leave it to GPUI: it fits, or holds a word wider than a row.
    fn balanced<'a>(&self, line: &'a str, max: f32) -> Option<Vec<&'a str>> {
        let rows = self.rows(max).filter(|rows| *rows > 1)?;
        let count = self.at.len();
        // `best[k][j]`: the least cost of the first `j` pieces in `k` rows, and where the last of them starts. Squares
        // make rows alike; a row fuller than `FULL` costs more than all rows together, and a lone word more than that.
        let mut best = vec![vec![(f32::INFINITY, 0); count + 1]; rows + 1];
        best[0][0].0 = 0.0;
        for k in 1..=rows {
            for j in k..=count {
                let right = self.at[j - 1].0 + self.at[j - 1].1;
                for i in (k - 1..j).rev() {
                    let filled = (right - self.at[i].0) / max;
                    if filled > 1.0 {
                        break;
                    }
                    let all = rows as f32 + 1.0;
                    let full = if filled > FULL { all } else { 0.0 };
                    let lone = if j - i == 1 { all * all } else { 0.0 };
                    let cost = best[k - 1][i].0 + filled * filled + full + lone;
                    if cost < best[k][j].0 {
                        best[k][j] = (cost, i);
                    }
                }
            }
        }
        if best[rows][count].0.is_infinite() {
            return None;
        }
        let (mut cut, mut to, mut end) = (vec![], count, line.len());
        for k in (1..=rows).rev() {
            to = best[k][to].1;
            cut.push(line[self.at[to].2..end].trim_end_matches(' '));
            end = self.at[to].2;
        }
        cut.reverse();
        Some(cut)
    }
}

pub fn slide_font(t: &Theme) -> Font {
    let family = t.font_family.trim();
    let family = if family.is_empty() { ".SystemUIFont" } else { family };
    Font {
        weight: if t.bold { FontWeight::BOLD } else { FontWeight::NORMAL },
        style: if t.italic { FontStyle::Italic } else { FontStyle::Normal },
        ..font(SharedString::from(family.to_string()))
    }
}

fn secondary_font(t: &Theme) -> Font {
    Font { style: if t.italic || t.secondary_italic { FontStyle::Italic } else { FontStyle::Normal }, ..slide_font(t) }
}

fn secondary_scale(t: &Theme) -> f32 {
    (t.secondary_size / 100.).max(0.1)
}

fn slide_text(
    text: SharedString,
    size: f32,
    t: &Theme,
    (width, h): (f32, f32),
    color: Hsla,
    moment: Moment,
    window: &Window,
) -> Div {
    let line_spacing = relative(t.line_spacing.max(0.5));
    let posed = |d: Div, p: Pose| d.relative().top(px(p.rise * h)).opacity(p.opacity);
    let whole = moment.pose(0, 1);
    let by_line = moment.by_line();
    let (second, second_color) = (on_grid(size * secondary_scale(t), f32::floor), t.secondary_color.map_or(color, |c| rgb(c).into()));
    if whole.scale != 1.0 && !by_line {
        // GPUI can't scale glyphs, so Zoom draws a size on its grid. Each line keeps its place at
        // rest, wrapped where it wraps at rest, in a box of the rest height: no re-wrapping, no wobble.
        let at = |is_second: bool| if is_second { second } else { size };
        let rest = |is_second: bool| f32::from(window.pixel_snap(px(at(is_second) * t.line_spacing.max(0.5))));
        let rows: Vec<(SharedString, bool)> = text
            .lines()
            .flat_map(|line| {
                let (body, is_second) = line.strip_prefix(SECONDARY).map_or((line, false), |rest| (rest, true));
                let font = if is_second { secondary_font(t) } else { slide_font(t) };
                wrapped(body, &font, at(is_second), width, window).into_iter().map(move |piece| (piece, is_second))
            })
            .collect();
        let height: f32 = rows.iter().map(|row| rest(row.1)).sum();
        let scale = whole.scale;
        let block = div().w_full().h(px(height)).flex().flex_col().justify_center().items_center();
        return posed(
            block.children(rows.into_iter().map(|(piece, is_second)| {
                let (size, color) = (on_grid(at(is_second) * scale, f32::round), if is_second { second_color } else { color });
                let line = with_effects(piece, size, t, t.align, h, color, whole.opacity).text_size(px(size));
                let line = line.line_height(line_spacing).when(is_second && t.secondary_italic, |d| d.italic());
                div().flex_none().w(relative(scale)).h(px(rest(is_second) * scale)).whitespace_nowrap().child(line)
            })),
            whole,
        );
    }
    if !text.contains(SECONDARY) && !by_line {
        let block = with_effects(text, size, t, t.align, h, color, whole.opacity);
        return posed(block.text_size(px(size)).line_height(line_spacing), whole);
    }
    let lines = text.lines().count();
    let block = div().w_full().flex().flex_col().children(text.lines().enumerate().map(|(i, line)| {
        // A block of its own needs a character to keep an empty line's height.
        let line = if line.is_empty() { " " } else { line };
        let pose = if by_line { moment.pose(i, lines) } else { whole };
        let d = match line.strip_prefix(SECONDARY) {
            Some(rest) => with_effects(rest.to_string().into(), second, t, t.align, h, second_color, pose.opacity)
                .text_size(px(second))
                .line_height(line_spacing)
                .when(t.secondary_italic, |d| d.italic()),
            None => with_effects(line.to_string().into(), size, t, t.align, h, color, pose.opacity)
                .text_size(px(size))
                .line_height(line_spacing),
        };
        if by_line { posed(d, pose) } else { d }
    }));
    if by_line { block } else { posed(block, whole) }
}

/// Each piece keeps the space before the break, as GPUI measures it, so it aligns as it does wrapped.
fn wrapped(line: &str, font: &Font, size: f32, width: f32, window: &Window) -> Vec<SharedString> {
    if line.is_empty() {
        // A row of its own needs a character to keep an empty line's height.
        return vec![" ".into()];
    }
    let (font, color) = (font.clone(), white());
    let run = TextRun { len: line.len(), font, color, background_color: None, underline: None, strikethrough: None };
    let shaped = window.text_system().shape_text(line.to_string().into(), px(size), &[run], Some(px(width)), None);
    let breaks: Vec<usize> = shaped.ok().and_then(|lines| lines.into_iter().next()).map_or(vec![], |l| {
        l.wrap_boundaries().iter().map(|b| l.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index).collect()
    });
    let starts = std::iter::once(0).chain(breaks.iter().copied());
    starts.zip(breaks.iter().copied().chain([line.len()])).map(|(from, to)| line[from..to].to_string().into()).collect()
}

fn cased(text: &SharedString, t: &Theme) -> SharedString {
    if t.uppercase { text.to_uppercase().into() } else { text.clone() }
}

/// GPUI has neither text-shadow nor text-stroke; the copies share the width and font, so they wrap identically.
/// `opacity`: what the elements around it fade it to (`effect_copies`).
fn with_effects(text: SharedString, size: f32, t: &Theme, align: HAlign, h: f32, color: Hsla, opacity: f32) -> Div {
    let aligned = div().relative().w_full().text_color(color);
    let aligned = match align {
        HAlign::Left => aligned.text_left(),
        HAlign::Center => aligned.text_center(),
        HAlign::Right => aligned.text_right(),
    };
    aligned
        .children(effect_copies(t, size, h, opacity).into_iter().map(|(dx, dy, c)| {
            div().absolute().top(px(dy)).left(px(dx)).w_full().text_color(c).child(text.clone())
        }))
        .child(text)
}

/// (x, y) offset in px and colour of each copy: the shadow first, then the outline.
fn effect_copies(t: &Theme, size: f32, h: f32, opacity: f32) -> Vec<(f32, f32, Hsla)> {
    let mut copies = vec![];
    if opacity <= 0.0 {
        return copies;
    }
    if let Some(s) = t.shadow {
        let (offset, blur) = (h * s.offset / 100., h * s.blur / 100.);
        let color = Hsla::from(rgb(s.color));
        let alpha = s.opacity.clamp(0.0, 1.0);
        if blur <= 0.0 {
            copies.push((offset, offset, color.opacity(faded_copy(alpha, 1, opacity))));
        } else {
            // Five faint copies spread over the blur: as dark as one where they all overlap,
            // fainter towards the edge.
            let each = faded_copy(1.0 - (1.0 - alpha).powf(0.2), 5, opacity);
            for (dx, dy) in [(0., 0.), (-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                copies.push((offset + dx * blur / 2., offset + dy * blur / 2., color.opacity(each)));
            }
        }
    }
    if let Some(o) = t.outline {
        let (r, color) = (size * o.width.max(0.0) / 100., Hsla::from(rgb(o.color)));
        // Eight copies around the glyphs: cheap, and solid at the widths people use.
        let color = color.opacity(faded_copy(1.0, 8, opacity));
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            copies.push((r * a.cos(), r * a.sin(), color));
        }
    }
    copies
}

/// The colour alpha for each of `n` stacked copies of alpha `a` under text faded to `p`, which GPUI
/// then multiplies into every copy on its own, so the stack would show through half-faded text far
/// darker than at rest. Instead, where all overlap the stack covers its rest strength times `p²`
/// (a little behind the text, never ahead), and a copy never drops below `a·p⁸`, so a lone copy,
/// an outline's outer edge, catches up smoothly instead of popping back at the end. Exact at rest.
fn faded_copy(a: f32, n: i32, p: f32) -> f32 {
    if p >= 1.0 {
        return a;
    }
    let stack = 1.0 - (1.0 - a).powi(n);
    let each = 1.0 - (1.0 - stack * p * p).powf(1.0 / n as f32);
    each.max(a * p.powi(8)) / p
}

/// Each line's width in ems of the slide text and height in slide-text lines, a second-language line in its own font
/// and size.
fn line_ratios(text: &str, t: &Theme, fonts: &[Font; 2], at: f32, width: impl Fn(&str, &Font, f32) -> f32) -> Vec<(f32, f32)> {
    text.lines()
        .map(|line| {
            let (line, font, scale) = match line.strip_prefix(SECONDARY) {
                Some(rest) => (rest, &fonts[1], secondary_scale(t)),
                None => (line, &fonts[0], 1.0),
            };
            (width(line, font, at) / at * scale, scale)
        })
        .collect()
}

/// Px, at most `max`. Keeps each line unwrapped down to the size `long` says, else lets long lines wrap; `Big` takes
/// whichever is bigger, so a short verse never sets smaller than a longer one. `within`: whether lines wrapped at a
/// size keep to `Live.rows`.
fn fit_font(
    lines: &[(f32, f32)],
    w: f32,
    h: f32,
    max: f32,
    line_height: f32,
    long: LongLines,
    mut within: impl FnMut(f32) -> bool,
) -> f32 {
    let n = if lines.is_empty() { 1.0 } else { lines.iter().map(|l| l.1).sum() };
    let widest = lines.iter().map(|l| l.0).fold(0.0, f32::max);
    let unwrapped = max.min(h / (n * line_height)).min(if widest > 0.0 { w / widest } else { f32::MAX });
    let least = match long {
        LongLines::OneRow => h / 21.0,
        LongLines::Automatic => h / 14.0,
        LongLines::Big => max,
    };
    if unwrapped >= max.min(least) {
        return unwrapped;
    }
    // Wrapping breaks at words, so leave 10% slack on the width. The least size is a share of the
    // largest, so a thumbnail stops where the output does.
    let mut size = max;
    while size > max * 0.05 {
        let rows: f32 = lines.iter().map(|(r, height)| (r * size / (w * 0.9)).ceil().max(1.0) * height).sum();
        if rows * size * line_height <= h && within(size) {
            break;
        }
        size *= 0.95;
    }
    size.max(unwrapped)
}

pub fn render_test_pattern(size: Size<Pixels>) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let line = (h / 540.).max(1.);
    let grey = |l: f32| Hsla { h: 0., s: 0., l, a: 1. };
    let rect = |x: f32, y: f32, bw: f32, bh: f32| div().absolute().left(px(x)).top(px(y)).w(px(bw)).h(px(bh));
    let outline = |x: f32, y: f32, bw: f32, bh: f32, color: Hsla| rect(x, y, bw, bh).border(px(line)).border_color(color);
    let circle = |cx: f32, cy: f32, r: f32| outline(cx - r, cy - r, 2. * r, 2. * r, white()).rounded_full();
    let cell = w / 16.;
    let (half_cols, half_rows) = (8, (h / cell / 2.).ceil() as i32);
    let columns = (-half_cols..=half_cols).map(|k| rect(w / 2. + k as f32 * cell - line / 2., 0., line, h));
    let rows = (-half_rows..=half_rows).map(|k| rect(0., h / 2. + k as f32 * cell - line / 2., w, line));
    let grid = columns.chain(rows).map(|d| d.bg(grey(0.35)));
    let r = h * 0.11;
    let corners = [(r * 1.5, r * 1.5), (w - r * 1.5, r * 1.5), (r * 1.5, h - r * 1.5), (w - r * 1.5, h - r * 1.5)];
    let band = |y: f32, bh: f32, colors: Vec<Hsla>| {
        let bw = w * 0.6 / colors.len() as f32;
        colors.into_iter().enumerate().map(move |(i, c)| rect(w * 0.2 + i as f32 * bw, y, bw + 0.5, bh).bg(c))
    };
    let bars = [0xffffff, 0xffff00, 0x00ffff, 0x00ff00, 0xff00ff, 0xff0000, 0x0000ff].map(|c| Hsla::from(rgb(c)));
    let steps = (0..=10).map(|i| grey(i as f32 / 10.)).collect();
    let safe = |share: f32, color: Hsla| {
        let (mx, my) = (w * (1. - share) / 2., h * (1. - share) / 2.);
        outline(mx, my, w - 2. * mx, h - 2. * my, color)
    };
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .bg(black())
        .children(grid)
        .child(circle(w / 2., h / 2., h * 0.45))
        .children(corners.map(|(x, y)| circle(x, y, r)))
        .children(band(h * 0.30, h * 0.18, bars.to_vec()))
        .children(band(h * 0.52, h * 0.12, steps))
        .child(rect(w / 2. - line / 2., h * 0.25, line, h * 0.5).bg(white()))
        .child(rect(w * 0.35, h / 2. - line / 2., w * 0.3, line).bg(white()))
        .child(safe(0.93, Hsla::from(rgb(0xef4444))))
        .child(safe(0.90, Hsla::from(rgb(0xfacc15))))
}

#[cfg(test)]
mod tests {
    use super::{
        Cue, Live, Moment, Motion, OutputView, Pieces, Pose, SECONDARY, effect_copies, faded_copy, fades, fit_font, footer_room, fraction,
        holds, line_progress, media_change, motion, on_grid, plain_text, sound, standing, transition, videos,
    };
    use crate::theme::{Background, LongLines, Outline, Shadow, Theme, TransitionStyle};
    use std::sync::Arc;
    use std::time::Duration;

    /// `fit_font` for lines of slide text only, of the given em widths.
    fn fit(ratios: &[f32], w: f32, h: f32, max: f32, line_height: f32) -> f32 {
        fit_font(&ratios.iter().map(|&r| (r, 1.0)).collect::<Vec<_>>(), w, h, max, line_height, LongLines::Automatic, |_| true)
    }

    #[test]
    fn second_language_lines_fit_at_their_size() {
        // Height-limited: a line and its 80% translation take 1.8 lines, not 2.
        let pair = fit_font(&[(1.0, 1.0), (0.8, 0.8)], 1600.0, 900.0, 1000.0, 1.0, LongLines::Automatic, |_| true);
        assert!((pair - 900.0 / 1.8).abs() < 0.01, "{pair}");
        assert!(pair > fit(&[1.0, 1.0], 1600.0, 900.0, 1000.0, 1.0));
        // Width-limited by a long translation, measured at its own size (its width is already scaled).
        assert!((fit_font(&[(4.0, 1.0), (8.0, 0.8)], 1600.0, 900.0, 1000.0, 1.0, LongLines::Automatic, |_| true) - 200.0).abs() < 0.01);
        let size = fit_font(&[(150.0, 1.0), (120.0, 0.8)], 1600.0, 900.0, 100.0, 1.2, LongLines::Automatic, |_| true);
        let rows = (150.0 * size / 1440.0).ceil() + (120.0 * size / 1440.0).ceil() * 0.8;
        assert!(rows * size * 1.2 <= 900.0);
        assert_eq!(plain_text("one\n\u{1f}uno"), "one\nuno");
    }

    #[test]
    fn a_cue_is_laid_out_only_over_the_slide_it_was_made_for() {
        let feed = gpui_kit::EntityId::from(1);
        let slide = |text: &str| Live { text: text.into(), ..Live::default() };
        let cue = Cue { feed, over: standing(&slide("one")), next: slide("two") };
        assert!(cue.fits(feed, &slide("one")));
        assert!(!cue.fits(gpui_kit::EntityId::from(2), &slide("one")));
        assert!(!cue.fits(feed, &slide("two")) && !cue.fits(feed, &slide("three")));
        let tick = |text: &str| Live { countdown: Some(std::time::Instant::now()), ..slide(text) };
        let cue = Cue { feed, over: standing(&tick("0:10")), next: slide("two") };
        assert!(cue.fits(feed, &tick("0:09")));
    }

    #[test]
    fn a_cued_video_is_made_ready_only_over_the_slide_it_was_made_for() {
        use crate::media::{Shown, Source};
        let feed = gpui_kit::EntityId::from(1);
        let slide = |text: &str| Live { text: text.into(), ..Live::default() };
        let shows = |source, take| {
            let shown = Shown { name: "v".into(), source, fill: false, repeat: false, take };
            Live { media: Some(Arc::new(shown)), ..Live::default() }
        };
        let video = |take| shows(Source::Video("/m/a.mp4".into()), take);
        let cue = |over: &Live, next| Cue { feed, over: standing(over), next };
        let cued = cue(&slide("one"), video(2));
        assert_eq!(cued.video(feed, &slide("one")).map(|v| v.take), Some(2));
        assert!(cued.video(feed, &slide("two")).is_none() && cued.video(gpui_kit::EntityId::from(2), &slide("one")).is_none());
        // One video after another: neither has words.
        assert_eq!(cue(&video(1), video(2)).video(feed, &video(1)).map(|v| v.take), Some(2));
        assert!(cue(&video(2), video(2)).video(feed, &video(2)).is_none(), "the one already on");
        assert!(cue(&slide("one"), video(0)).video(feed, &slide("one")).is_none(), "the lists' shared player");
        assert!(cue(&slide("one"), shows(Source::Image("/m/a.png".into()), 1)).video(feed, &slide("one")).is_none());
    }

    #[test]
    fn transition_length_comes_from_the_theme() {
        let fade = transition(&Theme::default());
        assert_eq!(fade, Duration::from_millis(400));
        assert_eq!(fraction(Duration::from_millis(100), fade), 0.25);
        assert_eq!(fraction(Duration::from_secs(1), fade), 1.0);
        assert_eq!(fraction(Duration::from_millis(500), transition(&Theme { transition_ms: 2000, ..Theme::default() })), 0.25);
    }

    #[test]
    fn zero_transition_is_a_cut() {
        let cut = transition(&Theme { transition_ms: 0, ..Theme::default() });
        assert_eq!(fraction(Duration::ZERO, cut), 1.0);
        let slide = |text: &str| Live { text: text.into(), theme: Arc::new(Theme { transition_ms: 0, ..Theme::default() }), ..Live::default() };
        assert_eq!(fades(&slide("one"), &slide("two")), (true, false));
    }

    fn leaving(style: TransitionStyle, t: f32) -> Moment {
        Moment { out: style, gone: t, ..Moment::REST }
    }

    /// (opacity, rise, scale) of the whole slide text at 0, ½ and 1, coming in or going out.
    fn poses(style: TransitionStyle, incoming: bool) -> [(f32, f32, f32); 3] {
        [0.0, 0.5, 1.0].map(|t| {
            let moment = if incoming { Moment::arriving(style, t, [0.0; 2]) } else { leaving(style, t) };
            let Pose { opacity, rise, scale } = moment.pose(0, 1);
            ((opacity * 1e4).round() / 1e4, (rise * 1e4).round() / 1e4, (scale * 1e4).round() / 1e4)
        })
    }

    #[test]
    fn each_style_poses_the_text() {
        use TransitionStyle::*;
        // The new text is seven eighths in at ½ (it starts at once); the old one is gone by ¼.
        let fade_in = [(0.0, 0.0, 1.0), (0.875, 0.0, 1.0), (1.0, 0.0, 1.0)];
        let fade_out = [(1.0, 0.0, 1.0), (0.0, 0.0, 1.0), (0.0, 0.0, 1.0)];
        for style in [Fade, Cut] {
            assert_eq!((poses(style, true), poses(style, false)), (fade_in, fade_out), "{style:?}");
        }
        assert_eq!(poses(Slide, true), [(0.0, 0.06, 1.0), (0.875, 0.0075, 1.0), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Slide, false), [(1.0, 0.0, 1.0), (0.0, -0.06, 1.0), (0.0, -0.06, 1.0)]);
        assert_eq!(poses(Zoom, true), [(0.0, 0.0, 0.92), (0.875, 0.0, 0.99), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Zoom, false), [(1.0, 0.0, 1.0), (0.0, 0.0, 1.04), (0.0, 0.0, 1.04)]);
        assert_eq!(poses(Rise, true), [(0.0, 0.03, 1.0), (0.875, 0.0038, 1.0), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Rise, false), fade_out);
        assert!(Moment::arriving(Rise, 0.5, [0.0; 2]).by_line());
        assert!(!Moment::arriving(Rise, 1.0, [0.0; 2]).by_line());
        assert!(!leaving(Rise, 0.5).by_line());
        assert_eq!(Moment::REST.pose(0, 1), Pose { opacity: 1.0, rise: 0.0, scale: 1.0 });
    }

    #[test]
    fn old_and_new_text_are_never_both_strong() {
        use TransitionStyle::*;
        for style in [Fade, Slide, Zoom, Rise] {
            let mut last = (0.0, 1.0);
            for i in 0..=1000 {
                let t = i as f32 / 1000.0;
                let (new, old) = (Moment::arriving(style, t, [0.0; 2]).pose(0, 1), leaving(style, t).pose(0, 1));
                // The new text comes in at once, so for a few frames both show, neither much above 30%.
                assert!(new.opacity.min(old.opacity) <= 0.31, "{style:?} at {t}: {new:?} {old:?}");
                assert!(new.opacity >= last.0 && old.opacity <= last.1, "{style:?} at {t}");
                last = (new.opacity, old.opacity);
            }
        }
        // The old text is gone a quarter in; the new one is a quarter strong a tenth in (40 ms of 400).
        assert_eq!(leaving(Fade, 0.25).fade(), 0.0);
        assert!(leaving(Fade, 0.24).fade() > 0.0);
        assert!(Moment::arriving(Fade, 0.1, [0.0; 2]).fade() > 0.25);
    }

    #[test]
    fn unchanged_caption_and_footer_hold() {
        use crate::theme::{CaptionPosition, VAlign};
        let pinned = Arc::new(Theme { caption_position: CaptionPosition::Bottom, ..Theme::default() });
        let slide = |text: &str, caption: &str, footer: &str, theme: &Arc<Theme>| Live {
            text: text.into(),
            caption: caption.into(),
            footer: footer.into(),
            theme: theme.clone(),
            ..Live::default()
        };
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &pinned), &slide("b", "Jn 3:16", "", &pinned)), [true, false]);
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &pinned), &slide("b", "Jn 3:17", "", &pinned)), [false, false]);
        let below = Arc::new(Theme::default());
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &below), &slide("b", "Jn 3:16", "", &below)), [false, false]);
        let low = Arc::new(Theme { position: VAlign::Bottom, ..Theme::default() });
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &low), &slide("b", "Jn 3:16", "", &low)), [true, false]);
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("b", "", "(c) 1779", &below)), [false, true]);
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("b", "", "(c) 1779", &low)), [false, false]);
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("", "", "(c) 1779", &below)), [false, false]);
        assert_eq!(holds(&slide("a", "Jn 3:16", "(c)", &pinned), &slide("b", "Jn 3:16", "", &pinned)), [false, false]);
        let held = Moment::arriving(TransitionStyle::Fade, 0.0, [1.0, 0.0]);
        assert_eq!((held.caption, held.footer), (1.0, 0.0));
    }

    #[test]
    fn every_slide_of_an_item_keeps_the_footer_room() {
        use crate::theme::CaptionPosition;
        let pinned = Arc::new(Theme { caption_position: CaptionPosition::Bottom, ..Theme::default() });
        let slides: Vec<Live> = (0..3)
            .map(|ix| Live {
                text: format!("slide {ix}").into(),
                caption: "Jn 3:16".into(),
                footer: if ix == 0 { "(c) 1779".into() } else { "".into() },
                item_footer: "© 1779".into(),
                theme: pinned.clone(),
                ..Live::default()
            })
            .collect();
        assert!(slides.iter().all(footer_room));
        assert!(!footer_room(&Live { item_footer: "".into(), ..slides[1].clone() }));
        assert_eq!(holds(&slides[0], &slides[1]), [true, false]);
    }

    #[test]
    fn an_interrupted_slide_leaves_from_where_it_got() {
        use TransitionStyle::*;
        for style in [Fade, Slide, Zoom, Rise] {
            let coming = Moment::arriving(style, 0.6, [0.0; 2]);
            let going = |gone| Moment { out: style, gone, ..coming };
            assert_eq!([0, 1, 2].map(|line| going(0.0).pose(line, 3)), [0, 1, 2].map(|line| coming.pose(line, 3)));
            let opacity = |gone| going(gone).pose(0, 3).opacity;
            assert!(opacity(0.1) < opacity(0.0) && opacity(0.3) < opacity(0.1), "{style:?}");
            assert_eq!(opacity(0.4), 0.0, "{style:?}");
        }
    }

    fn at_rest(shown: Live) -> OutputView {
        OutputView {
            media: shown.media.clone(),
            under: shown.clone(),
            shown,
            arriving: None,
            leaving: vec![],
            prev_media: None,
            prev_bg: None,
            waiting: None,
            prev_message: None,
            black_fade: None,
            clear: false,
            by_hand: None,
            parts: None,
            feed: gpui_kit::EntityId::from(0),
        }
    }

    #[test]
    fn a_covered_capture_window_is_drawn_through_every_change_and_while_a_ticker_scrolls() {
        use crate::layers::{Message, MessageStyle};
        use std::time::Instant;
        let changes: [fn(&mut OutputView); 7] = [
            |view| view.arriving = Some((Instant::now(), [0.0; 2])),
            |view| view.hand_over(&Live::default(), Instant::now(), false),
            |view| view.prev_media = Some((None, Instant::now())),
            |view| view.prev_bg = Some((Live::default(), Instant::now())),
            |view| view.waiting = Some(Instant::now()),
            |view| view.prev_message = Some((None, Instant::now())),
            |view| view.black_fade = Some((1.0, Instant::now())),
        ];
        for (n, change) in changes.into_iter().enumerate() {
            let mut view = at_rest(Live::default());
            assert!(!view.moving(false));
            change(&mut view);
            assert!(view.moving(false) && view.moving(true), "change {n}");
        }
        let style = MessageStyle { ticker: true, ..MessageStyle::default() };
        let mut ticker = at_rest(Live::default());
        ticker.shown.layers.message = Some(Arc::new(Message { text: "Welcome".into(), style, since: Instant::now() }));
        assert!(ticker.moving(false) && !ticker.moving(true));
        ticker.shown.black = true;
        assert!(!ticker.moving(false));
    }

    fn photo(id: i64, path: &str) -> Live {
        let background = Background::Image(path.into());
        Live { theme: Arc::new(Theme { id, background, ..Theme::default() }), ..Live::default() }
    }

    fn media(name: &str) -> Option<Arc<crate::media::Shown>> {
        use crate::media::{Shown, Source};
        Some(Arc::new(Shown { name: name.into(), source: Source::Image(name.into()), fill: false, repeat: false, take: 1 }))
    }

    /// The view shows each slide from its time on; what is on screen at the last time, the background and the media,
    /// "old>new" while it changes. `ready` from when: the slides' pictures are decoded.
    fn on_screen(first: &Live, steps: &[(u64, &Live)], ready: u64, fade: u64, until: u64) -> [String; 2] {
        let start = std::time::Instant::now();
        let mut view = at_rest(first.clone());
        for ms in (0..=until).step_by(10) {
            let now = start + Duration::from_millis(ms);
            for (_, slide) in steps.iter().filter(|(at, _)| *at == ms) {
                view.shown = (*slide).clone();
                view.waiting = Some(now);
            }
            view.change_picture(now, Duration::from_millis(fade), |_| ms >= ready);
        }
        let behind = |live: &Live| super::picture_behind(live).unwrap().display().to_string();
        let name = |media: &Option<Arc<crate::media::Shown>>| media.as_ref().map_or("-".into(), |m| m.name.to_string());
        let change = |old: Option<String>, new: String| old.map_or(new.clone(), |old| format!("{old}>{new}"));
        let background = change(view.prev_bg.as_ref().map(|(old, _)| behind(old)), behind(&view.under));
        [background, change(view.prev_media.as_ref().map(|(old, _)| name(old)), name(&view.media))]
    }

    #[test]
    fn what_is_on_screen_stays_until_the_next_picture_is_ready() {
        let [a, b, c] = [(1, "a"), (2, "b"), (3, "c")].map(|(id, path)| photo(id, path));
        let m = Live { media: media("m"), ..a.clone() };
        let edited = photo(1, "d");
        /// From, steps, ready from, the fade's length, looked at, the background, the media.
        type Case<'a> = (&'a Live, &'a [(u64, &'a Live)], u64, u64, u64, &'a str, &'a str);
        let cases: &[Case] = &[
            (&a, &[(0, &b)], 500, 0, 490, "a", "-"),
            (&a, &[(0, &b)], 500, 0, 500, "b", "-"),
            (&a, &[(0, &b)], 500, 400, 490, "a", "-"),
            (&a, &[(0, &b)], 500, 400, 500, "a>b", "-"),
            (&a, &[(0, &b)], 500, 400, 890, "a>b", "-"),
            (&a, &[(0, &b)], 500, 400, 900, "b", "-"),
            (&a, &[(0, &b)], 5000, 0, 990, "a", "-"),
            (&a, &[(0, &b)], 5000, 0, 1000, "b", "-"),
            // Stepping on: never the one that never was on screen.
            (&a, &[(0, &b), (900, &c)], 1200, 0, 1190, "a", "-"),
            (&a, &[(0, &b), (900, &c)], 1200, 400, 1200, "a>c", "-"),
            (&a, &[(0, &b), (200, &a)], 300, 400, 300, "a", "-"),
            // The media stays for a slide's background too, and goes off the new one.
            (&m, &[(0, &b)], 500, 0, 490, "a", "m"),
            (&m, &[(0, &b)], 500, 400, 500, "b", "m>-"),
            // Another photo in the theme on screen waits, but doesn't fade.
            (&a, &[(0, &edited)], 500, 400, 490, "a", "-"),
            (&a, &[(0, &edited)], 500, 400, 500, "d", "-"),
        ];
        for &(first, steps, ready, fade, until, background, media) in cases {
            let steps_at: Vec<u64> = steps.iter().map(|s| s.0).collect();
            assert_eq!(on_screen(first, steps, ready, fade, until), [background, media], "{steps_at:?} {ready} {fade} {until}");
        }
    }

    #[test]
    fn a_change_never_cuts_the_others_fade_short() {
        let [a, b, c] = [(1, "a"), (2, "b"), (3, "c")].map(|(id, path)| photo(id, path));
        let m = Live { media: media("m"), ..a.clone() };
        let [m_b, m_c] = [&b, &c].map(|live| Live { media: media("m"), ..live.clone() });
        let at = |first, steps: &[(u64, &Live)], until| on_screen(first, steps, 0, 400, until);
        // Media goes, then the next slide's background comes under it.
        assert_eq!(at(&m, &[(0, &a), (200, &b)], 200), ["a>b", "m>-"]);
        assert_eq!(at(&m, &[(0, &a), (200, &b)], 390), ["a>b", "m>-"]);
        assert_eq!(at(&m, &[(0, &a), (200, &b)], 400), ["a>b", "-"]);
        assert_eq!(at(&m, &[(0, &a), (200, &b)], 600), ["b", "-"]);
        // A background comes, then media over it.
        assert_eq!(at(&a, &[(0, &b), (200, &m_b)], 200), ["a>b", "->m"]);
        assert_eq!(at(&a, &[(0, &b), (200, &m_b)], 600), ["b", "m"]);
        // Media with another background: that one changes once hidden.
        assert_eq!(at(&a, &[(0, &m_b)], 390), ["a", "->m"]);
        assert_eq!(at(&a, &[(0, &m_b)], 400), ["b", "m"]);
        assert_eq!(at(&m_b, &[(0, &m_c)], 0), ["c", "m"]);
    }

    #[test]
    fn black_at_rest_hides_a_picture_that_changes_at_once() {
        use std::time::Instant;
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let (a, b) = (photo(1, "a"), Live { black: true, ..photo(2, "b") });
        let mut view = at_rest(a);
        // Black, then Go on a photo that isn't ready by the time Black is all there is, the last draw until it lifts.
        (view.shown, view.black_fade, view.waiting) = (b, Some((0.0, start)), Some(at(300)));
        view.change_picture(at(390), Duration::from_secs(2), |_| false);
        assert!(view.waiting.is_some() && view.black_fade.is_some());
        view.change_picture(at(400), Duration::from_secs(2), |_| false);
        assert!(!view.changing());
        assert_eq!(super::picture_behind(&view.under), Some(std::path::Path::new("b")));
        // A fade it catches underway ends too.
        (view.prev_bg, view.prev_media) = (Some((photo(1, "a"), at(400))), Some((media("m"), at(400))));
        view.change_picture(at(410), Duration::from_secs(2), |_| true);
        assert!(!view.changing());
    }

    #[test]
    fn new_words_wait_with_their_picture_under_media_only() {
        use std::time::Instant;
        let start = Instant::now();
        for (media, cut, waits) in [(media("m"), false, true), (media("m"), true, true), (None, false, false)] {
            let style = if cut { TransitionStyle::Cut } else { TransitionStyle::Fade };
            let theme = Arc::new(Theme { transition_style: style, transition_ms: 1, ..Theme::default() });
            let mut view = at_rest(Live { media, ..Live::default() });
            let song = Live { text: "one".into(), theme, ..Live::default() };
            view.hand_over(&song, start - Duration::from_millis(500), false);
            (view.shown, view.waiting) = (song, Some(start));
            view.change_picture(start, Duration::ZERO, |_| false);
            assert_eq!(view.arrival(false).pose(0, 1).opacity == 0.0, waits, "{cut}");
            view.change_picture(start, Duration::ZERO, |_| true);
            assert!(!view.text_waits());
        }
    }

    #[test]
    fn rapid_stepping_never_piles_up() {
        use std::time::Instant;
        let theme = Arc::new(Theme { transition_style: TransitionStyle::Slide, ..Theme::default() });
        let slide = |text: &str| Live { text: text.into(), theme: theme.clone(), ..Live::default() };
        let mut view = at_rest(slide("one"));
        view.arriving = Some((Instant::now() - Duration::from_millis(250), [0.0; 2]));
        let at = view.arrival(false);
        view.hand_over(&slide("two"), Instant::now(), false);
        view.shown = slide("two");
        let left = view.leaving[0].moment;
        assert!(left.t > 0.6 && left.t < 0.7 && left.t <= at.t + 0.01, "{left:?}");
        assert_eq!((left.gone, left.out), (0.0, TransitionStyle::Slide));
        for text in ["three", "four", "five", "six"] {
            view.hand_over(&slide(text), Instant::now(), false);
            view.shown = slide(text);
        }
        assert_eq!(view.leaving.len(), 3);
        assert_eq!(view.leaving.iter().map(|l| l.live.text.as_ref()).collect::<Vec<_>>(), ["three", "four", "five"]);
        assert!(view.leaving.iter().all(|l| l.moment.pose(0, 1).opacity < 0.01));
    }

    #[test]
    fn zoom_draws_few_sizes() {
        use TransitionStyle::*;
        let mut scales = std::collections::BTreeSet::new();
        for i in 0..=400 {
            let t = i as f32 / 400.0;
            for interrupted in [0.3, 0.6, 1.0] {
                let coming = Moment::arriving(Zoom, interrupted, [0.0; 2]);
                scales.insert((Moment::arriving(Zoom, t, [0.0; 2]).pose(0, 1).scale * 200.0).round() as i32);
                scales.insert((Moment { out: Zoom, gone: t, ..coming }.pose(0, 1).scale * 200.0).round() as i32);
            }
        }
        // 0.92 to 1.04 in 0.5% steps: at most 25, rest included.
        assert!(scales.len() <= 25 && scales.iter().all(|s| (184..=208).contains(s)), "{scales:?}");
        for i in 0..=100 {
            let scale = Moment::arriving(Zoom, i as f32 / 100.0, [0.0; 2]).pose(0, 1).scale;
            assert_eq!(scale, (scale * 200.0).round() / 200.0);
        }
    }

    #[test]
    fn rise_staggers_the_lines_within_the_length() {
        // Four lines: each starts 0.15 after the one above and takes 0.55.
        assert_eq!([0, 1, 2, 3].map(|line| line_progress(0.0, line, 4)), [0.0; 4]);
        assert!(line_progress(0.1, 0, 4) > 0.0 && line_progress(0.1, 1, 4) == 0.0);
        assert!((line_progress(0.3, 1, 4) - 0.15 / 0.55).abs() < 1e-5);
        assert_eq!(line_progress(0.45, 3, 4), 0.0);
        assert_eq!(line_progress(0.55, 0, 4), 1.0);
        for lines in [1, 2, 4, 12] {
            assert!((0..lines).all(|line| line_progress(1.0, line, lines) == 1.0), "{lines}");
            assert!(line_progress(0.999, lines - 1, lines) < 1.0, "{lines}");
        }
        assert!((line_progress(0.5 / 11.0 + 0.25, 1, 12) - 0.5).abs() < 1e-5);
        let t = 0.4;
        assert!((1..6).all(|line| line_progress(t, line, 6) <= line_progress(t, line - 1, 6)));
        let line = |line| Moment::arriving(TransitionStyle::Rise, 0.4, [0.0; 2]).pose(line, 4);
        assert!(line(0).opacity > line(1).opacity && line(1).rise > line(0).rise);
    }

    #[test]
    fn reduce_motion_crossfades_and_cut_has_no_length() {
        use TransitionStyle::*;
        for style in [Fade, Slide, Zoom, Rise] {
            assert_eq!(motion(style, true), Fade, "{style:?}");
            assert_eq!(motion(style, false), style);
        }
        assert_eq!(motion(Cut, true), Cut);
        assert_eq!(transition(&Theme { transition_style: Cut, ..Theme::default() }), Duration::ZERO);
        assert_eq!(transition(&Theme { transition_style: Slide, transition_ms: 0, ..Theme::default() }), Duration::ZERO);
        assert_eq!(transition(&Theme { transition_style: Zoom, ..Theme::default() }), Duration::from_millis(400));
    }

    #[test]
    fn the_test_pattern_replaces_the_text() {
        let slide = Live { text: "one".into(), ..Live::default() };
        assert_eq!(fades(&slide, &Live { test_pattern: true, ..slide.clone() }), (true, false));
    }

    #[test]
    fn media_fades_with_the_text_and_black_keeps_it_quiet() {
        use crate::media::{Shown, Source};
        let shown = |path: &str, take| {
            Some(Arc::new(Shown { name: "v".into(), source: Source::Video(path.into()), fill: false, repeat: false, take }))
        };
        let video = Live { media: shown("/m/a.mp4", 3), ..Live::default() };
        assert_eq!(fades(&Live::default(), &video), (true, false));
        assert_eq!(fades(&video, &Live { media: shown("/m/a.mp4", 4), ..video.clone() }), (true, false));
        assert_eq!(sound(&video), Some((std::path::Path::new("/m/a.mp4"), 3)));
        assert_eq!(sound(&Live { black: true, ..video.clone() }), None);
        assert_eq!(sound(&Live { media: shown("/m/a.mp4", 0), ..Live::default() }), None);
    }

    #[test]
    fn media_crossfades_and_a_video_goes_underneath() {
        use super::Sheet::{Backdrop, Black, Media};
        use crate::media::{Shown, Source};
        let shown = |source| Shown { name: "m".into(), source, fill: false, repeat: false, take: 1 };
        let (a, b) = (shown(Source::Image("/m/a.png".into())), shown(Source::Image("/m/b.png".into())));
        let (v, w) = (shown(Source::Video("/m/v.mp4".into())), shown(Source::Video("/m/w.mp4".into())));
        let at = |old, new, bare| media_change(old, new, 0.25, bare);
        assert_eq!(at(Some(&a), Some(&b), Some(Backdrop)), [(Media(&a), 1.0), (Media(&b), 0.25)]);
        assert_eq!(at(None, Some(&b), Some(Backdrop)), [(Media(&b), 0.25)]);
        assert_eq!(at(Some(&a), None, Some(Backdrop)), [(Media(&a), 0.75)]);
        assert_eq!(at(Some(&a), Some(&v), Some(Backdrop)), [(Media(&v), 1.0), (Media(&a), 0.75)]);
        assert_eq!(at(None, Some(&v), Some(Backdrop)), [(Media(&v), 1.0), (Backdrop, 0.75)]);
        assert_eq!(at(None, Some(&v), Some(Black)), [(Media(&v), 1.0), (Black, 0.75)]);
        assert_eq!(at(Some(&v), Some(&a), Some(Backdrop)), [(Media(&v), 1.0), (Media(&a), 0.25)]);
        assert_eq!(at(Some(&v), None, Some(Backdrop)), [(Media(&v), 1.0), (Backdrop, 0.25)]);
        assert_eq!(at(Some(&v), Some(&w), Some(Backdrop)), [(Media(&w), 1.0), (Black, 0.75)]);
        assert_eq!(at(Some(&v), None, None), []);
        assert_eq!(at(None, Some(&v), None), [(Media(&v), 1.0)]);
    }

    #[test]
    fn black_keeps_the_videos_underneath_as_they_are_drawn() {
        use crate::media::{Shown, Source};
        use std::path::Path;
        let shown = |source, repeat, take| Some(Arc::new(Shown { name: "v".into(), source, fill: false, repeat, take }));
        let background = Arc::new(Theme { background: Background::Video("/b/loop.mp4".into()), ..Theme::default() });
        let live = Live { theme: background, media: shown(Source::Video("/m/a.mp4".into()), false, 3), ..Live::default() };
        let all: Vec<_> = videos(&live).collect();
        assert_eq!(all, [(Path::new("/b/loop.mp4"), 0, true), (Path::new("/m/a.mp4"), 3, false)]);
        let mut cleared = live.clone();
        cleared.layers.hide_background = true;
        cleared.media = shown(Source::Video("/m/a.mp4".into()), false, 0);
        assert_eq!(videos(&cleared).collect::<Vec<_>>(), [(Path::new("/m/a.mp4"), 0, true)]);
        let picture = Live { media: shown(Source::Image("/m/p.png".into()), false, 5), ..Live::default() };
        assert_eq!(videos(&picture).count(), 0);
    }

    #[test]
    fn a_remembered_fit_is_the_fit() {
        use crate::theme::Outline;
        use gpui_kit::{Font, FontStyle, FontWeight};
        use std::cell::Cell;
        let measured = Cell::new(0);
        // A stand-in for the text system: wider in bold, italic, capitals, a longer family name,
        // and (as Core Text) at small sizes.
        let width = |line: &str, font: &Font, at: f32| {
            measured.set(measured.get() + 1);
            let style = 1.0
                + 0.1 * f32::from(font.weight == FontWeight::BOLD)
                + 0.05 * f32::from(font.style == FontStyle::Italic)
                + 0.01 * font.family.len() as f32;
            line.chars().map(|c| if c.is_uppercase() { 0.7 } else { 0.5 }).sum::<f32>() * at * style * (1.0 + 2.0 / at)
        };
        let theme = Theme { bold: false, one_size: true, ..Theme::default() };
        let group: Arc<[_]> = ["Amazing grace how sweet the sound\nThat saved a wretch like me".into(), "short".into()].into();
        let wide = Live { text: "I once was lost but now am found".into(), group, theme: Arc::new(theme.clone()), ..Live::default() };
        let tall = Live { text: "a b\n".repeat(8).into(), group: Arc::from([]), ..wide.clone() };
        let second = Live { text: "a\n\u{1f}a translation that is much longer than its line".into(), ..tall.clone() };
        let themed = |live: &Live, t: Theme| Live { theme: Arc::new(t), ..live.clone() };
        let captioned = Live { caption: "John 3:16".into(), ..tall.clone() };
        let word = Theme { long_lines: LongLines::Big, max_text_size: 45., ..theme.clone() };
        let word = themed(&Live { text: "Hallelujah".repeat(3).into(), ..tall.clone() }, word);
        let changes = [
            (wide.clone(), Live { text: "Was blind but now I see, and I will sing it".into(), ..wide.clone() }),
            (wide.clone(), Live { group: Arc::from(["one long line of a hymn that goes on and on and on".into()]), ..wide.clone() }),
            (Live { text: "one line, longer than lyrics would wrap, as a verse is".into(), ..wide.clone() },
             Live { text: "one line, longer than lyrics would wrap, as a verse is".into(), prose: true, ..wide.clone() }),
            (Live { text: "two lines of a hymn joined into one by a look / to keep to a single row".into(), ..wide.clone() },
             Live { text: "two lines of a hymn joined into one by a look / to keep to a single row".into(), rows: 1, ..wide.clone() }),
            (word.clone(), Live { whole_words: true, ..word.clone() }),
            (tall.clone(), Live { item_footer: "© 1779".into(), ..tall.clone() }),
            (tall.clone(), Live { footer: "(c) 1779".into(), ..tall.clone() }),
            (tall.clone(), captioned.clone()),
            (captioned.clone(), themed(&captioned, Theme { caption_size: 9.0, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { font_family: "Georgia".into(), ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { bold: true, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { italic: true, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { uppercase: true, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { margin_x: 20.0, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { outline: Some(Outline { width: 20.0, ..Outline::default() }), ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { long_lines: LongLines::Big, ..theme.clone() })),
            (wide.clone(), themed(&wide, Theme { max_text_size: 3.0, ..theme.clone() })),
            (Live { text: "short".into(), ..wide.clone() },
             themed(&Live { text: "short".into(), ..wide.clone() }, Theme { one_size: false, ..theme.clone() })),
            (tall.clone(), themed(&tall, Theme { line_spacing: 2.0, ..theme.clone() })),
            (tall.clone(), themed(&tall, Theme { margin_y: 30.0, ..theme.clone() })),
            (second.clone(), themed(&second, Theme { secondary_size: 40.0, ..theme.clone() })),
            (second.clone(), themed(&second, Theme { secondary_italic: false, ..theme.clone() })),
        ];
        let screens = [(1920.0, 1080.0), (1024.0, 768.0), (320.0, 180.0)];
        let fits = |live: &Live| screens.map(|screen| super::fitted(live, screen, width).size);
        for round in 0..2 {
            for live in changes.iter().flat_map(|(a, b)| [a, b]) {
                for screen in screens {
                    let before = measured.get();
                    let fit = super::fitted(live, screen, width);
                    assert!(round == 0 || measured.get() == before, "{:?} at {screen:?} was measured again", live.text);
                    assert_eq!(fit, super::fit_text(live, screen, width), "{:?} at {screen:?}", live.text);
                }
            }
        }
        // Each change sets the slide at another size, so a key that missed one would have been caught.
        for (i, (a, b)) in changes.iter().enumerate() {
            assert_ne!(fits(a), fits(b), "change {i} fits alike");
        }
    }

    fn chars(t: &str) -> f32 {
        t.chars().count() as f32
    }

    fn balanced(line: &str, max: f32) -> Option<Vec<&str>> {
        Pieces::of(line, chars).balanced(line, max)
    }

    #[test]
    fn long_lines_break_into_even_rows() {
        // Filled row by row, this leaves "thee" alone on the fourth.
        let line = "Great is thy faithfulness O God my Father there is no shadow of turning with thee";
        let filled = crate::layers::wrap(line, 26.0, 1.0, chars);
        assert_eq!((filled.len(), filled[3].as_str()), (4, "thee"));
        let rows = balanced(line, 26.0).unwrap();
        assert_eq!(rows, ["Great is thy faithfulness", "O God my Father", "there is no shadow", "of turning with thee"]);
        assert_eq!(balanced("Great is thy faithfulness", 39.0), None);
        assert_eq!(balanced("a word that is incomprehensibilities long", 15.0), None);
        // Breaks go where GPUI's do: not at a no-break space, and never with a closing mark first on a row.
        assert_eq!(balanced("Dieu est fidèle\u{a0}!", 12.0).unwrap(), ["Dieu est", "fidèle\u{a0}!"]);
        let rows = balanced("神は、実に、そのひとり子をお与えになったほどに、世を愛された。", 12.0).unwrap();
        assert!(rows.len() == 3 && rows.iter().all(|r| !r.starts_with(['、', '。']) && chars(r) >= 8.0), "{rows:?}");
    }

    #[test]
    fn even_rows_are_no_more_and_leave_no_word_alone() {
        let text = "For God so loved the world that he gave his only begotten Son that whosoever believeth in him should \
                    not perish but have everlasting life";
        let words: Vec<&str> = text.split(' ').collect();
        for count in 2..=words.len() {
            let line = words[..count].join(" ");
            for max in 14..60 {
                let filled = crate::layers::wrap(&line, max as f32, 1.0, chars);
                // Always cut, however tight: left to GPUI, the output and a preview can break apart.
                let Some(rows) = balanced(&line, max as f32) else {
                    assert_eq!(Pieces::of(&line, chars).rows(max as f32), Some(1), "{max}: {line}");
                    continue;
                };
                // As many rows (GPUI's way can take one more where a word ends at the very edge), and the same words.
                assert!(rows.len() <= filled.len() + 1 && rows.join(" ") == line);
                assert!(rows.iter().all(|r| chars(r) <= max as f32), "{max}: {rows:?}");
                for (i, row) in rows.iter().enumerate().filter(|(_, r)| !r.contains(' ')) {
                    let before = i.checked_sub(1).map(|b| rows[b]).filter(|b| b.split(' ').count() > 2);
                    let grown = before.map(|b| format!("{} {row}", b.rsplit(' ').next().unwrap()));
                    assert!(grown.is_none_or(|g| chars(&g) > max as f32), "{max}: {rows:?}");
                }
            }
        }
    }

    #[test]
    fn cut_rows_leave_room_for_wider_small_letters() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let verse = "Twas grace that taught my heart to fear and grace my fears relieved ";
        for repeats in 2..40 {
            let live = Live { text: verse.repeat(repeats).trim().to_string().into(), ..Live::default() };
            let fit = super::fit_text(&live, (1920.0, 1080.0), width);
            let room = 1920.0 * (1.0 - 2.0 * live.theme.margin_x / 100.0);
            let widest = fit.text.lines().map(chars).fold(0.0, f32::max) * 0.5 * fit.size;
            assert!(fit.text.contains('\n') && widest <= room * super::FULL + 0.1, "{repeats}: {widest} of {room}");
        }
    }

    #[test]
    fn slides_share_their_text_sizes() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let words = "Twas grace that taught my heart to fear and grace my fears relieved how precious did that grace appear";
        let (mut fitted, mut drawn) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for (len, lines) in (8..words.len()).flat_map(|len| (1..=8).map(move |lines| (len, lines))) {
            let live = Live { text: vec![&words[..len]; lines].join("\n").into(), ..Live::default() };
            let size = super::fit_text(&live, (1920.0, 1080.0), width).size;
            assert_eq!(on_grid(size, f32::floor), size);
            fitted.insert(size.to_bits());
            drawn.extend((184..=208).map(|step| on_grid(size * step as f32 / super::ZOOM_STEPS, f32::round).to_bits()));
        }
        assert!(fitted.len() > 40, "{} sizes: too few to show anything", fitted.len());
        // Without the grid they would be up to 25 times the sizes that fit.
        assert!(drawn.len() < fitted.len() * 4, "{} sizes fit, {} are drawn", fitted.len(), drawn.len());
    }

    #[test]
    fn a_text_size_never_grows_onto_the_grid() {
        for size in (1..4000).map(|n| n as f32 * 0.05) {
            let floored = on_grid(size, f32::floor);
            assert!(floored <= size * 1.0001 && floored > size / 1.0051, "{size} to {floored}");
        }
        assert_eq!(on_grid(0.0, f32::floor), 0.0);
    }

    #[test]
    fn a_limited_slide_never_takes_more_rows() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let words = "Hallelujah unto everlasting lovingkindness abounding righteousness and peace unto all generations";
        for len in 1..words.len() {
            let line = words[..len].trim();
            for rows in 1..=3 {
                let full = vec![line; rows as usize].join("\n");
                let pairs = vec![format!("{line}\n{SECONDARY}{line}"); rows as usize].join("\n");
                for text in [line.to_string(), full, pairs, format!("{line}\n{SECONDARY}{line}")] {
                    let live = Live { text: text.into(), rows, ..Live::default() };
                    let fit = super::fit_text(&live, (1920.0, 1080.0), width);
                    let (second, first): (Vec<&str>, Vec<&str>) = fit.text.lines().partition(|l| l.starts_with(SECONDARY));
                    // As GPUI then draws them: a row cut here is never wider than the box, so it stays one.
                    let room = 1920.0 * (1.0 - 2.0 * live.theme.margin_x / 100.0);
                    for (lines, scale) in [(first, 1.0), (second, live.theme.secondary_size / 100.0)] {
                        let drawn: usize = lines.iter().map(|l| Pieces::of(super::marked(l).1, chars).rows(room / fit.size / scale / 0.5).unwrap()).sum();
                        assert!(drawn <= rows.into(), "{rows}: {:?}", fit.text);
                    }
                }
            }
        }
        let long = |rows| super::fit_text(&Live { text: words.into(), rows, ..Live::default() }, (1920.0, 1080.0), width);
        assert_eq!((long(1).text.lines().count(), long(2).text.lines().count()), (1, 2));
        assert!(long(2).size > long(1).size * 1.5 && long(0).size > long(2).size);
    }

    #[test]
    fn only_long_slides_are_too_small() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let small = |lines: usize, line: &str, theme: Theme| {
            let live = Live { text: vec![line; lines].join("\n").into(), theme: Arc::new(theme), ..Live::default() };
            super::fit_text(&live, (1920.0, 1080.0), width).small(&live.theme)
        };
        let line = "That saved a wretch like me";
        assert!(!small(4, line, Theme::default()) && !small(1, &[line; 3].join(" "), Theme::default()));
        assert!(small(24, line, Theme::default()) && small(1, &[line; 60].join(" "), Theme::default()));
        let quiet = || Theme { max_text_size: 3.0, ..Theme::default() };
        assert!(!small(4, line, quiet()) && small(40, line, quiet()));
    }

    #[test]
    fn a_slide_breaks_alike_at_every_size() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at * (1.0 + 2.0 / at);
        let verse = "And we know that all things work together for good to them that love God to them who are the called";
        let twice = format!("{verse} {verse} {verse} {verse}");
        for text in [format!("{verse}\n{SECONDARY}{verse}"), twice.clone(), format!("{twice} {twice} {twice}")] {
            let live = Live { text: text.clone().into(), prose: true, ..Live::default() };
            let [output, preview, thumb] = [1080.0, 180.0, 84.0].map(|h| super::fit_text(&live, (h * 16.0 / 9.0, h), width));
            assert!(output.text.lines().count() > text.lines().count() + 1, "{:?}", output.text);
            assert_eq!((&preview.text, &thumb.text), (&output.text, &output.text));
            assert_eq!(output.text.contains(SECONDARY), text.contains(SECONDARY));
            let words = |t: &str| t.replace(SECONDARY, "").split_whitespace().map(String::from).collect::<Vec<_>>();
            assert_eq!(words(&output.text), words(&text));
        }
        let pair = super::fit_text(&Live { text: format!("{verse}\n{SECONDARY}{verse}").into(), ..Live::default() }, (640.0, 360.0), width);
        let marks: Vec<bool> = pair.text.lines().map(|l| l.starts_with(SECONDARY)).collect();
        let second = marks.iter().position(|m| *m).unwrap();
        assert!(second > 1 && marks[second..].len() > 1 && marks[second..].iter().all(|m| *m), "{marks:?}");
    }

    #[test]
    fn one_size_is_the_smallest_a_song_needs() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| line.chars().count() as f32 * 0.5 * at;
        let long = "Death could not hold You, the veil tore before You\nYou silenced the boast";
        let group: Arc<[gpui_kit::SharedString]> = ["What a beautiful Name it is".into(), long.into(), "Jesus".into()].into();
        let sizes = |one_size| {
            let theme = Arc::new(Theme { one_size, max_text_size: 18.0, ..Theme::default() });
            let slide = |text: &gpui_kit::SharedString| Live { text: text.clone(), group: group.clone(), theme: theme.clone(), ..Live::default() };
            group.iter().map(|text| super::fit_text(&slide(text), (1920.0, 1080.0), width).size).collect::<Vec<_>>()
        };
        let (own, one) = (sizes(false), sizes(true));
        assert!(own[1] < own[0] && own[0] < own[2], "{own:?}");
        assert_eq!(own[2], on_grid(1080.0 * 0.18, f32::floor), "{own:?}");
        assert_eq!(one, [own[1]; 3]);
    }

    #[test]
    fn fit_font_keeps_lyrics_unwrapped() {
        let size = fit(&[15.0, 12.0], 1600.0, 900.0, 200.0, 1.2);
        assert!((size - 1600.0 / 15.0).abs() < 0.01);
        assert_eq!(fit(&[2.0], 1600.0, 900.0, 100.0, 1.2), 100.0);
        assert!(fit(&[], 100.0, 100.0, 10.0, 1.2) > 0.0);
    }

    #[test]
    fn fit_font_wraps_long_verses() {
        let size = fit(&[150.0], 1600.0, 900.0, 100.0, 1.2);
        assert!(size > 900.0 / 14.0 * 0.5);
        let lines = (150.0 * size / (1600.0 * 0.9)).ceil();
        assert!(lines * size * 1.2 <= 900.0);
    }

    #[test]
    fn prose_wraps_when_that_sets_it_bigger() {
        let prose = |ems: f32| fit_font(&[(ems, 1.0)], 1800.0, 840.0, 100.0, 1.2, LongLines::Big, |_| true);
        // A 29-em verse (Philippians 2:5): just readable on one line, so lyrics would keep it there
        // at 62 px; prose wraps to two lines at the full 100 px.
        assert!((fit(&[29.0], 1800.0, 840.0, 100.0, 1.2) - 1800.0 / 29.0).abs() < 0.01);
        assert_eq!(prose(29.0), 100.0);
        let mut last = f32::MAX;
        for ems in (1..400).map(|n| n as f32 * 0.5) {
            let size = prose(ems);
            assert!(size <= last + 0.01, "{ems} ems: {size} > {last}");
            assert!(size >= fit(&[ems], 1800.0, 840.0, 100.0, 1.2) - 0.01, "{ems} ems");
            last = size;
        }
    }

    #[test]
    fn a_theme_says_when_long_lines_break() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let fit = |text: &str, long_lines, prose| {
            let theme = Arc::new(Theme { long_lines, ..Theme::default() });
            let fit = super::fit_text(&Live { text: text.into(), prose, theme, ..Live::default() }, (1920.0, 1080.0), width);
            (fit.text.lines().count(), fit.size)
        };
        let songs = |text: &str| [LongLines::OneRow, LongLines::Automatic, LongLines::Big].map(|long| fit(text, long, false));
        let full = on_grid(1080.0 * Theme::default().max_text_size / 100.0, f32::floor);
        assert_eq!(songs("Amazing grace, how sweet the sound"), [(1, full); 3]);
        // A little too long: only `Big` breaks it, and keeps the largest size.
        let [one, auto, big] = songs("Jesus loves me, this I know, for the Bible tells");
        assert!(one == auto && one.0 == 1 && one.1 < full * 0.8 && big == (2, full), "{one:?} {auto:?} {big:?}");
        // Much too long: only `OneRow` keeps it whole.
        let [one, auto, big] = songs("Amazing grace, how sweet the sound that saved a wretch like me");
        assert!(one.0 == 1 && auto == (2, full) && big == auto, "{one:?} {auto:?} {big:?}");
        // Not at any price: it would be too small to read.
        assert!(songs(&"Amazing grace, how sweet the sound ".repeat(4)).iter().all(|(rows, size)| *rows > 1 && *size > one.1));
        // Never smaller than on one row, however many lines share the slide.
        for (len, lines) in (10..90).flat_map(|len| (1..=12).map(move |lines| (len, lines))) {
            let text = vec!["grace ".repeat(15)[..len].trim(); lines].join("\n");
            let [one, auto, big] = songs(&text);
            assert!(big.1 >= auto.1 * 0.98 && big.1 >= one.1 * 0.98, "{lines} of {len}: {one:?} {auto:?} {big:?}");
        }
        // A line that just fits a row keeps the room that a wider letter needs.
        for tenths in 150..200 {
            let width = |_: &str, _: &gpui_kit::Font, at: f32| tenths as f32 / 10.0 * at;
            let theme = Arc::new(Theme { long_lines: LongLines::Big, ..Theme::default() });
            let room = 1920.0 * (1.0 - 2.0 * theme.margin_x / 100.0);
            let fit = super::fit_text(&Live { text: "Hallelujah".into(), theme, ..Live::default() }, (1920.0, 1080.0), width);
            let filled = tenths as f32 / 10.0 * fit.size / room;
            assert!(filled <= super::FULL + 0.001 || filled > 1.0, "{tenths}: {filled}");
        }
        // A look's row limit and *One size per song* hold for every choice.
        let words = "Jesus loves me, this I know, for the Bible tells";
        for long_lines in [LongLines::OneRow, LongLines::Automatic, LongLines::Big] {
            let theme = Theme { long_lines, ..Theme::default() };
            let live = Live { text: words.into(), rows: 1, theme: Arc::new(theme.clone()), ..Live::default() };
            assert_eq!(super::fit_text(&live, (1920.0, 1080.0), width).text.lines().count(), 1, "{long_lines:?}");
            let group: Arc<[gpui_kit::SharedString]> = [words.into(), "Jesus".into()].into();
            let theme = Arc::new(Theme { one_size: true, ..theme });
            let sizes = [0, 1].map(|ix: usize| {
                let live = Live { text: group[ix].clone(), group: group.clone(), theme: theme.clone(), ..Live::default() };
                super::fit_text(&live, (1920.0, 1080.0), width).size
            });
            assert_eq!(sizes[0], sizes[1], "{long_lines:?}");
            assert_eq!(sizes[0] == full, long_lines == LongLines::Big, "{long_lines:?}: {sizes:?}");
        }
        // A passage breaks where it always did.
        let verse = "Let this mind be in you, which was also in Christ Jesus";
        assert_eq!(fit(verse, LongLines::OneRow, true), fit(verse, LongLines::Big, true));
    }

    #[test]
    fn whole_words_stay_whole_and_every_row_in_sight() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| line.chars().map(|c| if c == 'W' { 0.9 } else { 0.5 }).sum::<f32>() * at;
        let theme = Arc::new(Theme { long_lines: LongLines::Big, max_text_size: 45., shadow: None, ..Theme::default() });
        let fit = |text: &str, whole_words, screen| {
            super::fit_text(&Live { text: text.to_string().into(), whole_words, theme: theme.clone(), ..Live::default() }, screen, width)
        };
        let long = "WWWWWWWW WW WWWWWWW W WWWWWWWWW WWW";
        for screen in [(1920., 1080.), (1024., 700.), (1280., 300.), (390., 400.), (320., 90.)] {
            let room = screen.0 * (1. - 2. * theme.margin_x / 100.);
            let high = screen.1 * (1. - 2. * theme.margin_y / 100.);
            let both = format!("{long}\n{SECONDARY}{long}");
            for text in ["Hallelujah", "Amen", "Hallelujah, hallelujah\nAmen", long, &both, &format!("{long}\n{long}\n{long}")] {
                let fit = fit(text, true, screen);
                let words = |text: &str| text.split_whitespace().map(|w| w.trim_start_matches(SECONDARY).to_string()).collect::<Vec<_>>();
                assert_eq!(words(&fit.text), words(text), "{text:?} at {screen:?}");
                let second = |line: &str| if line.starts_with(SECONDARY) { theme.secondary_size / 100. } else { 1. };
                let rows: f32 = fit.text.lines().map(second).sum();
                assert!(rows * fit.size * theme.line_spacing <= high * 1.001, "{text:?} at {screen:?}: {fit:?}");
                let widest = fit.text.lines().map(|l| width(l.trim_start_matches(SECONDARY), &gpui_kit::font(""), fit.size) * second(l));
                assert!(widest.fold(0., f32::max) <= room, "{text:?} at {screen:?}: {fit:?}");
            }
        }
        // Without it a lone word breaks in two where that makes it larger.
        assert!(fit("Hallelujah", false, (1000., 1000.)).size > fit("Hallelujah", true, (1000., 1000.)).size);
    }

    #[test]
    fn fit_font_scales_with_the_box() {
        for ratios in [&[15.0, 12.0][..], &[150.0], &[30.0; 8]] {
            let big = fit(ratios, 1820.0, 860.0, 100.0, 1.2);
            let small = fit(ratios, 1820.0 / 6.0, 860.0 / 6.0, 100.0 / 6.0, 1.2);
            assert!((big / small - 6.0).abs() < 0.5, "{ratios:?}: {big} vs {small}");
        }
    }

    #[test]
    fn longer_slides_never_get_a_bigger_font() {
        // The group size is the minimum, which relies on fit_font shrinking as content grows.
        let mut last = f32::MAX;
        for n in 1..12 {
            let size = fit(&vec![20.0; n], 1820.0, 860.0, 100.0, 1.2);
            assert!(size <= last + 0.01);
            last = size;
        }
    }

    #[test]
    fn taller_lines_get_a_smaller_font() {
        let tight = fit(&[10.0; 6], 1600.0, 900.0, 200.0, 1.0);
        let loose = fit(&[10.0; 6], 1600.0, 900.0, 200.0, 1.5);
        assert!((tight / loose - 1.5).abs() < 0.01, "{tight} vs {loose}");
    }

    #[test]
    fn shadow_and_outline_copies() {
        let plain = Theme { shadow: None, outline: None, ..Theme::default() };
        assert!(effect_copies(&plain, 100.0, 1000.0, 1.0).is_empty());

        let hard = Theme { shadow: Some(Shadow { offset: 0.5, opacity: 0.6, ..Shadow::default() }), ..plain.clone() };
        let c = effect_copies(&hard, 100.0, 1000.0, 1.0);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].0, c[0].1), (5.0, 5.0));
        assert!((c[0].2.a - 0.6).abs() < 1e-4);

        let soft = Theme { shadow: Some(Shadow { blur: 1.0, opacity: 0.6, ..Shadow::default() }), ..plain.clone() };
        let c = effect_copies(&soft, 100.0, 1000.0, 1.0);
        assert_eq!(c.len(), 5);
        let total = 1.0 - c.iter().map(|x| 1.0 - x.2.a).product::<f32>();
        assert!((total - 0.6).abs() < 1e-3, "{total}");

        let outlined = Theme { outline: Some(Outline { color: 0xff0000, width: 5.0 }), ..plain };
        let c = effect_copies(&outlined, 200.0, 1000.0, 1.0);
        assert_eq!(c.len(), 8);
        assert!(c.iter().all(|(x, y, _)| ((x * x + y * y).sqrt() - 10.0).abs() < 1e-3));
    }

    #[test]
    fn faded_copies_cover_what_the_rest_stack_would() {
        // (rest alpha, copies): a hard shadow, a soft one's five, an outline's eight.
        let soft = 1.0 - (1.0f32 - 0.6).powf(0.2);
        for (a, n) in [(0.6, 1), (soft, 5), (1.0, 8)] {
            let rest = 1.0 - (1.0 - a).powi(n);
            assert_eq!(faded_copy(a, n, 1.0), a, "unchanged at rest");
            // Where all overlap, the stack under half-faded text covers its rest strength at p²
            // (GPUI multiplies p into each copy), never more than the text itself.
            for p in [0.1, 0.3, 0.5] {
                let each = faded_copy(a, n, p) * p;
                let stack = 1.0 - (1.0 - each).powi(n);
                assert!((stack - rest * p * p).abs() < 1e-4, "{a} x{n} at {p}: {stack}");
            }
            let alphas: Vec<f32> = (1..=100).map(|i| faded_copy(a, n, i as f32 / 100.0)).collect();
            assert!(alphas.iter().all(|&x| (0.0..=1.0).contains(&x)), "{a} x{n}");
            assert!(alphas.windows(2).all(|w| w[0] <= w[1] + 1e-6), "{a} x{n}");
            assert!(faded_copy(a, n, 0.998) * 0.998 > a * 0.98, "{a} x{n}");
        }
        // Copies at their rest alpha would sum to 73% under 15% text.
        assert!(1.0 - (1.0 - faded_copy(1.0, 8, 0.15) * 0.15).powi(8) < 0.03);
        let outlined = Theme { outline: Some(Outline::default()), shadow: None, ..Theme::default() };
        assert!(effect_copies(&outlined, 100.0, 1000.0, 0.0).is_empty());
    }

    #[test]
    fn only_real_background_changes_fade_the_background() {
        let theme = Arc::new(Theme { background: Background::Video("/m/loop.mp4".into()), ..Theme::default() });
        let slide = |text: &str| Live { text: text.into(), theme: theme.clone(), ..Live::default() };
        assert_eq!(fades(&slide("one"), &slide("two")), (true, false));
        assert_eq!(fades(&slide("one"), &slide("")), (true, false));
        assert_eq!(fades(&slide("one"), &Live { black: true, ..slide("one") }), (false, false));
        let bold = Live { theme: Arc::new(Theme { id: 2, bold: false, ..(*theme).clone() }), ..slide("one") };
        assert_eq!(fades(&slide("one"), &bold), (true, false));
        let dimmed = Live { theme: Arc::new(Theme { id: 2, dim: 0.5, ..(*theme).clone() }), ..slide("one") };
        assert_eq!(fades(&slide("one"), &dimmed), (true, true));
        let plain = Live { theme: Arc::new(Theme { id: 2, ..Theme::default() }), ..slide("one") };
        assert_eq!(fades(&slide("one"), &plain), (true, true));
    }

    #[test]
    fn editing_the_theme_on_screen_repaints_at_once() {
        let theme = |edit: fn(&mut Theme)| {
            let mut t = Theme { id: 4, ..Theme::default() };
            edit(&mut t);
            Arc::new(t)
        };
        let slide = |text: &str, theme: &Arc<Theme>| Live { text: text.into(), theme: theme.clone(), ..Live::default() };
        let (saved, bigger, dimmed) = (theme(|_| {}), theme(|t| t.max_text_size = 12.0), theme(|t| t.dim = 0.4));
        assert_eq!(fades(&slide("one", &saved), &slide("one", &bigger)), (false, false));
        assert_eq!(fades(&slide("one", &saved), &slide("one", &dimmed)), (false, false));
        let black = Live { black: true, ..slide("one", &bigger) };
        assert_eq!(fades(&slide("one", &saved), &black), (false, false));
        assert_eq!(fades(&slide("one", &saved), &slide("two", &bigger)), (true, false));
        let other = Arc::new(Theme { id: 5, dim: 0.4, ..Theme::default() });
        assert_eq!(fades(&slide("one", &saved), &slide("one", &other)), (true, true));
    }

    #[test]
    fn countdown_ticks_without_a_fade() {
        let now = std::time::Instant::now();
        let end = Some(now);
        let clock = |text: &str| Live { text: text.into(), caption: "Starts in".into(), countdown: end, ..Live::default() };
        assert_eq!(fades(&clock("4:59"), &clock("4:58")), (false, false));
        assert_eq!(fades(&Live { countdown: None, ..clock("4:59") }, &clock("4:59")), (true, false));
        assert_eq!(fades(&clock("0:00"), &Live { countdown: None, ..clock("Hello") }), (true, false));
        let other = Some(now + std::time::Duration::from_secs(1));
        assert_eq!(fades(&clock("4:59"), &Live { countdown: other, ..clock("4:58") }), (true, false));
    }

    #[test]
    fn layers_never_fade_the_text() {
        use crate::layers::{Layers, Message, MessageStyle, Overlay};
        let slide = |text: &str, layers: Layers| Live { text: text.into(), layers, ..Live::default() };
        let since = std::time::Instant::now();
        let message = Some(Arc::new(Message { text: "Car GBX 123".into(), style: MessageStyle::default(), since }));
        let shown = Layers { message, overlay: Some(Arc::new(Overlay::default())), ..Layers::default() };
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", shown.clone())), (false, false));
        assert_eq!(fades(&slide("one", shown.clone()), &slide("one", Layers::default())), (false, false));
        let bare = Layers { hide_background: true, ..Layers::default() };
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", bare.clone())), (false, true));
        assert_eq!(fades(&slide("one", bare.clone()), &slide("one", Layers::default())), (false, true));
        assert_eq!(fades(&slide("one", shown.clone()), &slide("two", shown)), (true, false));
    }

    #[test]
    fn only_outputs_and_live_play_videos_and_thumbnails_open_no_player() {
        assert!(Motion::Full.plays() && Motion::Full.every().is_zero() && !Motion::Full.still(0));
        assert!(Motion::Plane.plays() && Motion::Plane.every().is_zero() && !Motion::Plane.still(0) && !Motion::Plane.still(7));
        assert!(Motion::Under.plays() && Motion::Under.every().is_zero() && !Motion::Under.still(0) && !Motion::Under.still(7));
        assert!(Motion::Preview.plays() && Motion::Preview.every() >= Duration::from_millis(60) && !Motion::Preview.still(0));
        assert!(!Motion::Still.plays() && Motion::Still.still(0) && Motion::Still.still(7));
        assert!(!Motion::Next.plays() && Motion::Next.still(0) && !Motion::Next.still(7));
    }

    #[test]
    fn captions_never_crossfade() {
        use crate::layers::{CaptionStyle, Captions, Layers};
        let said = |previous: &str, current: &str| Layers {
            captions: Some(Arc::new(Captions { previous: previous.into(), current: current.into(), style: CaptionStyle::default() })),
            ..Layers::default()
        };
        let slide = |text: &str, layers: Layers| Live { text: text.into(), layers, ..Live::default() };
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", said("", "grace"))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("one", said("", "grace and"))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace and")), &slide("one", said("grace and", ""))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("one", Layers::default())), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("two", said("", "grace"))), (true, false));
    }
}
