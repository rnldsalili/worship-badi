//! What is on screen: shared live state, the projection window, and the slide renderer
//! used by both the output window and the operator's preview.
use crate::layers::{self, Layers, Message};
use crate::media::{self, Shown};
use crate::theme::{Background, CaptionPosition, HAlign, Theme, TransitionStyle, VAlign};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Starts a line of `Live.text` in the second language (a song's translation, a passage's second
/// translation): drawn under the line above in the theme's secondary style, and fitted with it.
pub const SECONDARY: char = '\u{1f}';

/// `text` as the operator reads it in lists: second-language lines without their mark.
pub fn plain_text(text: &str) -> String {
    text.replace(SECONDARY, "")
}

/// What the output shows. Empty `text` = cleared: caption and footer hidden, background kept.
#[derive(Clone, Default, PartialEq)]
pub struct Live {
    pub text: SharedString,
    /// Reference under the text, e.g. "John 3:16 (KJV)".
    pub caption: SharedString,
    /// Small copyright line at the bottom of the screen.
    pub footer: SharedString,
    /// The item's footer, on each of its slides: one keeps its room even when only the first slide draws it, so the
    /// text stays put between slides, and people's phones show it under every slide ([wire](crate::remote::wire)).
    pub item_footer: SharedString,
    /// Every slide of the current item (a song). With the theme's `one_size` the font size fits the
    /// largest of them, so it doesn't jump between slides. Empty = fit `text` alone.
    pub group: Arc<[SharedString]>,
    /// Prose (a Bible passage): its line breaks are not the author's, so it wraps whenever that sets it bigger, and a
    /// look may give it a theme of its own. Kept when the text is cleared: its background stays up.
    pub prose: bool,
    /// The slide text takes at most this many rows, a second language's counted apart; 0 = any number. Only a
    /// look sets it (`Look::apply`, which joins the lines of `text` and `group` to as many): a slide never has one.
    pub rows: u8,
    /// How it looks: text style, layout and background.
    pub theme: Arc<Theme>,
    /// Fade everything, background included, to black.
    pub black: bool,
    /// When a running countdown reaches 0:00. The operator rewrites `text` as it ticks.
    pub countdown: Option<Instant>,
    /// The projector test pattern instead of the text, caption and footer.
    pub test_pattern: bool,
    /// Audience message, corner overlay, captions and Clear background: kept across slide changes,
    /// hidden by the test pattern (message, overlay, captions) and by Black ([layers](crate::layers)).
    pub layers: Layers,
    /// A media-bin image, PDF page or video covering the background and text; it comes and goes
    /// with the text's fade. Only the output plays a video's sound ([media](crate::media)).
    pub media: Option<Arc<Shown>>,
}

pub struct OutputView {
    shown: Live,
    /// When `shown` started coming in (None = it is in place), and how strong its caption and footer
    /// already were (`Moment::arriving`).
    arriving: Option<(Instant, [f32; 2])>,
    /// Slides on their way out, oldest first, each from where it had got to and on its own clock.
    leaving: Vec<Leaving>,
    /// The background being faded out (None = Clear background's black), and when. Only set when
    /// the background changes, so stepping through slides never restarts or flickers it.
    prev_bg: Option<(Option<Arc<Theme>>, Instant)>,
    /// The media being faded out (None = there was none), and when. Only set when the media changes,
    /// so a change over the same picture or video never dips it.
    prev_media: Option<(Option<Arc<Shown>>, Instant)>,
    /// When the media last changed: a new picture holds the old one up until it is ready, not past
    /// `PICTURE_WAIT` from here.
    media_changed: Instant,
    /// The audience message being faded out (None = there was none), and when.
    prev_message: Option<(Option<Arc<Message>>, Instant)>,
    /// Black overlay level when `black` last changed, and when.
    black_fade: Option<(f32, Instant)>,
    /// No background at all, not even black: a Transparent look's clear window.
    clear: bool,
    /// Where the app can't place windows, what the operator moves and fills it with.
    by_hand: Option<ByHand>,
    /// The text, message and captions as views of their own, made at the first draw.
    parts: Option<Parts>,
    /// The `Live` entity that feeds this output, which names it in `Cued`.
    feed: EntityId,
}

/// Parts of an output that GPUI draws again only when the output notifies them (a change they show)
/// or while they move, and otherwise reuses: a video, ticker or caption frame doesn't rebuild the
/// slide text and its shadow and outline copies.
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
        // A new cue is laid out unseen (`Part::render`), so Go finds its lines shaped and its glyphs drawn.
        let text = parts.text.downgrade();
        cx.observe_global::<Cued>(move |_, cx| _ = text.update(cx, |_, cx| cx.notify())).detach();
        parts
    }
}

struct Part {
    kind: PartKind,
    view: WeakEntity<OutputView>,
}

/// What Go shows next on one output, through its look (`cue`).
#[derive(PartialEq)]
pub struct Cue {
    /// The `Live` entity that feeds the output (`OutputView::feed`).
    feed: EntityId,
    /// What was up on that output when the cue was made (`standing`). Once another slide is up the cue is an old one,
    /// so it is not laid out in that slide's first frame, its transition or its last frame.
    over: SharedString,
    next: Live,
}

impl Cue {
    pub fn new(feed: &Entity<Live>, next: Live, cx: &App) -> Self {
        Self { feed: feed.entity_id(), over: standing(feed.read(cx)), next }
    }

    /// Whether the output fed by `feed` has this to lay out while `shown` is up, at rest.
    fn fits(&self, feed: EntityId, shown: &Live) -> bool {
        self.feed == feed && self.over == standing(shown) && self.next.text != shown.text
    }
}

/// The text of `live`, but not a countdown's: each tick would make the cue an old one.
fn standing(live: &Live) -> SharedString {
    if live.countdown.is_some() { SharedString::default() } else { live.text.clone() }
}

struct Cued(Vec<Cue>);

impl Global for Cued {}

/// Each output lays its cue's text out unseen, so the first frame of Go finds its lines shaped and its glyphs drawn
/// instead of making them, which cost a slide never shown before 5 to 15 ms. Called while nothing moves
/// (`Operator::look_ahead`): the layout costs the output a frame.
pub fn cue(cues: Vec<Cue>, cx: &mut App) {
    if cx.try_global::<Cued>().map_or(!cues.is_empty(), |c| c.0 != cues) {
        cx.set_global(Cued(cues));
    }
}

#[derive(Clone, Copy)]
enum PartKind {
    /// The slides leaving, then the one shown.
    Text,
    /// The audience message, fading in over the one it replaces.
    Message,
    /// Live captions, past a message band on their edge.
    Captions,
}

/// A slide on its way out (`OutputView::leaving`).
struct Leaving {
    live: Live,
    /// How it stood when it was replaced; its `gone` runs from `start` over `length`.
    moment: Moment,
    start: Instant,
    length: Duration,
}

/// At most this many slides leave at once. Stepping faster drops the oldest, by then all but gone.
const LEAVING: usize = 3;

/// The black overlay's fade. Text and backgrounds take their theme's `transition`.
const FADE: Duration = Duration::from_millis(400);
/// The longest a new picture not yet decoded sharp holds the old media up (`media::ready`).
const PICTURE_WAIT: Duration = Duration::from_secs(1);

impl OutputView {
    /// Draws `live`, which the operator feeds through this output's look ([outputs](crate::outputs)).
    /// `sound`: this output plays a media video's sound; only one output may. `clear`: draw no
    /// background, for a window opened transparent.
    pub fn new(live: Entity<Live>, sound: bool, clear: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&live, move |this, live, cx| {
            let new = live.read(cx).clone();
            if new == this.shown {
                return;
            }
            let now = Instant::now();
            let (text, background) = fades(&this.shown, &new);
            if background {
                this.prev_bg = Some((backdrop(&this.shown), now));
            }
            if new.media != this.shown.media {
                this.prev_media = Some((this.shown.media.clone(), now));
                this.media_changed = now;
                media::on_air(cx.entity_id(), new.media.clone(), cx);
            }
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
                crate::video::set_sound(self::sound(&new), cx);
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
            cx.notify();
        })
        .detach();
        let (shown, feed) = (live.read(cx).clone(), live.entity_id());
        let view = cx.entity_id();
        media::on_air(view, shown.media.clone(), cx);
        cx.on_release(move |_, cx| media::output_closed(view, cx)).detach();
        // Closing the output silences a media video; the previews never play sound.
        if sound {
            cx.on_release(|_, cx| crate::video::set_sound(None, cx)).detach();
            crate::video::set_sound(self::sound(&shown), cx);
        }
        Self {
            shown,
            arriving: None,
            leaving: vec![],
            prev_bg: None,
            prev_media: None,
            media_changed: Instant::now(),
            prev_message: None,
            black_fade: None,
            clear,
            by_hand: None,
            parts: None,
            feed,
        }
    }

    /// An output the operator drags onto its display and fills ([`ByHand`]).
    pub fn placed_by_hand(self, by_hand: ByHand) -> Self {
        Self { by_hand: Some(by_hand), ..self }
    }

    /// How the shown slide stands now: coming in, or in place.
    fn arrival(&self, reduce_motion: bool) -> Moment {
        let style = motion(self.shown.theme.transition_style, reduce_motion);
        match self.arriving {
            Some((start, from)) => Moment::arriving(style, progress(start, transition(&self.shown.theme)), from),
            None => Moment { style, ..Moment::REST },
        }
    }

    /// `new`'s text replaces the shown slide's: that one leaves from where it had got to, in `new`'s
    /// style and length, and a caption or footer `new` holds carries on at the strength it had.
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

    /// 0 = no black overlay, 1 = all black.
    fn black_level(&self) -> f32 {
        let target = if self.shown.black { 1.0 } else { 0.0 };
        match self.black_fade {
            Some((from, start)) => from + (target - from) * ease_in_out(progress(start, FADE)),
            None => target,
        }
    }
}

/// How far a fade of length `fade` that began at `start` has got, 0 to 1. Fades play under Reduce
/// Motion too; only movement stops (`motion`).
pub fn progress(start: Instant, fade: Duration) -> f32 {
    fraction(start.elapsed(), fade)
}

/// `elapsed` as a share of `fade`, at most 1. A zero-length fade is a cut: done at once.
fn fraction(elapsed: Duration, fade: Duration) -> f32 {
    if fade.is_zero() { 1.0 } else { (elapsed.as_secs_f32() / fade.as_secs_f32()).min(1.0) }
}

/// Transition length for text and backgrounds coming in with `theme`; the Cut style is zero.
pub fn transition(theme: &Theme) -> Duration {
    match theme.transition_style {
        TransitionStyle::Cut => Duration::ZERO,
        _ => Duration::from_millis(theme.transition_ms.into()),
    }
}

/// The style a transition is drawn in: under Reduce Motion nothing moves, so the moving styles
/// crossfade (a zero length still cuts).
fn motion(style: TransitionStyle, reduce_motion: bool) -> TransitionStyle {
    match style {
        TransitionStyle::Slide | TransitionStyle::Zoom | TransitionStyle::Rise if reduce_motion => TransitionStyle::Fade,
        style => style,
    }
}

/// How far Slide moves the text, and Rise each line, as shares of the screen height.
const SLIDE: f32 = 0.06;
const RISE: f32 = 0.03;
/// The text size Zoom starts at, and the old text's size as it leaves, as shares of its own.
const ZOOM: f32 = 0.92;
const ZOOM_OUT: f32 = 1.04;
/// Zoom's sizes keep to a grid of this many steps per size, so a zoom draws at most 25 sizes
/// (0.92 to 1.04 in 0.5% steps), the same ones every time: glyphs are rasterised once per fitted size.
const ZOOM_STEPS: f32 = 200.0;
/// The old text is gone by this share of the length. The new text comes in from the start, so
/// the first words show at once; the old drops away fast under it, so the two are never both
/// strongly visible.
const LEAVE: f32 = 0.25;

/// A slide partway through a text transition (`fades` decides whether there is one; this says how
/// it looks): how far it has come in and how far it has gone out, each 0 to 1 of its transition
/// (not eased). A slide that is replaced before it is fully in leaves from where it got to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    /// The style it came in with (its own theme's), and how far it got.
    style: TransitionStyle,
    t: f32,
    /// The style it goes out in (the next slide's), and how far it has gone: 0 = it stays.
    out: TransitionStyle,
    gone: f32,
    /// How strong its caption and footer are before `gone` takes them away.
    caption: f32,
    footer: f32,
}

/// Where slide text is drawn: opacity, offset below its place (share of screen height; negative =
/// above) and text size as a share of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    opacity: f32,
    rise: f32,
    scale: f32,
}

impl Moment {
    /// Text at rest, as every preview draws it.
    const REST: Moment =
        Moment { style: TransitionStyle::Fade, t: 1.0, out: TransitionStyle::Fade, gone: 0.0, caption: 1.0, footer: 1.0 };

    /// A slide coming in `t` of the way in `style`. `from`: how strong its caption and footer already
    /// were (1 = the slide before had the same one in the same place, `holds`), so they never dip.
    fn arriving(style: TransitionStyle, t: f32, from: [f32; 2]) -> Moment {
        let come = settle(Moment { t, ..Moment::REST }.came());
        let [caption, footer] = from.map(|f| f + (1.0 - f) * come);
        Moment { style, t, caption, footer, ..Moment::REST }
    }

    /// How far it has come in, 0 to 1 (not eased): from the start of the transition.
    fn came(self) -> f32 {
        self.t.clamp(0.0, 1.0)
    }

    /// How far it has gone out, 0 to 1 (not eased): done by `LEAVE`.
    fn went(self) -> f32 {
        (self.gone / LEAVE).min(1.0)
    }

    /// What going out leaves of its opacity: it drops at once, then tails off.
    fn left(self) -> f32 {
        (1.0 - self.went()).powi(2)
    }

    /// The test pattern only fades, whatever the style.
    fn fade(self) -> f32 {
        settle(self.came()) * self.left()
    }

    /// Rise draws each line on its own while it plays.
    fn by_line(self) -> bool {
        self.style == TransitionStyle::Rise && self.t < 1.0
    }

    /// Line `line` of `lines` of slide text (the whole block for every style but Rise: 0 of 1): how
    /// far it came in, then how far it has gone out.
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

/// Easing for text coming in: fast, then settling gently.
fn settle(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// Which of the caption and footer `new` takes over from `old` unchanged, in the same place and
/// style: they stay at full strength rather than fading against themselves.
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

/// Whether the text box leaves room at the bottom for a footer.
pub fn footer_room(live: &Live) -> bool {
    !live.item_footer.is_empty() || !live.footer.is_empty()
}

/// How far line `line` of `lines` has risen at `t`: each starts a small stagger after the one above
/// and the last ends at 1, so the whole slide still takes the theme's length.
fn line_progress(t: f32, line: usize, lines: usize) -> f32 {
    let gaps = lines.saturating_sub(1) as f32;
    let stagger = if gaps > 0.0 { (0.5 / gaps).min(0.15) } else { 0.0 };
    ((t - stagger * line as f32) / (1.0 - stagger * gaps)).clamp(0.0, 1.0)
}

/// Which layers crossfade going from `old` to `new`: (text, background). The background only
/// when it really changes (Clear background included), so stepping through slides never restarts
/// a video. A countdown ticking changes its digits without a fade. A message or overlay change
/// leaves the text alone: the message fades on its own. An edit to the theme on screen (the same
/// theme, the same slide: Settings → Themes) repaints at once, rather than fading at every step
/// of a slider.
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

/// The media video whose sound the output plays: the one on screen, unless Black is on.
fn sound(live: &Live) -> Option<(&std::path::Path, u64)> {
    live.media.as_deref().filter(|_| !live.black).and_then(Shown::sound)
}

/// The background behind the text: the theme's, or None for Clear background's black.
fn backdrop(live: &Live) -> Option<Arc<Theme>> {
    (!live.layers.hide_background).then(|| live.theme.clone())
}

/// The videos `live` plays, as `video::media_video` takes them (path, take, plays again): its
/// background's, the shared looping take 0, and its media's.
fn videos(live: &Live) -> impl Iterator<Item = (&std::path::Path, u64, bool)> {
    background_video(live).into_iter().chain(live.media.as_deref().and_then(Shown::video))
}

fn background_video(live: &Live) -> Option<(&std::path::Path, u64, bool)> {
    match &live.theme.background {
        Background::Video(path) if !live.layers.hide_background => Some((path.as_path(), 0, true)),
        _ => None,
    }
}

/// Whether `live`'s media covers its background: `media::render` fills the whole frame, opaque
/// (black round a letterboxed picture, black while a PDF page renders), so the background isn't
/// built. Its video plays on undrawn (`video::keep`), as under Black, so it is where it should be
/// when the media goes.
fn under_media(live: &Live, motion: Motion, window: &mut Window, cx: &mut App) -> bool {
    if live.media.is_none() {
        return false;
    }
    if motion.plays()
        && let Some((path, take, repeat)) = background_video(live)
    {
        crate::video::keep(path, take, repeat, window, cx);
    }
    true
}

/// While Black covers `live`: its videos play on, silent and undrawn (`video::keep`), so they are where
/// they should be when it lifts, rather than dropped as unseen and started over.
fn keep_videos(live: &Live, window: &mut Window, cx: &mut App) {
    for (path, take, repeat) in videos(live) {
        crate::video::keep(path, take, repeat, window, cx);
    }
}

/// One layer of a media change: a picture or video, or what shows where there is none.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sheet<'a> {
    Media(&'a Shown),
    /// The background, drawn again to fade over a video.
    Backdrop,
    Black,
}

/// What to draw, bottom first and at what opacity, for media `old` giving way to `new` `f` of the
/// way: the new over the old. GPUI's `surface` ignores opacity, so a video can't fade: it goes
/// underneath while what it replaces fades off it, and video to video dips through black. `bare`
/// is what shows where there is no media and can fade: None in a clear window.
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

/// `render_background` of `theme`, or plain black for None.
fn render_backdrop(theme: Option<&Theme>, motion: Motion, window: &mut Window, cx: &mut App) -> Div {
    match theme {
        Some(theme) => render_background(theme, motion, window, cx),
        None => div().size_full().bg(black()),
    }
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.draw(window, cx);
        match &self.by_hand {
            Some(by_hand) => by_hand.decorate(drawn, window),
            None => drawn.into_any_element(),
        }
    }
}

impl OutputView {
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let size = window.viewport_size();
        // The incoming slide's theme sets the length.
        let fade = transition(&self.shown.theme);
        let bg_t = self.prev_bg.as_ref().map_or(1.0, |(_, start)| progress(*start, fade));
        let message_t = self.prev_message.as_ref().map_or(1.0, |(_, start)| progress(*start, FADE));
        let black_level = self.black_level();
        if bg_t >= 1.0 {
            self.prev_bg = None;
        }
        let px = (f32::from(size.width) * window.scale_factor(), f32::from(size.height) * window.scale_factor());
        media::output_drawn(cx.entity_id(), px, cx);
        // A new picture not decoded sharp for this output yet (a slide that wasn't cued): the old media
        // stays fully up until it is, rather than fading to black or a soft copy. Drawn unseen meanwhile,
        // it asks for its decode.
        if let Some((_, start)) = &mut self.prev_media
            && self.media_changed.elapsed() < PICTURE_WAIT
            && self.shown.media.as_deref().is_some_and(|m| !media::ready(m, px, cx))
        {
            *start = Instant::now();
        }
        let media_t = self.prev_media.as_ref().map_or(1.0, |(_, start)| progress(*start, fade));
        if media_t >= 1.0 {
            self.prev_media = None;
        }
        self.leaving.retain(|l| progress(l.start, l.length) < 1.0);
        let new = self.arrival(cx.reduce_motion());
        if new.t >= 1.0 {
            self.arriving = None;
        }
        if message_t >= 1.0 {
            self.prev_message = None;
        }
        if self.black_fade.is_some_and(|(_, start)| progress(start, FADE) >= 1.0) {
            self.black_fade = None;
        }

        let layer = |el: Div| el.absolute().inset_0();
        let root = div().size_full().relative().overflow_hidden().when(!self.clear, |d| d.bg(black()));
        // All black: nothing underneath shows, so none of it is built (and a ticker asks for no frames);
        // its videos play on undrawn, so they are where they should be when Black lifts.
        if self.shown.black && self.black_fade.is_none() {
            crate::qa::frame(false, cx);
            keep_videos(&self.shown, window, cx);
            return root.child(layer(div().bg(black())));
        }
        let moving = self.arriving.is_some() || !self.leaving.is_empty();
        let fading = self.prev_bg.is_some() || self.prev_media.is_some() || self.prev_message.is_some();
        let animating = moving || fading || self.black_fade.is_some();
        if animating {
            window.request_animation_frame();
        }
        crate::qa::frame(animating, cx);

        let shown_bg = backdrop(&self.shown);
        let video = |t: &Option<Arc<Theme>>| t.as_ref().is_some_and(|t| t.background.is_video());
        // The new background fades in over the old one. A video ignores opacity (GPUI's `surface`, or
        // the layer under the window, `video::video_plane`), so it can't fade: it goes underneath
        // while the old background fades out instead, and video to video dips through black.
        let root = match &self.prev_bg {
            // A clear look's background never changes (`Look::apply`), so it never fades either.
            _ if self.clear => root,
            // Media at rest hides the background, fading or not; while it comes or goes, it shows.
            _ if self.prev_media.is_none() && under_media(&self.shown, Motion::Plane, window, cx) => root,
            None => root.child(layer(render_backdrop(shown_bg.as_deref(), Motion::Plane, window, cx))),
            Some((old, _)) => {
                let new_bg = layer(render_backdrop(shown_bg.as_deref(), Motion::Plane, window, cx));
                let fade = ease_in_out(bg_t);
                let old_bg = layer(render_backdrop(old.as_deref(), Motion::Plane, window, cx));
                if !video(&shown_bg) {
                    root.child(old_bg).child(new_bg.opacity(fade))
                } else if !video(old) {
                    root.child(new_bg).child(old_bg.opacity(1.0 - fade))
                } else {
                    root.child(new_bg).child(layer(div().bg(black())).opacity(1.0 - fade))
                }
            }
        };
        // Media crossfades over the background like a background, under all the text, which moves by
        // the incoming theme's style.
        let new_media = self.shown.media.as_deref();
        let sheets = match &self.prev_media {
            Some((old, _)) => {
                let bare = match () {
                    _ if self.clear => None,
                    _ if video(&shown_bg) => Some(Sheet::Black),
                    _ => Some(Sheet::Backdrop),
                };
                media_change(old.as_deref(), new_media, ease_in_out(media_t), bare)
            }
            None => new_media.map(|m| (Sheet::Media(m), 1.0)).into_iter().collect(),
        };
        let mut root = root;
        for (sheet, opacity) in sheets {
            let drawn = match sheet {
                Sheet::Media(m) => media::render(m, size, Motion::Plane, window, cx),
                Sheet::Backdrop => render_backdrop(shown_bg.as_deref(), Motion::Plane, window, cx),
                Sheet::Black => div().size_full().bg(black()),
            };
            root = root.child(layer(drawn).opacity(opacity));
        }
        let parts = self.parts.get_or_insert_with(|| Parts::new(cx));
        let part = |part: &Entity<Part>| layer(div().child(part.clone().cached(StyleRefinement::default().size_full())));
        // The text, then the overlay, the message and the captions (never faded: they change word by
        // word); the test pattern hides those three.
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
                root.children(cue.map(|c| layer(render_text_at(&c.next, size, window, Moment::REST)).opacity(0.)))
                    .children(this.leaving.iter().map(|l| {
                        let moment = Moment { gone: progress(l.start, l.length), ..l.moment };
                        layer(render_text_at(&l.live, size, window, moment))
                    }))
                    .child(layer(render_text_at(&this.shown, size, window, new)))
            }
            PartKind::Message => {
                let t = this.prev_message.as_ref().map_or(1.0, |(_, start)| progress(*start, FADE));
                if t < 1.0 {
                    window.request_animation_frame();
                }
                let (fade, old) = (ease_in_out(t), this.prev_message.as_ref().and_then(|(old, _)| old.as_ref()));
                let new = this.shown.layers.message.as_ref();
                root.children(old.map(|m| layer(layers::render_message(m, size, window, cx)).opacity(1.0 - fade)))
                    .children(new.map(|m| layer(layers::render_message(m, size, window, cx)).opacity(fade)))
            }
            PartKind::Captions => {
                let l = &this.shown.layers;
                let captions = l.captions.as_ref();
                root.children(captions.map(|c| layer(layers::render_captions(c, l.message.as_deref(), size, window, cx))))
            }
        }
    }
}

/// What a projection window gets where the app can't place it (`platform::places_windows` false: GNOME,
/// X11): it opens as an ordinary window wherever the desktop puts it, usually on the operator's screen.
/// While windowed, a bar along its top to drag it by says where it goes, with *Fill screen*; filled, it
/// shows nothing extra but, while it has the focus, how to leave. A double-click or F11 fills it or
/// leaves; Esc leaves. Filling from the window hands the focus back to the operator's window. Shared by
/// the outputs and the stage display ([rendering](../docs/agents/rendering.md#projector-window)).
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
        // The hint for leaving shows only while the window has the focus.
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        Self { to, operator, focus }
    }

    /// `drawn` with the bar (windowed) or the hint (filled and focused), and the window's keys.
    pub fn decorate(&self, drawn: Div, window: &Window) -> AnyElement {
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
                        .primary()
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

/// Caption and footer line height.
const LINE_HEIGHT: f32 = 1.2;

/// How a slide draws its videos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// They play: the stage display, editors.
    Full,
    /// They play, a background on the OS's own layer where there is one (`video::video_plane`): the output.
    Plane,
    /// They play at about 15 frames a second (`PREVIEW_EVERY`): the operator's LIVE preview.
    Preview,
    /// Each shows its first frame (`media::poster`), but a media video's own take, cued paused on its first frame so
    /// Go starts it at once, is drawn as it is: NEXT.
    Next,
    /// Each shows its first frame: thumbnails. No player is opened for them.
    Still,
}

/// How often the LIVE preview's video is redrawn: about 15 frames a second, as Windows and Linux redraw small copies.
const PREVIEW_EVERY: Duration = Duration::from_millis(66);

impl Motion {
    /// Its videos play (or are kept playing under Black or media).
    fn plays(self) -> bool {
        matches!(self, Motion::Full | Motion::Plane | Motion::Preview)
    }

    /// How often a playing video is redrawn at most.
    pub fn every(self) -> Duration {
        if self == Motion::Preview { PREVIEW_EVERY } else { Duration::ZERO }
    }

    /// Whether a video's showing `take` shows its poster rather than its player.
    pub fn still(self, take: u64) -> bool {
        self == Motion::Still || (self == Motion::Next && take == 0)
    }
}

/// A whole slide (background, media, text, overlay, message, captions and the black overlay) sized to fit `size`.
/// Everything is a proportion of `size`, so the operator's small previews look exactly like the
/// output. Thumbnails and NEXT pass slides with no layers.
pub fn render_slide(live: &Live, size: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
    render_slide_as(live, size, Motion::Full, window, cx)
}

/// `render_slide` with its videos drawn as `motion` says.
pub fn render_slide_as(live: &Live, size: Size<Pixels>, motion: Motion, window: &mut Window, cx: &mut App) -> Div {
    let slide = div().size_full().relative().overflow_hidden();
    // Black covers it all: only black is built, and its videos play on, as on the output.
    if live.black {
        if motion.plays() {
            keep_videos(live, window, cx);
        }
        return slide.child(div().absolute().inset_0().bg(black()));
    }
    slide
        .when(!under_media(live, motion, window, cx), |d| {
            d.child(render_backdrop(backdrop(live).as_deref(), motion, window, cx).absolute().inset_0())
        })
        .children(live.media.as_ref().map(|m| media::render(m, size, motion, window, cx).absolute().inset_0()))
        .child(render_text(live, size, window).absolute().inset_0())
        .when(!live.test_pattern, |d| {
            let overlay = live.layers.overlay.as_ref().map(|o| layers::render_overlay(o, size));
            let message = live.layers.message.as_ref().map(|m| layers::render_message(m, size, window, cx));
            let captions = live.layers.captions.as_ref().map(|c| {
                layers::render_captions(c, live.layers.message.as_deref(), size, window, cx)
            });
            d.children(overlay.into_iter().chain(message).chain(captions).map(|l| l.absolute().inset_0()))
        })
}

/// The theme editor's Preview: `new`'s text coming in over `old`'s, `t` of the way (0 to 1, not
/// eased), on `new`'s background. Slides with no layers or media, like the editor's samples.
pub fn render_transition(old: &Live, new: &Live, t: f32, size: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
    let style = motion(new.theme.transition_style, cx.reduce_motion());
    let held = holds(old, new);
    let [caption, footer] = held.map(|held| f32::from(!held));
    let leaving = Moment { out: style, gone: t, caption, footer, ..Moment::REST };
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .child(render_backdrop(backdrop(new).as_deref(), Motion::Full, window, cx).absolute().inset_0())
        .child(render_text_at(old, size, window, leaving).absolute().inset_0())
        .child(render_text_at(new, size, window, Moment::arriving(style, t, held.map(f32::from))).absolute().inset_0())
}

/// The theme's background colour, image or video (scaled to cover, cropped; drawn as `motion` says) and its dim.
pub fn render_background(theme: &Theme, motion: Motion, window: &mut Window, cx: &mut App) -> Div {
    let base = div().size_full().relative().overflow_hidden();
    let media = match &theme.background {
        Background::Color(color) => return base.bg(Hsla::from(rgb(*color))),
        Background::Image(path) => media::picture(path.clone(), ObjectFit::Cover).into_any_element(),
        Background::Video(path) if motion.still(0) => media::poster(path, ObjectFit::Cover, window, cx),
        Background::Video(path) if motion == Motion::Full => crate::video::video_layer(path, window, cx),
        Background::Video(path) if motion == Motion::Plane => crate::video::video_plane(path, window, cx),
        Background::Video(path) => crate::video::media_video(path, 0, true, ObjectFit::Cover, motion.every(), window, cx),
    };
    base.bg(black())
        .child(div().absolute().inset_0().child(media))
        .when(theme.dim > 0.0, |d| d.child(div().absolute().inset_0().bg(black().opacity(theme.dim.min(1.0)))))
}

/// The slide text, caption and footer on a transparent layer, styled and placed by the theme.
pub fn render_text(live: &Live, size: Size<Pixels>, window: &mut Window) -> Div {
    render_text_at(live, size, window, Moment::REST)
}

/// `render_text` partway through a transition: the slide text takes the style's pose, the caption,
/// footer and test pattern only fade.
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

/// A line's width in px in a font at a size, as the fit asks for it.
fn line_width(window: &Window) -> impl Fn(&str, &Font, f32) -> f32 {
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

/// Where the slide text's box sits on a screen `w`×`h` px, in px: side and top margins, the room
/// at the bottom (a footer's included), and the caption's size and the height it takes.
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

/// How the slide text is set on a screen: its size in px, and the text as drawn, in the theme's case and with each
/// line that wraps cut into rows (`balanced`).
#[derive(Clone, Debug, PartialEq)]
struct Fit {
    size: f32,
    text: SharedString,
    /// The size as a share of the screen's height, before `fit_text` shrinks it for a small screen's wider letters.
    share: f32,
}

impl Fit {
    /// See `too_small`.
    fn small(&self, t: &Theme) -> bool {
        self.share < SMALL.min(t.max_text_size / 100. * 0.999)
    }
}

/// How the slide text is set on a `w`×`h` screen (`fit_text`), worked out once app-wide: every
/// window draws on the main thread and it depends only on `FitKey`, so a repeated frame,
/// another output or a preview of the same slide costs one lookup. `width` as for `fit_text`.
fn fitted(live: &Live, (w, h): (f32, f32), width: impl Fn(&str, &Font, f32) -> f32) -> Fit {
    let key = FitKey {
        text: live.text.clone(),
        group: live.group.clone(),
        theme: live.theme.clone(),
        prose: live.prose,
        rows: live.rows,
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

/// All `fit_text` reads: the slide and its group, the whole theme (fonts, sizes, margins, outline,
/// case), whether a caption and a footer take room, prose, the most rows, and the screen size.
#[derive(PartialEq)]
struct FitKey {
    text: SharedString,
    group: Arc<[SharedString]>,
    theme: Arc<Theme>,
    prose: bool,
    rows: u8,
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

/// The size the slide text is set at on a `w`×`h` screen: the largest at which the slide, or with the
/// theme's `one_size` every slide of the group, fits the text box (`fit_font`), then shrunk by how much
/// wider the shown slide sets at that size than at 100 px; and where its long lines break, from their
/// widths at 100 px, so the same in the output and every preview. `width`: a line's width in px in a
/// font at a size.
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
    // Widths in ems of the slide text, as `ratios`'.
    let pieces = |line: &str| {
        let (mark, body) = marked(line);
        let (font, scale) = if mark.is_empty() { (&fonts[0], 1.0) } else { (&fonts[1], secondary_scale(t)) };
        Pieces::of(body, |text| width(text, font, 100.) / 100. * scale)
    };
    let fit = |text: &str, ratios: &[(f32, f32)]| {
        let lines: Vec<_> = ratios.iter().map(|(r, scale)| (r + 2.0 * outline * scale, *scale)).collect();
        // Measured only where a slide with a limit has to wrap.
        let mut measured = None;
        let within = |size: f32| {
            live.rows == 0 || {
                let lines = measured.get_or_insert_with(|| text.lines().map(|l| (l.starts_with(SECONDARY), pieces(l))).collect::<Vec<_>>());
                [false, true].iter().all(|second| {
                    let rows = lines.iter().filter(|l| l.0 == *second).map(|l| l.1.rows(text_w / size));
                    rows.sum::<Option<usize>>().is_some_and(|rows| rows <= live.rows.into())
                })
            }
        };
        fit_font(&lines, box_w, box_h, max, t.line_spacing.max(0.5), live.prose, within)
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
        // Where the only cut has a row fuller than `FULL`, up to 1.5% smaller makes room for it.
        if let Some(ems) = shown.iter().map(|l| l.0).filter(|ems| *ems * size <= text_w).reduce(f32::max) {
            size = size.min(text_w * FULL / ems);
        }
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
    Fit { size: small, text, share: size / h }
}

/// A line of slide text as its second-language mark, or "", and the rest.
fn marked(line: &str) -> (&str, &str) {
    line.split_at(if line.starts_with(SECONDARY) { SECONDARY.len_utf8() } else { 0 })
}

/// The widest a cut row may be, as a share of the text box: a fuller one GPUI may wrap again, as it shapes the text
/// a little wider at some sizes.
const FULL: f32 = 0.985;

/// A line of slide text measured where it may break.
struct Pieces {
    /// Each piece's left edge on one long line, its width without the spaces after it, and its first byte.
    at: Vec<(f32, f32, usize)>,
    /// The line's width.
    end: f32,
}

impl Pieces {
    /// `line` (without a mark) measured by `width`: a text's width, in any unit.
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

    /// The rows GPUI wraps the line into, filling each in turn, `max` wide. None: a word is wider than a row, so it
    /// breaks within one.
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

    /// `line`, which this measured, cut into as many rows as GPUI would take (`rows`) but about equally long, none of
    /// a single word where another break avoids it. None = leave it to GPUI: it fits, or holds a word wider than a row.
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

/// The font slide text is drawn and measured in.
fn slide_font(t: &Theme) -> Font {
    let family = t.font_family.trim();
    let family = if family.is_empty() { ".SystemUIFont" } else { family };
    Font {
        weight: if t.bold { FontWeight::BOLD } else { FontWeight::NORMAL },
        style: if t.italic { FontStyle::Italic } else { FontStyle::Normal },
        ..font(SharedString::from(family.to_string()))
    }
}

/// The font second-language lines are drawn and measured in.
fn secondary_font(t: &Theme) -> Font {
    Font { style: if t.italic || t.secondary_italic { FontStyle::Italic } else { FontStyle::Normal }, ..slide_font(t) }
}

/// Second-language lines' size as a share of the slide text's.
fn secondary_scale(t: &Theme) -> f32 {
    (t.secondary_size / 100.).max(0.1)
}

/// The slide text at `size` px in a box `width` px wide on a screen `h` px tall, posed by `moment`:
/// one block, or a block per line when there are second-language lines (they take their own size,
/// colour and style under the line they translate), while Rise brings the lines in one by one, or
/// while Zoom scales them.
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
    let (second, second_color) = (size * secondary_scale(t), t.secondary_color.map_or(color, |c| rgb(c).into()));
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
                let (size, color) = (at(is_second) * scale, if is_second { second_color } else { color });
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

/// `line` cut where GPUI wraps it at `size` px in `width` px. Each piece keeps the space before the
/// break, as GPUI measures it, so it aligns as it does wrapped.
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

/// `text` over its shadow and outline copies. GPUI has neither text-shadow nor text-stroke; the
/// copies share the width and inherited font, so they wrap identically. `opacity`: what the
/// elements around it fade it to (`effect_copies`).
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

/// Offset (x, y, px) and colour of each copy drawn under text of `size` px on a screen `h` px
/// tall, the text being faded to `opacity`: the shadow first, then the outline.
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

/// Each line of `text`: its width in ems of the slide text, measured (`width`) in its font of
/// `fonts` (slide text, second language) at `at` px, and its height in slide-text lines. A
/// second-language line is smaller and in its style.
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

/// Largest font size (px, at most `max`) at which lines of the given (em width, height in lines)
/// fit a `w` x `h` box, `line_height` ems apart. Keeps each line unwrapped when that is still
/// readable, else lets long lines wrap. `prose` keeps no line unwrapped for its own sake: it takes
/// whichever is bigger, so a short verse doesn't stay smaller on one line than a longer one wraps. `within`:
/// whether lines that wrap at a size keep to a look's most rows (`Live.rows`); unwrapped they always do.
fn fit_font(
    lines: &[(f32, f32)],
    w: f32,
    h: f32,
    max: f32,
    line_height: f32,
    prose: bool,
    mut within: impl FnMut(f32) -> bool,
) -> f32 {
    let n = if lines.is_empty() { 1.0 } else { lines.iter().map(|l| l.1).sum() };
    let widest = lines.iter().map(|l| l.0).fold(0.0, f32::max);
    let unwrapped = max.min(h / (n * line_height)).min(if widest > 0.0 { w / widest } else { f32::MAX });
    if !prose && unwrapped >= max.min(h / 14.0) {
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

/// A projector test pattern filling `size`, opaque: a grid of squares, circles that show the
/// aspect ratio, colour bars, grey steps and the action- and title-safe edges (93% and 90%).
/// Every size is a share of `size`, so previews match the output.
pub fn render_test_pattern(size: Size<Pixels>) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let line = (h / 540.).max(1.);
    let grey = |l: f32| Hsla { h: 0., s: 0., l, a: 1. };
    let rect = |x: f32, y: f32, bw: f32, bh: f32| div().absolute().left(px(x)).top(px(y)).w(px(bw)).h(px(bh));
    let outline = |x: f32, y: f32, bw: f32, bh: f32, color: Hsla| rect(x, y, bw, bh).border(px(line)).border_color(color);
    let circle = |cx: f32, cy: f32, r: f32| outline(cx - r, cy - r, 2. * r, 2. * r, white()).rounded_full();
    // Square cells, 16 across, lines centred on the screen.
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
        holds, line_progress, media_change, motion, plain_text, sound, standing, transition, videos,
    };
    use crate::theme::{Background, Outline, Shadow, Theme, TransitionStyle};
    use std::sync::Arc;
    use std::time::Duration;

    /// `fit_font` for lines of slide text only, of the given em widths.
    fn fit(ratios: &[f32], w: f32, h: f32, max: f32, line_height: f32) -> f32 {
        fit_font(&ratios.iter().map(|&r| (r, 1.0)).collect::<Vec<_>>(), w, h, max, line_height, false, |_| true)
    }

    #[test]
    fn second_language_lines_fit_at_their_size() {
        // Height-limited: a line and its 80% translation take 1.8 lines, not 2.
        let pair = fit_font(&[(1.0, 1.0), (0.8, 0.8)], 1600.0, 900.0, 1000.0, 1.0, false, |_| true);
        assert!((pair - 900.0 / 1.8).abs() < 0.01, "{pair}");
        assert!(pair > fit(&[1.0, 1.0], 1600.0, 900.0, 1000.0, 1.0));
        // Width-limited by a long translation, measured at its own size (its width is already scaled).
        assert!((fit_font(&[(4.0, 1.0), (8.0, 0.8)], 1600.0, 900.0, 1000.0, 1.0, false, |_| true) - 200.0).abs() < 0.01);
        // Wrapping counts each translation row at its height too, and still fits.
        let size = fit_font(&[(150.0, 1.0), (120.0, 0.8)], 1600.0, 900.0, 100.0, 1.2, false, |_| true);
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
        // Another output's; the cued slide itself; a slide gone to instead, before its own cue is made.
        assert!(!cue.fits(gpui_kit::EntityId::from(2), &slide("one")));
        assert!(!cue.fits(feed, &slide("two")) && !cue.fits(feed, &slide("three")));
        // A countdown's ticks leave its cue standing.
        let tick = |text: &str| Live { countdown: Some(std::time::Instant::now()), ..slide(text) };
        let cue = Cue { feed, over: standing(&tick("0:10")), next: slide("two") };
        assert!(cue.fits(feed, &tick("0:09")));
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
        // Done the moment it starts, never NaN.
        assert_eq!(fraction(Duration::ZERO, cut), 1.0);
        // The layers still change, so the old ones are dropped on the next frame.
        let slide = |text: &str| Live { text: text.into(), theme: Arc::new(Theme { transition_ms: 0, ..Theme::default() }), ..Live::default() };
        assert_eq!(fades(&slide("one"), &slide("two")), (true, false));
    }

    /// A slide fully in, going out `t` of the way in `style`.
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
        // Slide: in from below, out above.
        assert_eq!(poses(Slide, true), [(0.0, 0.06, 1.0), (0.875, 0.0075, 1.0), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Slide, false), [(1.0, 0.0, 1.0), (0.0, -0.06, 1.0), (0.0, -0.06, 1.0)]);
        // Zoom: grows into place (sizes on a 0.5% grid); the old text grows a little as it goes.
        assert_eq!(poses(Zoom, true), [(0.0, 0.0, 0.92), (0.875, 0.0, 0.99), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Zoom, false), [(1.0, 0.0, 1.0), (0.0, 0.0, 1.04), (0.0, 0.0, 1.04)]);
        // Rise, one line: rises a little; the old text just fades.
        assert_eq!(poses(Rise, true), [(0.0, 0.03, 1.0), (0.875, 0.0038, 1.0), (1.0, 0.0, 1.0)]);
        assert_eq!(poses(Rise, false), fade_out);
        // Only a Rise that is still coming in splits the lines; at rest nothing is posed.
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
                // Each only ever goes one way.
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
        // The same reference pinned to the bottom, over the next part of a verse, stays put.
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &pinned), &slide("b", "Jn 3:16", "", &pinned)), [true, false]);
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &pinned), &slide("b", "Jn 3:17", "", &pinned)), [false, false]);
        // Under the text it moves with the text's height, unless the text keeps to the bottom.
        let below = Arc::new(Theme::default());
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &below), &slide("b", "Jn 3:16", "", &below)), [false, false]);
        let low = Arc::new(Theme { position: VAlign::Bottom, ..Theme::default() });
        assert_eq!(holds(&slide("a", "Jn 3:16", "", &low), &slide("b", "Jn 3:16", "", &low)), [true, false]);
        // The same footer stays; another theme, a cleared slide or the footer going away fade as before.
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("b", "", "(c) 1779", &below)), [false, true]);
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("b", "", "(c) 1779", &low)), [false, false]);
        assert_eq!(holds(&slide("a", "", "(c) 1779", &below), &slide("", "", "(c) 1779", &below)), [false, false]);
        assert_eq!(holds(&slide("a", "Jn 3:16", "(c)", &pinned), &slide("b", "Jn 3:16", "", &pinned)), [false, false]);
        // Held, it starts at full strength coming in, and the old slide's copy is not drawn.
        let held = Moment::arriving(TransitionStyle::Fade, 0.0, [1.0, 0.0]);
        assert_eq!((held.caption, held.footer), (1.0, 0.0));
    }

    #[test]
    fn every_slide_of_an_item_keeps_the_footer_room() {
        use crate::theme::CaptionPosition;
        let pinned = Arc::new(Theme { caption_position: CaptionPosition::Bottom, ..Theme::default() });
        // As the operator, service, song and arrangement cards build an item's slides.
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
        // So the pinned caption stays put from the slide with the footer to the next.
        assert_eq!(holds(&slides[0], &slides[1]), [true, false]);
    }

    #[test]
    fn an_interrupted_slide_leaves_from_where_it_got() {
        use TransitionStyle::*;
        for style in [Fade, Slide, Zoom, Rise] {
            // Replaced 60% of the way in: it starts leaving exactly as it stood, line by line.
            let coming = Moment::arriving(style, 0.6, [0.0; 2]);
            let going = |gone| Moment { out: style, gone, ..coming };
            assert_eq!([0, 1, 2].map(|line| going(0.0).pose(line, 3)), [0, 1, 2].map(|line| coming.pose(line, 3)));
            // Then fades from there, never brighter, and is gone by `LEAVE`.
            let opacity = |gone| going(gone).pose(0, 3).opacity;
            assert!(opacity(0.1) < opacity(0.0) && opacity(0.3) < opacity(0.1), "{style:?}");
            assert_eq!(opacity(0.4), 0.0, "{style:?}");
        }
    }

    #[test]
    fn rapid_stepping_never_piles_up() {
        use std::time::Instant;
        let theme = Arc::new(Theme { transition_style: TransitionStyle::Slide, ..Theme::default() });
        let slide = |text: &str| Live { text: text.into(), theme: theme.clone(), ..Live::default() };
        let mut view = OutputView {
            shown: slide("one"),
            arriving: Some((Instant::now() - Duration::from_millis(250), [0.0; 2])),
            leaving: vec![],
            prev_bg: None,
            prev_media: None,
            media_changed: Instant::now(),
            prev_message: None,
            black_fade: None,
            clear: false,
            by_hand: None,
            parts: None,
            feed: gpui_kit::EntityId::from(0),
        };
        // "one" is replaced well into its arrival: it leaves from there, not from its place at full strength.
        let at = view.arrival(false);
        view.hand_over(&slide("two"), Instant::now(), false);
        view.shown = slide("two");
        let left = view.leaving[0].moment;
        assert!(left.t > 0.6 && left.t < 0.7 && left.t <= at.t + 0.01, "{left:?}");
        assert_eq!((left.gone, left.out), (0.0, TransitionStyle::Slide));
        // Four more presses at once: the slides already leaving keep leaving, at most `LEAVING` of them.
        for text in ["three", "four", "five", "six"] {
            view.hand_over(&slide(text), Instant::now(), false);
            view.shown = slide(text);
        }
        assert_eq!(view.leaving.len(), 3);
        assert_eq!(view.leaving.iter().map(|l| l.live.text.as_ref()).collect::<Vec<_>>(), ["three", "four", "five"]);
        // Those had barely started coming in, so they leave nearly invisible.
        assert!(view.leaving.iter().all(|l| l.moment.pose(0, 1).opacity < 0.01));
    }

    #[test]
    fn zoom_draws_few_sizes() {
        use TransitionStyle::*;
        // Coming in, going out, and replaced partway in then going out: every size on one grid.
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
        // Every line is in place exactly at the end, however many there are.
        for lines in [1, 2, 4, 12] {
            assert!((0..lines).all(|line| line_progress(1.0, line, lines) == 1.0), "{lines}");
            assert!(line_progress(0.999, lines - 1, lines) < 1.0, "{lines}");
        }
        // Many lines share half the length as stagger, so each still gets the other half.
        assert!((line_progress(0.5 / 11.0 + 0.25, 1, 12) - 0.5).abs() < 1e-5);
        // Lines further down are never ahead.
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
        // Cut ignores the theme's length; a 0 ms length cuts in every style, Reduce Motion or not.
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
        // A new file, or the same one shown again (a new take), crossfades like text; the background stays.
        assert_eq!(fades(&Live::default(), &video), (true, false));
        assert_eq!(fades(&video, &Live { media: shown("/m/a.mp4", 4), ..video.clone() }), (true, false));
        // The live take has the sound, until Black; take 0 (previews) never does.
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
        // Pictures: the new over the old at full, so the background never shows through; or the old fading off.
        assert_eq!(at(Some(&a), Some(&b), Some(Backdrop)), [(Media(&a), 1.0), (Media(&b), 0.25)]);
        assert_eq!(at(None, Some(&b), Some(Backdrop)), [(Media(&b), 0.25)]);
        assert_eq!(at(Some(&a), None, Some(Backdrop)), [(Media(&a), 0.75)]);
        // A video coming goes underneath what it replaces, which fades off it.
        assert_eq!(at(Some(&a), Some(&v), Some(Backdrop)), [(Media(&v), 1.0), (Media(&a), 0.75)]);
        assert_eq!(at(None, Some(&v), Some(Backdrop)), [(Media(&v), 1.0), (Backdrop, 0.75)]);
        assert_eq!(at(None, Some(&v), Some(Black)), [(Media(&v), 1.0), (Black, 0.75)]);
        // A video going stays underneath what replaces it; video to video dips through black.
        assert_eq!(at(Some(&v), Some(&a), Some(Backdrop)), [(Media(&v), 1.0), (Media(&a), 0.25)]);
        assert_eq!(at(Some(&v), None, Some(Backdrop)), [(Media(&v), 1.0), (Backdrop, 0.25)]);
        assert_eq!(at(Some(&v), Some(&w), Some(Backdrop)), [(Media(&w), 1.0), (Black, 0.75)]);
        // A clear window has nothing to fade a video with: it comes or goes at once.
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
        // The background's shared looping player, and the media's own take, played once as shown.
        let all: Vec<_> = videos(&live).collect();
        assert_eq!(all, [(Path::new("/b/loop.mp4"), 0, true), (Path::new("/m/a.mp4"), 3, false)]);
        // Clear background hides the background's video; take 0 always loops; pictures and colours play nothing.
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
        // Set by its width, by its height (eight short lines), and with a long translation.
        let wide = Live { text: "I once was lost but now am found".into(), group, theme: Arc::new(theme.clone()), ..Live::default() };
        let tall = Live { text: "a b\n".repeat(8).into(), group: Arc::from([]), ..wide.clone() };
        let second = Live { text: "a\n\u{1f}a translation that is much longer than its line".into(), ..tall.clone() };
        let themed = |live: &Live, t: Theme| Live { theme: Arc::new(t), ..live.clone() };
        let captioned = Live { caption: "John 3:16".into(), ..tall.clone() };
        // Each a slide, then the same slide with one thing `fit_text` reads changed.
        let changes = [
            (wide.clone(), Live { text: "Was blind but now I see".into(), ..wide.clone() }),
            (wide.clone(), Live { group: Arc::from(["one long line of a hymn that goes on and on and on".into()]), ..wide.clone() }),
            (Live { text: "one line, longer than lyrics would wrap, as a verse is".into(), ..wide.clone() },
             Live { text: "one line, longer than lyrics would wrap, as a verse is".into(), prose: true, ..wide.clone() }),
            (Live { text: "two lines of a hymn joined into one by a look / to keep to a single row".into(), ..wide.clone() },
             Live { text: "two lines of a hymn joined into one by a look / to keep to a single row".into(), rows: 1, ..wide.clone() }),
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
        // Twice round, each slide and screen in turn: the second time every size is remembered.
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

    /// A character is one wide.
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
        // It fits, or holds a word wider than a row: left as it is.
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
                // One word is alone only where moving a neighbour to it has no room.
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
    fn a_limited_slide_never_takes_more_rows() {
        let width = |line: &str, _: &gpui_kit::Font, at: f32| chars(line) * 0.5 * at;
        let words = "Hallelujah unto everlasting lovingkindness abounding righteousness and peace unto all generations";
        for len in 1..words.len() {
            let line = words[..len].trim();
            for rows in 1..=3 {
                // One line that may wrap, as many lines as rows, and pairs of two languages.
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
        // With room for a second row a long line takes it, and sets bigger than on one.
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
        // The theme's own largest size is small: not the slide's doing, until it has to go below even that.
        let quiet = || Theme { max_text_size: 3.0, ..Theme::default() };
        assert!(!small(4, line, quiet()) && small(40, line, quiet()));
    }

    /// The operator's previews and the output set the same slide: one size as a share of the screen, the same rows.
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
            // Every row of a second-language line is one, and no words are lost.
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
        // On its own a slide is as large as it fits, up to the theme's largest size.
        assert!(own[1] < own[0] && own[0] < own[2], "{own:?}");
        assert!((own[2] - 1080.0 * 0.18).abs() < 0.01, "{own:?}");
        assert_eq!(one, [own[1]; 3]);
    }

    #[test]
    fn fit_font_keeps_lyrics_unwrapped() {
        // Two lyric lines ~15 ems wide on a 1600x900 box: width-limited, no wrap.
        let size = fit(&[15.0, 12.0], 1600.0, 900.0, 200.0, 1.2);
        assert!((size - 1600.0 / 15.0).abs() < 0.01);
        // Short text is capped.
        assert_eq!(fit(&[2.0], 1600.0, 900.0, 100.0, 1.2), 100.0);
        assert!(fit(&[], 100.0, 100.0, 10.0, 1.2) > 0.0);
    }

    #[test]
    fn fit_font_wraps_long_verses() {
        // One 150-em bible verse: wrapping must kick in and still fit vertically.
        let size = fit(&[150.0], 1600.0, 900.0, 100.0, 1.2);
        assert!(size > 900.0 / 14.0 * 0.5);
        let lines = (150.0 * size / (1600.0 * 0.9)).ceil();
        assert!(lines * size * 1.2 <= 900.0);
    }

    #[test]
    fn prose_wraps_when_that_sets_it_bigger() {
        let prose = |ems: f32| fit_font(&[(ems, 1.0)], 1800.0, 840.0, 100.0, 1.2, true, |_| true);
        // A 29-em verse (Philippians 2:5): just readable on one line, so lyrics would keep it there
        // at 62 px; prose wraps to two lines at the full 100 px.
        assert!((fit(&[29.0], 1800.0, 840.0, 100.0, 1.2) - 1800.0 / 29.0).abs() < 0.01);
        assert_eq!(prose(29.0), 100.0);
        // No cliff: a longer verse never sets bigger than a shorter one, and never below lyrics.
        let mut last = f32::MAX;
        for ems in (1..400).map(|n| n as f32 * 0.5) {
            let size = prose(ems);
            assert!(size <= last + 0.01, "{ems} ems: {size} > {last}");
            assert!(size >= fit(&[ems], 1800.0, 840.0, 100.0, 1.2) - 0.01, "{ems} ems");
            last = size;
        }
    }

    #[test]
    fn fit_font_scales_with_the_box() {
        // Previews are the output scaled down: same proportions give the same relative size.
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

        // Hard shadow: one copy, offset by % of screen height, at the shadow's opacity.
        let hard = Theme { shadow: Some(Shadow { offset: 0.5, opacity: 0.6, ..Shadow::default() }), ..plain.clone() };
        let c = effect_copies(&hard, 100.0, 1000.0, 1.0);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].0, c[0].1), (5.0, 5.0));
        assert!((c[0].2.a - 0.6).abs() < 1e-4);

        // Soft shadow: overlapping copies add up to the same opacity.
        let soft = Theme { shadow: Some(Shadow { blur: 1.0, opacity: 0.6, ..Shadow::default() }), ..plain.clone() };
        let c = effect_copies(&soft, 100.0, 1000.0, 1.0);
        assert_eq!(c.len(), 5);
        let total = 1.0 - c.iter().map(|x| 1.0 - x.2.a).product::<f32>();
        assert!((total - 0.6).abs() < 1e-3, "{total}");

        // Outline: eight copies at width % of the text size.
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
            // A colour alpha, rising with the text, and a lone copy close to its rest alpha at the end.
            let alphas: Vec<f32> = (1..=100).map(|i| faded_copy(a, n, i as f32 / 100.0)).collect();
            assert!(alphas.iter().all(|&x| (0.0..=1.0).contains(&x)), "{a} x{n}");
            assert!(alphas.windows(2).all(|w| w[0] <= w[1] + 1e-6), "{a} x{n}");
            assert!(faded_copy(a, n, 0.998) * 0.998 > a * 0.98, "{a} x{n}");
        }
        // The old way, at 15%: eight outline copies already summed to 73% under 15% text.
        assert!(1.0 - (1.0 - faded_copy(1.0, 8, 0.15) * 0.15).powi(8) < 0.03);
        let outlined = Theme { outline: Some(Outline::default()), shadow: None, ..Theme::default() };
        assert!(effect_copies(&outlined, 100.0, 1000.0, 0.0).is_empty());
    }

    #[test]
    fn only_real_background_changes_fade_the_background() {
        let theme = Arc::new(Theme { background: Background::Video("/m/loop.mp4".into()), ..Theme::default() });
        let slide = |text: &str| Live { text: text.into(), theme: theme.clone(), ..Live::default() };
        // Next slide, clear, black: the background stays put.
        assert_eq!(fades(&slide("one"), &slide("two")), (true, false));
        assert_eq!(fades(&slide("one"), &slide("")), (true, false));
        assert_eq!(fades(&slide("one"), &Live { black: true, ..slide("one") }), (false, false));
        // Another theme with the same background: only the text.
        let bold = Live { theme: Arc::new(Theme { id: 2, bold: false, ..(*theme).clone() }), ..slide("one") };
        assert_eq!(fades(&slide("one"), &bold), (true, false));
        // Another background or dim: the background too.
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
        // A slider step on the live slide's theme, text or background: no fade at all.
        assert_eq!(fades(&slide("one", &saved), &slide("one", &bigger)), (false, false));
        assert_eq!(fades(&slide("one", &saved), &slide("one", &dimmed)), (false, false));
        // A step while a caption word, a message or Black changes too is still an edit.
        let black = Live { black: true, ..slide("one", &bigger) };
        assert_eq!(fades(&slide("one", &saved), &black), (false, false));
        // The next slide, or another theme, still fades.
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
        // Going to or from a countdown, or another countdown, still fades.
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
        // A message or overlay coming or going leaves text and background alone.
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", shown.clone())), (false, false));
        assert_eq!(fades(&slide("one", shown.clone()), &slide("one", Layers::default())), (false, false));
        // Clear background fades the background only, both ways.
        let bare = Layers { hide_background: true, ..Layers::default() };
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", bare.clone())), (false, true));
        assert_eq!(fades(&slide("one", bare.clone()), &slide("one", Layers::default())), (false, true));
        // The next slide under a message fades the text as before.
        assert_eq!(fades(&slide("one", shown.clone()), &slide("two", shown)), (true, false));
    }

    #[test]
    fn only_outputs_and_live_play_videos_and_thumbnails_open_no_player() {
        // Outputs, the stage and editors play at the video's rate; the LIVE preview at about 15 fps.
        assert!(Motion::Full.plays() && Motion::Full.every().is_zero() && !Motion::Full.still(0));
        assert!(Motion::Plane.plays() && Motion::Plane.every().is_zero() && !Motion::Plane.still(0) && !Motion::Plane.still(7));
        assert!(Motion::Preview.plays() && Motion::Preview.every() >= Duration::from_millis(60) && !Motion::Preview.still(0));
        // Thumbnails show a still of every video, a media video's own take too; nothing under them is kept playing.
        assert!(!Motion::Still.plays() && Motion::Still.still(0) && Motion::Still.still(7));
        // NEXT shows stills, but draws the cued take as it is: opened paused on its first frame, so Go starts it at once.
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
        // Turning them on or off, each new word and the recognizer chaining leave the slide alone.
        assert_eq!(fades(&slide("one", Layers::default()), &slide("one", said("", "grace"))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("one", said("", "grace and"))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace and")), &slide("one", said("grace and", ""))), (false, false));
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("one", Layers::default())), (false, false));
        // They stay up across the next slide, which fades as before.
        assert_eq!(fades(&slide("one", said("", "grace")), &slide("two", said("", "grace"))), (true, false));
    }
}
