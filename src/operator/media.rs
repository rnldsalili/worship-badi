use super::service::named;
use super::songs::{LIST_PAD, ROW_GAP, ROW_PAD};
use super::*;
use crate::db::{Clip, Media};
use crate::look::double_click::repeated;
use crate::media::{MediaKind, Shown, Source, clock, new_take, parse_clock};
use crate::video::Player;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

pub(super) const TAB: usize = 4;

/// Seconds between slides, as the options menu offers them.
pub(super) const ADVANCE: [u32; 6] = [5, 8, 10, 15, 20, 30];

/// `text`: an English key with `%{time}`.
pub(super) struct MediaClock {
    pub text: &'static str,
    pub left: f64,
    pub running: bool,
}

/// Paused, ended, position and time left, as the clock reads them.
type Readout = (bool, bool, String, Option<String>);

fn readout(player: &Player) -> Readout {
    let at = player.position();
    (player.paused(), player.ended(), clock(at), player.duration().map(|length| clock(length - at)))
}

pub(super) struct Bin {
    files: Vec<Media>,
    /// `files`' names in lower case, index for index.
    lower: Vec<String>,
    pub(super) search: Entity<InputState>,
    rows: UniformListScrollHandle,
    /// Rows ⌘-clicked for a slide show, in click order.
    picked: Vec<i64>,
    copying: usize,
    /// The loaded media item's slides, beside `Operator.slides`; empty for any other item.
    pub(super) slides: Vec<Arc<Shown>>,
    /// The media of the slide that went up last, also while it is cleared or something covers it. None for one without.
    pub(super) up: Option<Arc<Shown>>,
    audio: Option<Audio>,
    video: Option<Video>,
    slideshow: Option<Slideshow>,
    /// The operator window, for the audio sliders, which want one to change.
    window: AnyWindowHandle,
}

/// The controls under LIVE of one showing of a video.
struct Video {
    path: PathBuf,
    take: u64,
    /// In seconds.
    position: Entity<SliderState>,
    /// At 0 while it is muted, which leaves the saved volume alone.
    volume: Entity<SliderState>,
    /// The last volume above 0, for the speaker button to go back to.
    audible: f32,
    /// The position slider is held: the video's own place leaves it alone.
    seeking: bool,
    _sliders: [Subscription; 2],
}

struct Audio {
    player: Player,
    name: SharedString,
    path: PathBuf,
    /// A share of its length.
    position: Entity<SliderState>,
    volume: Entity<SliderState>,
    /// The position slider is held: polling leaves it alone.
    seeking: bool,
    /// Polling redraws only when this changes.
    shown: Readout,
    /// Started in practice: it stops when practice ends.
    practice: bool,
    /// Sent back after its end, and not played since.
    sent_back: bool,
    _poll: Task<()>,
    _sliders: [Subscription; 2],
}

impl Audio {
    /// Shown again, it starts over.
    fn over(&self) -> bool {
        self.player.ended() || self.sent_back
    }
}

/// Keeps its own slides, so loading another item doesn't stop it.
struct Slideshow {
    /// Copies: a change to the slides on screen reaches them only through `refresh_slideshow`, else the old ones
    /// come back a round later.
    slides: Vec<Live>,
    /// Where each of them is in the item as it is now: edited while the output is locked, it has other slides already.
    rows: Vec<usize>,
    at: usize,
    every: Duration,
    due: Instant,
    /// What was left of it when the video on screen was paused: nothing moves on until that plays.
    left: Option<Duration>,
    /// Files of the videos muted in it: each of their showings is, as long as it runs.
    muted: HashSet<PathBuf>,
    _tick: Task<()>,
}

impl Bin {
    pub(super) fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<Operator>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search media")));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.redraw([Some(&this.panes.library)], cx);
            }
        })
        .detach();
        // The placeholder is made once: made again in the new language.
        cx.observe_global_in::<crate::i18n::Language>(window, |this, window, cx| {
            this.bin.search.update(cx, |s, cx| s.set_placeholder(t!("Search media"), window, cx));
        })
        .detach();
        Bin {
            files: vec![],
            lower: vec![],
            search,
            rows: UniformListScrollHandle::new(),
            picked: vec![],
            copying: 0,
            slides: vec![],
            up: None,
            audio: None,
            video: None,
            slideshow: None,
            window: window.window_handle(),
        }
    }

    pub(super) fn leave_practice(&mut self) {
        self.slideshow = None;
        self.audio.take_if(|audio| audio.practice);
    }
}

fn advance(at: usize, len: usize, due: Instant, now: Instant, every: Duration) -> Option<(usize, Instant)> {
    (len > 0 && now >= due).then(|| ((at + 1) % len, now + every))
}

/// Never 0, whatever a package says.
pub(super) fn advances(item: &Item) -> Option<u32> {
    match item {
        Item::Media { advance, .. } | Item::Custom { advance, .. } => advance.map(|secs| secs.max(1)),
        _ => None,
    }
}

pub(super) fn advance_label(advance: Option<u32>) -> SharedString {
    match advance {
        Some(s) => t!("Every %{seconds} seconds, looping", seconds = s).into(),
        None => t!("By hand").into(),
    }
}

/// Whether a song going on screen starts its backing track. `paused`: the state of that very file if it is on (None:
/// nothing, another file, or over); `again`: the song was on screen already and was only loaded again.
fn starts_track(paused: Option<bool>, again: bool) -> bool {
    match paused {
        None => true,
        Some(paused) => paused && !again,
    }
}

/// Whether a slide show waits at this slide: its video is paused. `held`: it waits there already, also while that video
/// is closed or loading, but not once it has failed, when nothing could play it on.
fn holds(live: &Live, held: bool, cx: &App) -> bool {
    let Some((path, take)) = live.media.as_deref().and_then(Shown::sound) else { return false };
    crate::video::progress(path, take, cx).map_or(held && !crate::video::failed(path, take, cx), |video| video.paused)
}

/// Of the live video's volume bar, in points.
const VOLUME_MIN: f32 = 70.;

fn volume_slider(volume: f32, cx: &mut App) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(0.).max(1.).step(0.05).default_value(volume))
}

fn clock_texts(clocks: Vec<MediaClock>) -> Vec<SharedString> {
    clocks.into_iter().map(|c| t!(c.text, time = clock(c.left)).into()).collect()
}

/// With zeros, the widest digits, so nothing moves as the time runs.
fn times_width(times: &str, window: &Window, cx: &App) -> f32 {
    let digits: String = times.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    typed_width(&digits, Type::Small, window, cx).ceil()
}

fn volume_row(volume: &Entity<SliderState>, label: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .gap_1()
        .child(Icon::new(IconName::Volume2).small().text_color(crate::look::secondary(false, cx)))
        .child(div().flex_1().child(Slider::new(volume).accessibility_label(label)))
}

/// Opened paused on its first frame where it is drawn (NEXT), started from there by `start_video`.
fn own_take(m: Arc<Shown>) -> Arc<Shown> {
    if m.is_video() { Arc::new(Shown { take: new_take(), ..(*m).clone() }) } else { m }
}

fn keep_muted(live: &Live, muted: &HashSet<PathBuf>, cx: &mut App) {
    if let Some((path, take)) = live.media.as_deref().and_then(Shown::sound)
        && muted.contains(path)
    {
        crate::output::set_muted(take, true, cx);
    }
}

fn start_video(live: &Live, cx: &mut App) {
    if let Some((path, take, repeat)) = live.media.as_ref().and_then(|m| m.video()) {
        crate::video::start(path, take, repeat, cx);
    }
}

pub(super) fn keep_take(new: &Option<Arc<Shown>>, old: &Option<Arc<Shown>>) -> Option<Arc<Shown>> {
    match (new, old) {
        (Some(n), Some(o)) if n.source == o.source => Some(Arc::new(Shown { take: o.take, ..(**n).clone() })),
        _ => new.clone(),
    }
}

fn same_source(a: &Option<Arc<Shown>>, b: &Option<Arc<Shown>>) -> bool {
    a.as_ref().map(|m| &m.source) == b.as_ref().map(|m| &m.source)
}

/// In ms, 0 = the file's own; `length_ms` 0 if unknown. Err: an English key with `%{length}`.
fn typed_times(start: &str, end: &str, length_ms: u64) -> Result<(u64, u64), &'static str> {
    let typed = |text: &str| if text.trim().is_empty() { Some(None) } else { parse_clock(text).map(Some) };
    let (Some(start), Some(end)) = (typed(start), typed(end)) else {
        return Err(tk!("Type a time like 0:12 or 1:05, or leave the field empty."));
    };
    let start = start.unwrap_or(0);
    if end.is_some_and(|end| end <= start) {
        return Err(tk!("The end must be after the start."));
    }
    // Rounded as the list shows it, so the length read there is an end that can be typed: the file's own.
    let length = if length_ms == 0 { u64::MAX } else { (length_ms as f64 / 1000.).round() as u64 };
    if start >= length || end.is_some_and(|end| end > length) {
        return Err(tk!("The video is only %{length} long."));
    }
    Ok((start * 1000, end.filter(|end| *end < length).unwrap_or(0) * 1000))
}

fn detail(m: &Media) -> String {
    let length = |what: &str| match m.duration_ms {
        0 => what.to_string(),
        ms => format!("{what} · {}", clock(ms as f64 / 1000.)),
    };
    match m.kind {
        MediaKind::Image => t!("Image").into(),
        MediaKind::Video => {
            let whole = m.duration_ms as f64 / 1000.;
            match m.clip.span(whole) {
                (from, to) if (from, to) != (0., whole) => {
                    let part = t!("%{from}–%{to} of %{length}", from = clock(from), to = clock(to), length = clock(whole));
                    format!("{} · {part}", t!("Video"))
                }
                _ => length(&t!("Video")),
            }
        }
        MediaKind::Audio => length(&t!("Audio")),
        MediaKind::Pdf if m.pages == 1 => t!("PDF · 1 page").into(),
        MediaKind::Pdf => t!("PDF · %{count} pages", count = m.pages).into(),
    }
}

fn item_of(files: &[&Media]) -> Item {
    let name = match files {
        [] => String::new(),
        [one] => one.name.clone(),
        [first, rest @ ..] => t!("%{name} and %{count} more", name = first.name, count = rest.len()).into(),
    };
    Item::Media { ids: files.iter().map(|m| m.id).collect(), name, fill: false, advance: None, repeat: false }
}

impl Operator {
    pub(super) fn reload_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(files) = self.report(self.db.media(), window, cx) {
            self.bin.picked.retain(|id| files.iter().any(|m| m.id == *id));
            self.bin.lower = files.iter().map(|m| m.name.to_lowercase()).collect();
            for m in files.iter().filter(|m| m.kind == MediaKind::Video) {
                crate::video::set_clip(&m.path, m.clip, cx);
            }
            self.bin.files = files;
        }
        cx.notify();
    }

    pub(super) fn media_file(&self, id: i64) -> Option<&Media> {
        self.bin.files.iter().find(|m| m.id == id)
    }

    fn clip_of(&self, path: &std::path::Path) -> Clip {
        self.bin.files.iter().find(|m| m.path == path).map_or_else(Clip::default, |m| m.clip)
    }

    fn save_volume(&mut self, path: &std::path::Path, volume: f32) {
        let Some(m) = self.bin.files.iter_mut().find(|m| m.path == path) else { return };
        m.clip.volume = volume;
        if let Err(e) = self.db.set_media_clip(m.id, m.clip) {
            log::error!("the volume of {} wasn't saved: {e:#}", path.display());
        }
    }

    pub(super) fn media_entry(&self, ids: &[i64]) -> (String, bool) {
        let files: Vec<&Media> = ids.iter().filter_map(|id| self.media_file(*id)).collect();
        let detail = match files.as_slice() {
            [] => t!("Media deleted").into(),
            _ if files.len() < ids.len() => {
                t!("Slide show · %{deleted} of %{count} files deleted", deleted = ids.len() - files.len(), count = ids.len()).into()
            }
            [one] => detail(one),
            many => t!("Slide show · %{count} files", count = many.len()).into(),
        };
        (detail, !files.is_empty())
    }

    pub(super) fn media_shown(&self, item: &Item) -> Vec<Arc<Shown>> {
        let Item::Media { ids, fill, repeat, .. } = item else { return vec![] };
        let shown = |name: &str, source| Arc::new(Shown { name: name.to_string().into(), source, fill: *fill, repeat: *repeat, take: 0 });
        ids.iter()
            .filter_map(|id| self.media_file(*id))
            .flat_map(|m| match m.kind {
                MediaKind::Image => vec![shown(&m.name, Source::Image(m.path.clone()))],
                MediaKind::Video => vec![shown(&m.name, Source::Video(m.path.clone()))],
                MediaKind::Audio => vec![shown(&m.name, Source::Audio(m.path.clone()))],
                MediaKind::Pdf => (1..=m.pages.max(1)).map(|page| shown(&m.name, Source::Page(m.path.clone(), page))).collect(),
            })
            .collect()
    }

    pub(super) fn build_media(&mut self, item: &Item, prefs: &Prefs) {
        let Item::Media { name, .. } = item else { return };
        self.bin.slides = self.media_shown(item).into_iter().map(own_take).collect();
        self.slides = slide_items(&self.bin.slides);
        self.group = Arc::default();
        self.footer = "".into();
        self.item_title = if name.trim().is_empty() { t!("Media").into() } else { name.clone().into() };
        let files: Vec<&Media> = match item {
            Item::Media { ids, .. } => ids.iter().filter_map(|id| self.media_file(*id)).collect(),
            _ => vec![],
        };
        self.item_subtitle = match (files.as_slice(), self.bin.slides.len()) {
            ([one], _) => detail(one).into(),
            (_, 1) => t!("Media").into(),
            (_, n) => t!("Media · %{count} slides", count = n).into(),
        };
        // Letterbox bars are black; an audio slide leaves the song theme's background up.
        self.theme = theme::pick(&prefs.themes, &[prefs.song_theme]);
    }

    pub(super) fn media_loaded(&self) -> bool {
        matches!(self.custom, Some(Item::Media { .. }))
    }

    fn load_media_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.load(Loaded { custom: Some(item), ..Loaded::default() }, cx);
            this.cue = (!this.slides.is_empty()).then_some(0);
            window.focus(&this.focus, cx);
            cx.notify();
        });
    }

    /// The slide gets a new take for its next showing, so a video always starts from the beginning.
    pub(super) fn show_media(&mut self, ix: usize, live: Live, cx: &mut Context<Self>) -> Live {
        if let Some(m) = self.bin.slides.get_mut(ix) {
            *m = own_take(m.clone());
        }
        // Another slide of the same show doesn't end it.
        let goes_on = self.live_item == self.loaded_item && self.live_ix.is_some() && !self.cleared && self.over.is_none();
        let muted = self.bin.slideshow.take().filter(|_| goes_on).map_or_else(HashSet::new, |show| show.muted);
        keep_muted(&live, &muted, cx);
        start_video(&live, cx);
        if let Some(Source::Audio(path)) = self.bin.slides.get(ix).map(|m| m.source.clone()) {
            let name = self.bin.slides[ix].name.clone();
            let repeat = matches!(self.custom, Some(Item::Media { repeat: true, .. }));
            self.play_audio(path, name, repeat, cx);
        }
        self.bin.up = live.media.clone();
        self.restart_slideshow(ix, live.clone(), muted, cx);
        live
    }

    fn restart_slideshow(&mut self, ix: usize, live: Live, muted: HashSet<PathBuf>, cx: &mut Context<Self>) {
        self.bin.slideshow = None;
        let Some(secs) = self.custom.as_ref().and_then(advances) else { return };
        let mut slides: Vec<Live> = (0..self.slides.len()).filter_map(|i| self.slide_live(i)).collect();
        // One of a file that another took the place of doesn't come round again.
        if let Some(slide) = slides.get_mut(ix).filter(|slide| same_source(&slide.media, &live.media)) {
            *slide = live;
        }
        self.run_slideshow(slides, ix, secs, cx);
        if let Some(show) = &mut self.bin.slideshow {
            show.muted = muted;
        }
    }

    /// With `start` it starts if it isn't running.
    pub(super) fn refresh_slideshow(&mut self, start: bool, cx: &mut Context<Self>) {
        self.refresh_media_show();
        let Some((item @ Item::Custom { .. }, at)) = self.custom_on_screen() else { return };
        if self.bin.slideshow.is_none() && !start {
            return;
        }
        let built = service::built(item, self.prefs.read(cx));
        let slides: Vec<Live> = (0..built.slides.len()).filter_map(|ix| built.live(ix)).collect();
        match (advances(item), &mut self.bin.slideshow) {
            (Some(secs), Some(show)) if slides.len() > 1 && show.every == Duration::from_secs(secs.into()) => {
                (show.rows, show.slides, show.at) = ((0..slides.len()).collect(), slides, at);
            }
            (Some(secs), _) => self.run_slideshow(slides, at, secs, cx),
            (None, _) => self.bin.slideshow = None,
        }
    }

    /// Goes on with the slides of a file that took another's place, once the one on screen has had its time.
    fn refresh_media_show(&mut self) {
        let Some((item @ Item::Media { .. }, at)) = self.custom_on_screen() else { return };
        let shown = self.media_shown(item).into_iter().map(|m| Some(m).filter(|m| !matches!(m.source, Source::Audio(_))));
        let shown: Vec<_> = shown.collect();
        let Some(show) = &mut self.bin.slideshow else { return };
        let same = shown.len() == show.slides.len() && shown.iter().zip(&show.slides).all(|(m, slide)| same_source(m, &slide.media));
        if same || shown.is_empty() {
            return;
        }
        let look = show.slides[show.at].clone();
        (show.rows, show.at) = ((0..shown.len()).collect(), at.min(shown.len() - 1));
        show.slides = shown.into_iter().map(|media| Live { media, ..look.clone() }).collect();
    }

    /// Also with one slide, as its file may get more.
    fn run_slideshow(&mut self, slides: Vec<Live>, ix: usize, secs: u32, cx: &mut Context<Self>) {
        let (held, muted) = self.bin.slideshow.take().map_or_else(Default::default, |show| (show.left.is_some(), show.muted));
        if ix >= slides.len() {
            return;
        }
        let every = Duration::from_secs(secs.into());
        let paused = holds(&slides[ix], held, cx);
        let (due, tick) = (Instant::now() + every, self.slideshow_ticks(cx));
        let (rows, left) = ((0..slides.len()).collect(), paused.then_some(every));
        self.bin.slideshow = Some(Slideshow { rows, slides, at: ix, every, due, left, muted, _tick: tick });
    }

    fn slideshow_ticks(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                // Wakes at least once a second for the time left, else when the next slide is due.
                let wait = this.update(cx, |this, _| {
                    let show = this.bin.slideshow.as_ref()?;
                    let left = show.left.map(|_| Duration::from_secs(1));
                    Some(left.unwrap_or_else(|| show.due.saturating_duration_since(Instant::now()).min(Duration::from_secs(1))))
                });
                let Ok(Some(wait)) = wait else { break };
                cx.background_executor().timer(wait).await;
                if this.update(cx, |this, cx| this.tick_slideshow(cx)).is_err() {
                    break;
                }
            }
        })
    }

    /// Its countdown stands still while the video on screen is paused.
    fn hold_slideshow(&mut self, paused: bool, cx: &mut Context<Self>) {
        let tick = self.slideshow_ticks(cx);
        let Some(show) = &mut self.bin.slideshow else { return };
        let now = Instant::now();
        if paused {
            show.left.get_or_insert(show.due.saturating_duration_since(now));
        } else if let Some(left) = show.left.take() {
            (show.due, show._tick) = (now + left, tick);
        }
    }

    pub(super) fn slides_edited(&mut self, to: impl Fn(usize) -> Option<usize>) {
        if let Some(show) = &mut self.bin.slideshow {
            show.rows.iter_mut().for_each(|row| *row = to(*row).unwrap_or(0));
        }
    }

    fn tick_slideshow(&mut self, cx: &mut Context<Self>) {
        let Some(show) = &mut self.bin.slideshow else { return };
        // Another slide, Esc, the logo…: the operator moved on, so it stops.
        let live = self.live.read(cx);
        let up = live.text == show.slides[show.at].text && same_source(&live.media, &self.bin.up);
        if self.cleared || self.over.is_some() || !up {
            self.bin.slideshow = None;
            return cx.notify();
        }
        if show.left.is_some() {
            if !holds(live, true, cx) {
                self.hold_slideshow(false, cx);
            }
            return;
        }
        let Some((at, due)) = advance(show.at, show.slides.len(), show.due, Instant::now(), show.every) else {
            // The time left under LIVE; the stage display and the phones' feed tick on their own.
            return self.redraw([Some(&self.panes.preview)], cx);
        };
        show.due = due;
        // The only slide there is.
        if at == show.at && same_source(&show.slides[at].media, &self.bin.up) {
            return;
        }
        show.at = at;
        let row = show.rows[at];
        let mut live = show.slides[at].clone();
        live.media = live.media.map(own_take);
        keep_muted(&live, &show.muted, cx);
        start_video(&live, cx);
        show.slides[at] = live.clone();
        self.bin.up = live.media.clone();
        self.live.update(cx, |l, cx| {
            *l = Live { black: l.black, layers: l.layers.clone(), ..live };
            cx.notify();
        });
        // Also while another item is loaded.
        self.note_shown(row, cx);
        self.slide_moved(row);
        self.media_waits();
        cx.notify();
    }

    pub(super) fn audio_files(&self) -> Rc<[(i64, SharedString)]> {
        self.bin.files.iter().filter(|m| m.kind == MediaKind::Audio).map(|m| (m.id, m.name.clone().into())).collect()
    }

    /// Asked by `show` before it changes anything: only the song's first slide since it was loaded starts its track.
    pub(super) fn track_to_start(&self) -> Option<i64> {
        let song = self.song.as_ref().filter(|_| self.live_ix.is_none())?;
        let track = self.media_file(song.track_id?).filter(|m| m.kind == MediaKind::Audio)?;
        let playing = self.bin.audio.as_ref().filter(|a| a.path == track.path && !a.over());
        let again = self.song_on_screen() == Some(song.id);
        starts_track(playing.map(|a| a.player.paused()), again).then_some(track.id)
    }

    /// Starts backing track `id` once the outputs have drawn the slide it comes with: opening a player takes a while.
    pub(super) fn start_track(&mut self, id: i64, cx: &mut Context<Self>) {
        let practice = self.practice.is_some();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(20)).await;
            _ = this.update(cx, |this, cx| {
                // Practice that ended meanwhile takes the track with it.
                let Some(m) = this.media_file(id).filter(|_| this.practice.is_some() == practice) else { return };
                let (path, name) = (m.path.clone(), m.name.clone().into());
                this.play_audio(path, name, false, cx);
            });
        })
        .detach();
    }

    pub(super) fn audio_over(&self, ix: usize) -> bool {
        let Some(Source::Audio(path)) = self.bin.slides.get(ix).map(|m| &m.source) else { return false };
        !self.bin.audio.as_ref().is_some_and(|audio| audio.path == *path && !audio.over())
    }

    fn play_audio(&mut self, path: PathBuf, name: SharedString, repeat: bool, cx: &mut Context<Self>) {
        let player = match Player::open_here(&path, repeat) {
            Ok(player) => player,
            Err(e) => return log::error!("can't play {}: {e:#}", path.display()),
        };
        let position = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.001));
        let clip = self.clip_of(&path);
        player.set_volume(clip.volume);
        let volume = volume_slider(clip.volume, cx);
        let sliders = [
            cx.subscribe(&position, |this, _, event: &SliderEvent, cx| {
                let Some(audio) = &mut this.bin.audio else { return };
                match event {
                    SliderEvent::Change(_) => audio.seeking = true,
                    SliderEvent::Release(v) => {
                        audio.seeking = false;
                        if this.output_locked {
                            // No real readout is empty, so the next poll puts the slider back.
                            audio.shown = Readout::default();
                            _ = cx.update_window(this.bin.window, |_, window, cx| this.locked_out(window, cx));
                            return;
                        }
                        let length = audio.player.duration().unwrap_or(0.);
                        audio.sent_back = audio.over();
                        audio.player.seek(f64::from(v.start()) * length);
                    }
                }
            }),
            cx.subscribe(&volume, |this, _, event: &SliderEvent, _| {
                let Some(audio) = &this.bin.audio else { return };
                match event {
                    SliderEvent::Change(v) => audio.player.set_volume(v.start()),
                    SliderEvent::Release(v) => this.save_volume(&audio.path.clone(), v.start()),
                }
            }),
        ];
        let window = self.bin.window;
        let poll = cx.spawn(async move |this, cx| {
            // For two seconds at most.
            let mut loading = 100;
            loop {
                // Any slower and a Linux loop restarts late, a short looping file's queue runs dry on macOS, and an
                // error or the end shows late. Faster until the file has loaded: on macOS only a poll starts it.
                let wait = if loading > 0 { 20 } else { 250 };
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                let polled = cx.update_window(window, |_, window, cx| {
                    this.update(cx, |this, cx| this.poll_audio(window, cx))
                });
                if !matches!(polled, Ok(Ok(true))) {
                    break;
                }
                let loaded = this.read_with(cx, |this, _| this.bin.audio.as_ref().is_none_or(|a| a.player.duration().is_some()));
                loading = if loaded.unwrap_or(true) { 0 } else { loading - 1 };
            }
        });
        let mut player = player;
        player.set_muted(false);
        // Music that already played before practice is not practice's, shown again in it or not.
        let before = self.bin.audio.as_ref().is_some_and(|audio| !audio.practice && audio.path == path);
        self.bin.audio = Some(Audio {
            player,
            name,
            path,
            position,
            volume,
            seeking: false,
            shown: Readout::default(),
            practice: self.practice.is_some() && !before,
            sent_back: false,
            _poll: poll,
            _sliders: sliders,
        });
        cx.notify();
    }

    /// False once it has stopped.
    fn poll_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(audio) = &mut self.bin.audio else { return false };
        if let Err(e) = audio.player.poll() {
            log::error!("can't play {}: {e:#}", audio.path.display());
            Notice::error(plain_media_error(&audio.name, &e)).show(window, cx);
            self.bin.audio = None;
            cx.notify();
            return false;
        }
        let shown = readout(&audio.player);
        let changed = shown != audio.shown;
        // Paused or ended, nothing moves: no redraws until it plays again, but the one when it stops.
        if !changed {
            return true;
        }
        if let (false, Some(length)) = (audio.seeking, audio.player.duration().filter(|l| *l > 0.)) {
            let at = (audio.player.position() / length) as f32;
            audio.position.update(cx, |s, cx| s.set_value(at, window, cx));
        }
        audio.shown = shown;
        // The player in the library panel, and the time left under LIVE; the stage ticks on its own.
        self.redraw([Some(&self.panes.library), Some(&self.panes.preview)], cx);
        true
    }

    fn toggle_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(audio) = &self.bin.audio else { return };
        // Pausing quiets the room, like Black; playing on is a change the lock stops.
        if audio.player.paused() || audio.player.ended() {
            if self.locked_out(window, cx) {
                return;
            }
            if let Some(audio) = &mut self.bin.audio {
                audio.sent_back = false;
                audio.player.play();
            }
        } else if let Some(audio) = &mut self.bin.audio {
            audio.player.pause();
        }
        cx.notify();
    }

    /// *Media…* in the service's + menu: with no file yet, the tab that adds some.
    pub(super) fn add_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.bin.files.is_empty() {
            true => self.set_tab(TAB, window, cx),
            false => self.open_palette(palette::Picks::AddMedia, window, cx),
        }
    }

    pub(super) fn media_named(&self, query: &str) -> impl Iterator<Item = (i64, String, String)> {
        let query = query.to_lowercase();
        let files = self.bin.lower.iter().zip(&self.bin.files);
        files.filter(move |(name, _)| name.contains(&query)).map(|(_, m)| (m.id, m.name.clone(), detail(m)))
    }

    pub(super) fn media_item(&self, id: i64) -> Option<crate::db::Item> {
        self.media_file(id).map(|m| item_of(&[m]))
    }

    fn choose_media_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("Add").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            _ = this.update_in(cx, |this, window, cx| this.import_media_files(paths, false, window, cx));
        })
        .detach();
    }

    /// `told`: the operator knows that slides don't move.
    pub(super) fn import_media_files(&mut self, paths: Vec<PathBuf>, told: bool, window: &mut Window, cx: &mut Context<Self>) {
        let names = |paths: &[PathBuf]| -> String {
            paths.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy()).collect::<Vec<_>>().join(", ")
        };
        let (only_as_pdf, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| crate::deck::only_as_pdf(p));
        if !only_as_pdf.is_empty() {
            let files = names(&only_as_pdf);
            let message = match only_as_pdf.len() {
                1 => t!("Not added: %{files}. Worship Badi can't add this kind of file. Save it as a PDF and drop the PDF here.", files = files),
                _ => t!("Not added: %{files}. Worship Badi can't add these kinds of files. Save them as PDFs and drop the PDFs here.", files = files),
            };
            Notice::warning(message).show(window, cx);
        }
        let kind = |p: &PathBuf| if crate::deck::takes(p) { Some(MediaKind::Pdf) } else { MediaKind::of(p) };
        let (files, other): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| kind(p).is_some());
        if !other.is_empty() {
            let message = t!("Not added: %{names}. Media takes images, videos, audio, PDFs and PowerPoint files.", names = names(&other));
            Notice::warning(message).show(window, cx);
        }
        // Refused now rather than added and never shown.
        let (files, unavailable): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| kind(p).is_some_and(MediaKind::available));
        let mut refused: Vec<(Option<String>, Vec<PathBuf>)> = vec![];
        for path in unavailable {
            let reason = kind(&path).and_then(MediaKind::missing);
            match refused.iter_mut().find(|(r, _)| *r == reason) {
                Some((_, paths)) => paths.push(path),
                None => refused.push((reason, vec![path])),
            }
        }
        for (reason, paths) in refused {
            let message = match reason {
                Some(reason) => t!("Not added: %{names}. %{reason}", names = names(&paths), reason = reason),
                None => t!("Not added: %{names}. They can't be shown or played on this system yet.", names = names(&paths)),
            };
            Notice::warning(message).show(window, cx);
        }
        let (presentations, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| crate::deck::takes(p));
        self.add_presentations(presentations, told, window, cx);
        if files.is_empty() {
            return;
        }
        let dir = self.db.media_dir();
        self.bin.copying += files.len();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let count = files.len();
            let copied = cx
                .background_spawn(async move {
                    files.iter().map(|src| copy_in(&dir, src, |_| {})).collect::<Vec<anyhow::Result<Media>>>()
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.bin.copying -= count;
                let mut added = 0;
                for media in copied {
                    let saved = media.and_then(|m| this.save_media(&m, cx));
                    added += this.report(saved, window, cx).is_some() as usize;
                }
                this.reload_media(window, cx);
                if added > 0 {
                    let message = match added {
                        1 => t!("Added 1 file to Media."),
                        _ => t!("Added %{count} files to Media.", count = added),
                    };
                    Notice::success(message).show(window, cx);
                }
            });
        })
        .detach();
    }

    /// Its file goes again when it can't be saved.
    pub(super) fn save_media(&self, m: &Media, cx: &mut App) -> anyhow::Result<i64> {
        let saved = self.db.add_media(m).inspect_err(|_| _ = std::fs::remove_file(&m.path));
        crate::media::written(&m.path, cx);
        saved
    }

    fn choose_replacement(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(t!("Replace").into()) };
        let paths = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            _ = this.update_in(cx, |this, window, cx| this.replace_with(id, path, window, cx));
        })
        .detach();
    }

    fn replace_with(&mut self, id: i64, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::deck::takes(&path) && MediaKind::of(&path) != Some(MediaKind::Pdf) {
            let message = t!("\"%{name}\" can't take the place of these slides. Pick a PDF or a PowerPoint file.", name = commands::file_name(&path));
            return Notice::warning(message).show(window, cx);
        }
        self.replace_slides(id, path, window, cx);
    }

    pub fn qa_replace_file(&mut self, name: &str, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.bin.files.iter().find(|m| m.name == name && m.kind == MediaKind::Pdf).map(|m| m.id) {
            self.replace_with(id, path, window, cx);
        }
    }

    /// Every service that holds media `id` has the slides of `new` now. What is on screen stays until the next slide.
    /// None when it was deleted, else whether a slide of it is on screen.
    fn swap_file(&mut self, id: i64, new: &Media, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<Option<bool>> {
        let on_screen = match self.custom_on_screen() {
            Some((item @ Item::Media { ids, .. }, ix)) if ids.contains(&id) => Some((item.clone(), ix, self.file_slides(ids))),
            _ => None,
        };
        if !self.db.replace_media_file(id, new)? {
            return Ok(None);
        }
        self.reload_media(window, cx);
        self.refresh_service(window, cx);
        if let Some((item, ix, before)) = &on_screen {
            self.keep_place(item, *ix, before, cx);
        }
        self.restyle(cx);
        Ok(Some(on_screen.is_some()))
    }

    /// How many slides each file of a media item has.
    fn file_slides(&self, ids: &[i64]) -> Vec<usize> {
        let count = |m: &Media| if m.kind == MediaKind::Pdf { m.pages.max(1) as usize } else { 1 };
        ids.iter().filter_map(|id| self.media_file(*id)).map(count).collect()
    }

    /// `item`, whose slide `ix` is on screen, has other slides than `before`: the page that is up keeps its place in it.
    fn keep_place(&mut self, item: &Item, ix: usize, before: &[usize], cx: &mut Context<Self>) {
        let Item::Media { ids, .. } = item else { return };
        let after = self.file_slides(ids);
        let place = |ix: usize, up: &Option<Arc<Shown>>| new_place(before, &after, ix, page(up));
        if let Some(show) = &mut self.bin.slideshow {
            show.rows.iter_mut().zip(&show.slides).for_each(|(row, slide)| *row = place(*row, &slide.media));
        }
        let at = place(ix, &self.bin.up);
        if self.live_ix.is_some() {
            let cue = self.cue.map(|cue| place(cue, &None));
            self.build_slides(cx);
            (self.live_ix, self.cue) = (Some(at), cue);
        } else {
            let slides = slide_items(&self.media_shown(item));
            if let Some(on_air) = &mut self.places.on_air {
                (on_air.slides, on_air.ix) = (slides, at);
            }
        }
        self.media_waits();
    }

    /// The slide that went up last waits for the next one if its item has another in its place by now.
    fn media_waits(&mut self) {
        let Some((item @ Item::Media { .. }, at)) = self.custom_on_screen() else { return };
        let looks = |m: &Arc<Shown>| (m.source.clone(), m.fill, m.repeat);
        let there = self.media_shown(item).get(at).filter(|m| !matches!(m.source, Source::Audio(_))).map(looks);
        self.live_waits = there != self.bin.up.as_ref().map(looks);
    }

    /// The page that went up last is past the end of the file that took its file's place, and its new last page is next.
    pub(super) fn past_the_end(&self) -> bool {
        let there = self.live_ix.and_then(|ix| page(&self.bin.slides.get(ix).cloned()));
        there.is_some() && page(&self.bin.up) > there
    }

    /// The new file goes again when it takes no place.
    pub(super) fn replace_file(&mut self, id: i64, new: &Media, window: &mut Window, cx: &mut Context<Self>) {
        crate::media::written(&new.path, cx);
        let old = self.media_file(id).cloned();
        let swapped = if old.is_some() { self.swap_file(id, new, window, cx) } else { Ok(None) };
        let (Ok(Some(on_screen)), Some(old)) = (&swapped, old) else {
            _ = std::fs::remove_file(&new.path);
            if self.report(swapped, window, cx).is_some() {
                Notice::warning(t!("Those slides were deleted from Media, so nothing was replaced.")).show(window, cx);
            }
            return;
        };
        let message = match on_screen {
            true => t!("Replaced \"%{name}\". The slide on the screen stays until you show another.", name = old.name),
            false => t!("Replaced \"%{name}\".", name = old.name),
        };
        self.offer_undo(service::Removed::File(id, old), message.into(), window, cx);
    }

    pub(super) fn put_back_file(&mut self, id: i64, old: &Media, window: &mut Window, cx: &mut Context<Self>) {
        let swapped = self.swap_file(id, old, window, cx);
        if let Some(None) = self.report(swapped, window, cx) {
            Notice::warning(t!("Can't undo: those slides were deleted from Media")).show(window, cx);
        }
    }

    fn rename_media(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.media_file(id).map(|m| m.name.clone()) else { return };
        let labels = (tk!("Rename media"), "", tk!("Rename"));
        self.ask_text(labels, name, move |this, name, window, cx| {
            named(&name)?;
            let renamed = this.db.rename_media(id, &name);
            this.report(renamed, window, cx);
            this.reload_media(window, cx);
            // Loaded from this tab, the file is the centre pane's title and slide: renamed there too. A service item
            // keeps the name it was added with.
            if let (None, Some(Item::Media { ids, name: title, .. })) = (this.loaded_item, &mut this.custom)
                && ids.as_slice() == [id]
            {
                *title = name;
                this.rebuild_media(cx);
            }
            Ok(())
        }, window, cx);
    }

    fn rebuild_media(&mut self, cx: &mut Context<Self>) {
        if let Some(item @ Item::Media { .. }) = self.custom.clone() {
            let prefs = self.prefs.read(cx).clone();
            self.build_media(&item, &prefs);
        }
    }

    fn edit_times(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.media_file(id).filter(|m| m.kind == MediaKind::Video) else { return };
        let (clip, length) = (m.clip, m.duration_ms);
        let mut field = |ms: u64, empty: &'static str| {
            let set = if ms > 0 { clock(ms as f64 / 1000.) } else { String::new() };
            cx.new(|cx| InputState::new(window, cx).placeholder(t!(empty)).default_value(set))
        };
        let start = field(clip.start_ms, tk!("The beginning"));
        let end = field(clip.end_ms, tk!("The end"));
        let refused = cx.new(|_| None::<SharedString>);
        let this = cx.entity().downgrade();
        let field = start.clone();
        dialog::open(Some(start.focus_handle(cx)), window, cx, move |_, cx| {
            let time = |label: &'static str, input: &Entity<InputState>| {
                parts::labeled(t!(label), parts::field(input, t!(label), parts::NORMAL)).flex_1()
            };
            let times = h_flex().gap_3().child(time(tk!("Starts at"), &start)).child(time(tk!("Ends at"), &end));
            let note = t!(
                "Only this part of the video plays. Type times like 0:12 or 1:05. If the video is on the screen now, the change counts from the next time you show it."
            );
            let body = v_flex()
                .gap_3()
                .child(times)
                .children(refused.read(cx).clone().map(dialog::problem))
                .child(div().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(words(note)));
            let (this, start, end, refused) = (this.clone(), start.clone(), end.clone(), refused.clone());
            Dialog::new(t!("Start and end"), body).width(380.).main(t!("Save"), move |window, cx| {
                match typed_times(&start.read(cx).value(), &end.read(cx).value(), length) {
                    Ok(times) => {
                        _ = this.update(cx, |this, cx| this.set_times(id, times, window, cx));
                        window.close_dialog(cx);
                    }
                    Err(why) => {
                        let why = t!(why, length = clock(length as f64 / 1000.));
                        refused.update(cx, |r, _| *r = Some(why.into()));
                        window.refresh();
                    }
                }
            })
        });
        field.update(cx, |s, cx| s.select_all(window, cx));
    }

    /// From its next showing on: the one on screen plays on.
    fn set_times(&mut self, id: i64, (start_ms, end_ms): (u64, u64), window: &mut Window, cx: &mut Context<Self>) {
        let Some(volume) = self.media_file(id).map(|m| m.clip.volume) else { return };
        let set = self.db.set_media_clip(id, Clip { volume, start_ms, end_ms });
        self.report(set, window, cx);
        self.reload_media(window, cx);
        // Loaded, it says so under its title, and a showing cued at the old start is opened again at the new one.
        self.rebuild_media(cx);
    }

    pub fn qa_video_times(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.bin.files.iter().find(|m| m.name == name).map(|m| m.id) {
            self.edit_times(id, window, cx);
        }
    }

    fn confirm_delete_media(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, path)) = self.media_file(id).map(|m| (m.name.clone(), m.path.clone())) else { return };
        let used = {
            let name = name.clone();
            move |users: Vec<String>, window: &mut Window, cx: &mut App| {
                let users = users.join(", ");
                let message = t!("\"%{name}\" is still used by %{users}. Remove it there first.", name = name, users = users);
                Notice::warning(message).show(window, cx);
            }
        };
        let Some(users) = self.report(self.db.media_users(id), window, cx) else { return };
        if !users.is_empty() {
            return used(users, window, cx);
        }
        let this = cx.entity().downgrade();
        let question = Question::new(
            t!("Delete \"%{name}\"?", name = name),
            t!("It is removed from Media, and its copy from the library folder. This can't be undone."),
            t!("Delete"),
        );
        ask_final(question, window, cx, move |window, cx| {
            _ = this.update(cx, |this, cx| {
                let Some(users) = this.report(this.db.delete_media(id), window, cx) else { return };
                if !users.is_empty() {
                    used(users, window, cx);
                } else {
                    crate::media::forget(&path, cx);
                    this.places.media_deleted(id);
                }
                this.reload_media(window, cx);
            });
        });
    }

    fn set_media_options(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.loaded_item {
            self.update_item(id, |it| it.item = item.clone(), window, cx);
        }
        if let (Some(audio), Item::Media { repeat, .. }) = (&mut self.bin.audio, &item) {
            audio.player.repeat = *repeat;
        }
        self.custom = Some(item);
        self.recent_changed();
        self.restyle(cx);
        // Locked, the output stays as it is.
        if !self.cleared
            && self.over.is_none()
            && !self.output_locked
            && let Some(ix) = self.live_ix
        {
            let live = self.live.read(cx).clone();
            let muted = self.bin.slideshow.take().map_or_else(HashSet::new, |show| show.muted);
            self.restart_slideshow(ix, live, muted, cx);
        }
    }

    pub(super) fn render_media_options(
        &self,
        button: impl Fn(&'static str, IconName, Option<SharedString>) -> Button,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(Item::Media { ids, name, fill, advance, repeat }) = self.custom.clone() else { return None };
        let kinds: Vec<MediaKind> = ids.iter().filter_map(|id| self.media_file(*id)).map(|m| m.kind).collect();
        let pictures = kinds.iter().any(|k| matches!(k, MediaKind::Image | MediaKind::Pdf));
        let plays = kinds.iter().any(|k| matches!(k, MediaKind::Video | MediaKind::Audio));
        let entity = cx.entity().downgrade();
        let label: SharedString = match advance {
            Some(s) => t!("Every %{seconds} s", seconds = s).into(),
            None if fill => t!("Fill").into(),
            None => t!("Fit").into(),
        };
        Some(
            button("media-options", IconName::Settings2, Some(label.clone()))
                .accessibility_label(label)
                .tooltip(t!("How this media shows"))
                .dropdown_menu(move |menu, _, _| {
                    let choose = |menu: PopupMenu, label: SharedString, checked: bool, item: Item| {
                        let entity = entity.clone();
                        menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, window, cx| {
                            _ = entity.update(cx, |this, cx| this.set_media_options(item.clone(), window, cx));
                        }))
                    };
                    let with = |fill: bool, advance: Option<u32>, repeat: bool| Item::Media { ids: ids.clone(), name: name.clone(), fill, advance, repeat };
                    let menu = choose(menu, t!("Fit, with black bars").into(), !fill, with(false, advance, repeat));
                    let mut menu = choose(menu, t!("Fill the screen").into(), fill, with(true, advance, repeat));
                    if pictures {
                        menu = choose(menu.separator(), advance_label(None), advance.is_none(), with(fill, None, repeat));
                        for s in ADVANCE {
                            menu = choose(menu, advance_label(Some(s)), advance == Some(s), with(fill, Some(s), repeat));
                        }
                    }
                    if plays {
                        menu = choose(menu.separator(), t!("Play again at the end").into(), repeat, with(fill, advance, !repeat));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    pub(super) fn media_times(&self, cx: &App) -> Vec<SharedString> {
        clock_texts(self.media_clocks(cx))
    }

    /// What `media_times` says, as numbers: a wireless stage screen ticks them itself.
    pub(super) fn media_clocks(&self, cx: &App) -> Vec<MediaClock> {
        let mut clocks = vec![];
        let live = self.live.read(cx);
        if let Some((path, take)) = live.media.as_deref().and_then(Shown::sound)
            && let Some(video) = crate::video::progress(path, take, cx)
        {
            clocks.push(MediaClock { text: tk!("Video %{time} left"), left: video.length - video.at, running: video.plays() });
        }
        clocks.extend(self.clocks_beside_video());
        clocks
    }

    fn clocks_beside_video(&self) -> Vec<MediaClock> {
        let mut clocks = vec![];
        if let Some(show) = self.bin.slideshow.as_ref().filter(|show| show.slides.len() > 1) {
            let left = show.left.unwrap_or_else(|| show.due.saturating_duration_since(Instant::now())).as_secs_f64().ceil();
            clocks.push(MediaClock { text: tk!("Next slide in %{time}"), left, running: show.left.is_none() });
        }
        if let Some(audio) = &self.bin.audio
            && let Some(length) = audio.player.duration()
            && !audio.player.ended()
        {
            let (left, running) = (length - audio.player.position(), !audio.player.paused());
            clocks.push(MediaClock { text: tk!("Audio %{time} left"), left, running });
        }
        clocks
    }

    /// The live video's own time is with its controls.
    pub(super) fn render_media_times(&self, cx: &App) -> Option<Div> {
        let times = clock_texts(self.clocks_beside_video());
        (!times.is_empty()).then(|| {
            div().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(SharedString::from(times.join(" · ")))
        })
    }

    /// The sliders are made here, not when the video goes up, off the key's way to the output.
    fn video_controls(&mut self, live: &Live, cx: &mut Context<Self>) -> Option<&Video> {
        let shown = live.media.as_deref().and_then(Shown::sound);
        if self.bin.video.as_ref().map(|video| (video.path.as_path(), video.take)) != shown {
            self.bin.video = shown.map(|(path, take)| {
                let position = cx.new(|_| SliderState::new().min(0.).max(1.));
                let saved = self.clip_of(path).volume;
                let volume = volume_slider(if crate::output::muted(take, cx) { 0. } else { saved }, cx);
                let audible = if saved > 0. { saved } else { 1. };
                let sliders = [cx.subscribe(&position, Self::video_position), cx.subscribe(&volume, Self::video_volume)];
                Video { path: path.to_path_buf(), take, position, volume, audible, seeking: false, _sliders: sliders }
            });
        }
        self.bin.video.as_ref()
    }

    fn video_volume(&mut self, _: Entity<SliderState>, event: &SliderEvent, cx: &mut Context<Self>) {
        let Some((path, take)) = self.bin.video.as_ref().map(|video| (video.path.clone(), video.take)) else { return };
        match event {
            SliderEvent::Change(v) => {
                let clip = Clip { volume: v.start(), ..self.clip_of(&path) };
                crate::video::set_clip(&path, clip, cx);
                self.mute(&path, take, false, cx);
            }
            SliderEvent::Release(v) => {
                if let Some(video) = self.bin.video.as_mut().filter(|_| v.start() > 0.) {
                    video.audible = v.start();
                }
                self.save_volume(&path, v.start());
            }
        }
        // The speaker shows whether it is heard.
        self.redraw([Some(&self.panes.preview)], cx);
    }

    fn mute(&mut self, path: &std::path::Path, take: u64, mute: bool, cx: &mut App) {
        crate::output::set_muted(take, mute, cx);
        if let Some(show) = &mut self.bin.slideshow {
            if mute { show.muted.insert(path.to_path_buf()) } else { show.muted.remove(path) };
        }
    }

    /// Also while the output is locked, like the volume.
    fn toggle_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Video { path, take, volume, audible, .. }) = &self.bin.video else { return };
        let (path, take, slider, audible) = (path.clone(), *take, volume.clone(), *audible);
        let clip = self.clip_of(&path);
        let to = if crate::output::muted(take, cx) {
            self.mute(&path, take, false, cx);
            clip.volume
        } else if clip.volume > 0. {
            self.mute(&path, take, true, cx);
            0.
        } else {
            crate::video::set_clip(&path, Clip { volume: audible, ..clip }, cx);
            self.save_volume(&path, audible);
            audible
        };
        slider.update(cx, |s, cx| s.set_value(to, window, cx));
        self.redraw([Some(&self.panes.preview)], cx);
    }

    /// The room sees one jump, when it is let go.
    fn video_position(&mut self, _: Entity<SliderState>, event: &SliderEvent, cx: &mut Context<Self>) {
        let Some(video) = &mut self.bin.video else { return };
        video.seeking = matches!(event, SliderEvent::Change(_));
        if let SliderEvent::Release(to) = event {
            let (to, take, this, window) = (f64::from(to.start()), video.take, cx.weak_entity(), self.bin.window);
            cx.defer(move |cx| {
                _ = window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.seek_video(take, to, window, cx)));
            });
        }
        self.redraw([Some(&self.panes.preview)], cx);
    }

    fn seek_video(&mut self, take: u64, to: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.bin.video.as_ref().filter(|video| video.take == take).map(|video| video.path.clone()) else { return };
        if !self.locked_out(window, cx) {
            crate::video::seek(&path, take, to, cx);
            self.video_moved(cx);
        }
    }

    /// None while it loads too.
    pub(super) fn live_video(&self, cx: &App) -> Option<(PathBuf, u64, crate::video::Progress)> {
        let (path, take) = self.live.read(cx).media.as_deref().and_then(Shown::sound)?;
        Some((path.to_path_buf(), take, crate::video::progress(path, take, cx)?))
    }

    pub(super) fn toggle_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, take, video)) = self.live_video(cx) else { return };
        if self.locked_out(window, cx) {
            return;
        }
        let pause = video.plays();
        crate::video::set_paused(&path, take, pause, cx);
        self.hold_slideshow(pause, cx);
        self.video_moved(cx);
    }

    /// The outputs and the stage draw what the video does now: one that had stopped is drawn only once a second.
    fn video_moved(&mut self, cx: &mut Context<Self>) {
        self.live.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The position, and Pause, the volume and the time under it, there as long as the video is, so nothing under them
    /// moves as it loads.
    pub(super) fn render_video_position(&mut self, live: &Live, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let on_screen = self.seen(cx) == Tally::Live;
        let Video { path, take, position, volume, seeking, .. } = self.video_controls(live, cx)?;
        let (slider, volume, seeking) = (position.clone(), volume.clone(), *seeking);
        let progress = crate::video::progress(path, *take, cx).filter(|video| video.length > 0.);
        if let Some(video) = progress {
            let (at, length) = (video.at as f32, video.length as f32);
            slider.update(cx, |s, cx| {
                if s.max_value() != length {
                    s.set_max(length, window, cx);
                    s.set_step((length / 100.).clamp(0.1, 1.), window, cx);
                }
                if !seeking && (s.value().start() - at).abs() > 0.05 {
                    s.set_value(at, window, cx);
                }
            });
        }
        let held = slider.read(cx);
        let (to, share) = (f64::from(held.value().start()), held.value().start() / held.max_value());
        // Over the thumb, for the place the video goes to.
        let time = seeking.then(|| {
            let time = parts::tag(clock(to), parts::Tag::Strong, cx).flex_none();
            h_flex().absolute().left(relative(share)).bottom(relative(1.)).w(px(0.)).justify_center().child(time)
        });
        let playing = progress.is_none_or(|video| video.plays());
        let name = if playing { t!("Pause") } else { t!("Play") };
        let silent = volume.read(cx).value().start() == 0.;
        let speaker = if silent { IconName::VolumeX } else { IconName::Volume2 };
        let palette = crate::look::palette(cx);
        let color = if on_screen { palette.live } else { palette.primary };
        // As long as its end will be: 9:59 becomes 10:00. In large text a long video's length would leave the volume no room.
        let width = |times: String| times_width(&times, window, cx);
        let both_w = progress.map_or(0., |video| width(format!("{0} / {0}", clock(video.length))));
        let beside = f32::from(scaled_px(2. * parts::NORMAL + 2. * 8. + 3. * 4., cx)) - 8. + VOLUME_MIN;
        let both = beside + both_w <= Frame::of(window).preview_w();
        let times_w = if both { both_w } else { progress.map_or(0., |video| width(clock(video.length))) };
        let times = progress.map(|video| {
            let at = clock(if seeking { to } else { video.at });
            if both { format!("{at} / {}", clock(video.length)) } else { at }
        });
        // Only Tab gives a bar the keys: a press with any button leaves them with the slides.
        let bar = || {
            div().key_context("Bar").capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.prevent_default();
                this.rest_focus(window, cx);
            }))
        };
        let volume = Slider::new(&volume).accessibility_label(t!("Video volume"));
        Some(
            v_flex()
                .child(
                    bar()
                        .relative()
                        .child(
                            Slider::new(&slider)
                                .bg(color)
                                .text_color(color)
                                .accessibility_label(t!("Video position"))
                                .disabled(progress.is_none()),
                        )
                        .children(time),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            parts::round(Button::new("video-play"), true)
                                .ghost()
                                // Its icon, not its round edge, starts where the bar does.
                                .ml(px(-8.))
                                .icon(if playing { IconName::Pause } else { IconName::Play })
                                .accessibility_label(name.clone())
                                .tooltip(format!("{name} ({})", key_label("secondary-shift-p")))
                                .disabled(progress.is_none())
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_video(window, cx))),
                        )
                        .child(
                            parts::icon_button("video-mute", speaker, if silent { t!("Unmute") } else { t!("Mute") })
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_mute(window, cx))),
                        )
                        .child(bar().flex_1().min_w(px(VOLUME_MIN)).mx_2().child(volume))
                        .children(times.map(|times| {
                            div()
                                .flex_none()
                                .min_w(px(times_w))
                                .text_right()
                                .typed(Type::Small)
                                .text_color(palette.secondary)
                                .whitespace_nowrap()
                                .child(times)
                        })),
                ),
        )
    }

    pub(super) fn qa_media(&self, state: &mut crate::qa::State, cx: &App) {
        let live = self.live.read(cx);
        state.video_volume = live.media.as_ref().and_then(|m| m.sound()).map(|(path, _)| self.clip_of(path).volume);
        if let crate::theme::Background::Video(path) = &live.theme.background {
            state.background_at = crate::video::progress(path, 0, cx).map(|video| (video.at * 10.).round() / 10.);
        }
        if let Some((path, take)) = live.media.as_deref().and_then(Shown::sound)
            && let Some(video) = crate::video::progress(path, take, cx)
        {
            state.video_at = Some((video.at * 10.).round() / 10.);
            state.video_playing = video.plays();
            state.video_heard = crate::video::heard(path, take, cx);
        }
        if let Some(video) = &self.bin.video {
            state.video_speaker = Some(video.volume.read(cx).value().start());
            let place = |slider: &Entity<SliderState>| {
                let bar = slider.read(cx).bounds();
                Some([bar.left(), bar.center().y, bar.size.width].map(|at| f32::from(at).round() as u16))
            };
            (state.video_slider, state.video_volume_slider) = (place(&video.position), place(&video.volume));
        }
        state.media_details = self.bin.files.iter().map(detail).collect();
        state.media_times = self.media_times(cx).join(" · ");
        if let Some(audio) = &self.bin.audio {
            state.audio = Some(audio.name.to_string());
            state.audio_playing = !audio.player.paused() && !audio.player.ended();
            state.audio_at = audio.player.position() as u64;
            state.audio_volume = Some(audio.volume.read(cx).value().start());
            let middle = audio.position.read(cx).bounds().center();
            state.audio_slider = Some([middle.x, middle.y].map(|at| f32::from(at).round() as u16));
        }
    }

    /// The row of the loaded file, or none that is in view now.
    fn loaded_media_row_in_view(&self, cx: &App) -> Option<usize> {
        let Some(Item::Media { ids, .. }) = &self.custom else { return None };
        let query = self.bin.search.read(cx).value().trim().to_lowercase();
        let mut shown = self.bin.lower.iter().zip(&self.bin.files).filter(|(name, _)| name.contains(&query));
        let ix = shown.position(|(_, file)| ids.contains(&file.id))?;
        let rows = self.bin.rows.0.borrow();
        let (list, all) = (rows.base_handle.bounds().size.height, rows.last_item_size?);
        let row = all.item.height;
        let top = row * ix as f32 + rows.base_handle.offset().y;
        (top >= px(-1.) && top + row <= list + px(1.)).then_some(ix)
    }

    /// The audio player appears under the lists and makes them shorter: what is live or loaded stays in view if it was.
    pub(super) fn keep_row_in_view(&mut self, cx: &mut Context<Self>) {
        if self.tab == TAB {
            if let Some(ix) = self.loaded_media_row_in_view(cx) {
                self.bin.rows.scroll_to_item(ix, ScrollStrategy::Nearest);
            }
            return;
        }
        let song = |id: Option<i64>| self.songs.iter().position(|song| Some(song.id) == id);
        let (rows, chosen) = match self.tab {
            0 => (&self.song_rows, [song(self.song_on_screen()), song(self.song.as_ref().map(|song| song.id))]),
            2 => (&self.service_rows, [self.ix_of(self.live_item), self.ix_of(self.loaded_item)]),
            _ => return,
        };
        let view = rows.viewport_bounds();
        let in_view = |ix: &usize| {
            rows.bounds_for_item(*ix).is_some_and(|row| row.top() >= view.top() - px(1.) && row.bottom() <= view.bottom() + px(1.))
        };
        let Some(ix) = chosen.into_iter().flatten().find(in_view) else { return };
        let (rows, pane) = (rows.clone(), self.panes.library.clone());
        // Once this frame has measured the shorter list.
        cx.defer(move |cx| {
            rows.scroll_to_reveal_item(ix);
            pane.update(cx, |_, cx| cx.notify());
        });
    }

    pub(super) fn render_audio(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let audio = self.bin.audio.as_ref()?;
        let theme = cx.theme();
        let playing = !audio.player.paused() && !audio.player.ended();
        let at = audio.player.position();
        let times = match audio.player.duration() {
            Some(length) => format!("{} / {}", clock(at), clock(length)),
            None => clock(at),
        };
        let name = audio.name.clone();
        // The time is whole; the volume gives way to it, and goes beside the position when nothing worth having is left.
        let times_w = times_width(&times, window, cx);
        let room = f32::from(self.library_inner(cx)) - 4. * LIST_PAD - f32::from(scaled_px(parts::NORMAL + parts::SMALL + 3. * 8., cx)) - times_w;
        let volume = |w: f32| volume_row(&audio.volume, t!("Audio volume"), cx).flex_none().w(px(w));
        let above = room >= 62.;
        Some(
            v_flex()
                .id("audio-player")
                .role(Role::Group)
                .aria_label(t!("Audio"))
                .flex_none()
                .mx(px(LIST_PAD))
                .px(px(LIST_PAD))
                .pt_3()
                .pb_3()
                .gap_2()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    watched(h_flex())
                        .gap_2()
                        .child(
                            parts::round(Button::new("audio-play"), true)
                                .primary()
                                .icon(if playing { IconName::Pause } else { IconName::Play })
                                .accessibility_label(if playing { t!("Pause") } else { t!("Play") })
                                .tooltip(if playing { t!("Pause") } else { t!("Play") })
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_audio(window, cx))),
                        )
                        .child(
                            v_flex()
                                .id("audio-name")
                                .flex_1()
                                .min_w(px(times_w))
                                .child(div().typed(Type::Name).truncate().child(name.clone()))
                                .child(div().typed(Type::Small).text_color(crate::look::secondary(false, cx)).whitespace_nowrap().child(times))
                                .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx)),
                        )
                        .when(above, |d| d.child(volume(room.min(78.))))
                        .child(
                            parts::icon_button("audio-stop", IconName::X, t!("Stop"))
                                .tooltip(t!("Stop and close the audio"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.bin.audio = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_4()
                        .child(div().flex_1().child(Slider::new(&audio.position).accessibility_label(t!("Audio position"))))
                        .when(!above, |d| d.child(volume(78.))),
                ),
        )
    }

    pub(super) fn render_media(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.bin.search.read(cx).value().trim().to_lowercase();
        // Rows by index into `files`: only the ones in view are built (`render_media_row`).
        let shown: Vec<usize> = self.bin.lower.iter().enumerate().filter(|(_, name)| name.contains(&query)).map(|(ix, _)| ix).collect();
        let picked: Vec<&Media> = self.bin.picked.iter().filter_map(|id| self.media_file(*id)).collect();
        let picked_item = (picked.len() > 1).then(|| item_of(&picked));
        let none_match = shown.is_empty();
        let empty = self.bin.files.is_empty();
        let copying = self.bin.copying;
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px(px(LIST_PAD))
                    .pb_2()
                    .gap_2()
                    .child(div().flex_1().child(parts::search_field(&self.bin.search, t!("Search media"), parts::LARGE).w_full()))
                    .child(
                        parts::round(Button::new("add-media"), false)
                            .icon(IconName::Plus)
                            .accessibility_label(t!("Add media"))
                            .tooltip(t!("Add images, videos, audio, PDFs or PowerPoint files (or drop them on the window)"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose_media_files(window, cx))),
                    ),
            )
            .when(copying > 0, |d| {
                let text = if copying == 1 { t!("Copying 1 file…") } else { t!("Copying %{count} files…", count = copying) };
                d.child(div().px(px(LIST_PAD + ROW_PAD)).py_1().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(text))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .when(!none_match, |d| {
                        let picked_item = picked_item.clone();
                        d.child(
                            uniform_list(
                                "media-list",
                                shown.len(),
                                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                                    range
                                        .filter_map(|ix| shown.get(ix).copied())
                                        .map(|ix| this.render_media_row(ix, picked_item.as_ref(), window, cx))
                                        .collect::<Vec<_>>()
                                }),
                            )
                            .track_scroll(&self.bin.rows)
                            .flex_1()
                            .px(px(LIST_PAD)),
                        )
                    })
                    .when(empty, |d| {
                        let body = match (MediaKind::Video.available(), MediaKind::Pdf.available()) {
                            (true, true) => t!("Add images, videos, audio, PDFs or PowerPoint files, or drop them here."),
                            (true, false) => t!("Add images, videos or audio, or drop them here."),
                            (false, true) => t!("Add images, PDFs or PowerPoint files, or drop them here."),
                            (false, false) => t!("Add images, or drop them here."),
                        };
                        let add = Button::new("first-media")
                            .icon(IconName::Plus)
                            .on_click(cx.listener(|this, _, window, cx| this.choose_media_files(window, cx)));
                        let add = (add, t!("Add media…").into());
                        d.child(super::songs::library_empty(IconName::Images, t!("No media yet"), body, vec![add], cx))
                    })
                    .when(!empty && none_match, |d| {
                        d.child(div().px(px(LIST_PAD + ROW_PAD)).py_2().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(t!("No media matches your search")))
                    }),
            )
            .when_some(picked_item.filter(|_| !picked.is_empty()), |d, show| {
                let count = picked.len();
                let add = show.clone();
                d.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .pl(px(LIST_PAD + ROW_PAD))
                        .pr(px(LIST_PAD))
                        .py_2()
                        .child(div().flex_1().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(t!("%{count} picked", count = count)))
                        .child(
                            parts::chip(Button::new("load-picked"), false)
                                .label(t!("Open"))
                                .tooltip(t!("Open the picked files as one slide show"))
                                .on_click(cx.listener(move |this, _, window, cx| this.load_media_item(show.clone(), window, cx))),
                        )
                        .child(
                            parts::chip(Button::new("add-picked"), false)
                                .label(t!("Add to service"))
                                .on_click(cx.listener(move |this, click, window, cx| {
                                    if !repeated(click) {
                                        this.add_to_service(add.clone(), window, cx);
                                    }
                                })),
                        )
                        .child(
                            parts::icon_button("clear-picked", IconName::X, t!("Unselect all"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.bin.picked.clear();
                                    cx.notify();
                                })),
                        ),
                )
            })
    }

    fn render_media_row(&mut self, ix: usize, picked_item: Option<&Item>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.bin.files.get(ix).cloned() else { return div().into_any_element() };
        let m = &m;
        let is_loaded = matches!(&self.custom, Some(Item::Media { ids, .. }) if ids.contains(&m.id));
        // Thumbnails read the cx mutably (they are made on demand), so before the theme is borrowed.
        let thumb = media_thumb(m, window, cx);
        let theme = cx.theme();
        let (id, kind) = (m.id, m.kind);
        let is_picked = self.bin.picked.contains(&id);
        let single = item_of(&[m]);
        let (entity, picked_item) = (cx.entity().downgrade(), picked_item.cloned());
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let (e1, e2, e3, e4, e5, e6) =
                (entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone());
            let (load, add) = (single.clone(), single.clone());
            let menu = menu
                .item(PopupMenuItem::new(t!("Open")).on_click(move |_, window, cx| {
                    _ = e1.update(cx, |this, cx| this.load_media_item(load.clone(), window, cx));
                }))
                .item(PopupMenuItem::new(t!("Add to service")).on_click(move |_, window, cx| {
                    _ = e2.update(cx, |this, cx| this.add_to_service(add.clone(), window, cx));
                }));
            let menu = match picked_item.clone().filter(|_| is_picked) {
                Some(show) => menu.item(PopupMenuItem::new(t!("Add the picked files as one slide show")).on_click(
                    move |_, window, cx| {
                        _ = e3.update(cx, |this, cx| this.add_to_service(show.clone(), window, cx));
                    },
                )),
                None => menu,
            };
            let menu = menu.separator();
            let menu = match kind {
                MediaKind::Video => menu.item(PopupMenuItem::new(t!("Start and end…")).on_click(move |_, window, cx| {
                    _ = e6.update(cx, |this, cx| this.edit_times(id, window, cx));
                })),
                MediaKind::Pdf if kind.available() => menu.item(PopupMenuItem::new(t!("Replace file…")).on_click(move |_, window, cx| {
                    _ = e6.update(cx, |this, cx| this.choose_replacement(id, window, cx));
                })),
                _ => menu,
            };
            menu.item(PopupMenuItem::new(t!("Rename…")).on_click(move |_, window, cx| {
                    _ = e5.update(cx, |this, cx| this.rename_media(id, window, cx));
                }))
                .item(PopupMenuItem::new(t!("Delete…")).on_click(move |_, window, cx| {
                    _ = e4.update(cx, |this, cx| this.confirm_delete_media(id, window, cx));
                }))
        };
        let spoken = match is_picked {
            true => t!("%{name}, %{detail}, picked", name = m.name, detail = detail(m)).into_owned(),
            false => format!("{}, {}", m.name, detail(m)),
        };
        // Picked rows look selected too; their check sits on the thumbnail, so nothing moves.
        let check = is_picked.then(|| parts::chosen_mark(cx).top_1().right_1());
        // One selected row for "⋯" and the keyboard: the file picked last, else the loaded item's first.
        let first = match (&self.custom, self.bin.picked.last()) {
            (_, Some(&picked)) => Some(picked),
            (Some(Item::Media { ids, .. }), None) => ids.first().copied(),
            _ => None,
        };
        let (key, is_sel) = (("media", id as u64), first == Some(id));
        let row = parts::list_row(h_flex().id(key), is_loaded || is_picked, cx)
            .h_full()
            .pl(px(THUMB_PAD))
            .gap_3()
            .aria_label(spoken)
            .child(
                div()
                    .relative()
                    .w(THUMB.width)
                    .h(THUMB.height)
                    .flex_none()
                    .rounded(parts::TIGHT)
                    .overflow_hidden()
                    .bg(theme.secondary)
                    .child(thumb)
                    .children(check),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    // File-style names differ at the end ("…_001_720p-2"): keep both ends.
                    .child(
                        div()
                            .typed(Type::Name)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(m.name.clone()),
                    )
                    .child(
                        div()
                            .typed(Type::Small)
                            .text_color(crate::look::secondary(is_loaded || is_picked, cx))
                            .truncate()
                            .child(detail(m)),
                    ),
            )
            .when(!self.row_menu_open(), |d| d.tooltip({
                let name = SharedString::from(m.name.clone());
                move |window, cx| {
                    let name = name.clone();
                    Tooltip::element(move |_, cx| {
                        v_flex().max_w(scaled(360.)).child(name.clone()).child(
                            div()
                                .typed(Type::Small)
                                .text_color(crate::look::secondary(false, cx))
                                .child(t!(
                                    "Click to load, %{keys}-click to pick for a slide show",
                                    keys = secondary_label()
                                )),
                        )
                    })
                    .build(window, cx)
                }
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.modifiers().secondary(cx) {
                    match this.bin.picked.iter().position(|p| *p == id) {
                        Some(at) => _ = this.bin.picked.remove(at),
                        None => this.bin.picked.push(id),
                    }
                    return cx.notify();
                }
                let Some(m) = this.media_file(id).cloned() else { return };
                this.load_media_item(item_of(&[&m]), window, cx);
            }));
        let row = self.with_menu(row, (key, m.name.clone().into()), (is_sel, true), None, menu, cx);
        div().w_full().h(scaled(ROW_H)).py(px(ROW_GAP / 2.)).child(row).into_any_element()
    }
}

fn slide_items(shown: &[Arc<Shown>]) -> Vec<SlideItem> {
    let pages = |m: &Shown| shown.iter().filter(|s| matches!(&s.source, Source::Page(p, _) if Some(p) == page_of(m))).count();
    let text = |m: &Shown| match &m.source {
        Source::Page(_, page) if pages(m) > 1 => t!("%{name} · page %{page}", name = m.name, page = page).into(),
        Source::Video(_) => t!("Video: %{name}", name = m.name).into(),
        Source::Audio(_) => t!("Audio: %{name} (plays in the background)", name = m.name).into(),
        _ => m.name.to_string(),
    };
    let item = |m: &Arc<Shown>| SlideItem { label: "".into(), text: text(m).into(), caption: "".into(), verses: None, chords: "".into() };
    shown.iter().map(item).collect()
}

/// Where slide `ix` of a media item is once its files have `after` slides each, not `before`: the same `page` of the same
/// file, else that file's last. Without `page`, the one `ix` was.
fn new_place(before: &[usize], after: &[usize], ix: usize, page: Option<u32>) -> usize {
    let (mut offset, mut start) = (ix, 0);
    for (was, now) in before.iter().zip(after) {
        if offset < *was {
            return start + page.map_or(offset, |page| page as usize - 1).min(now - 1);
        }
        (offset, start) = (offset - was, start + now);
    }
    start.saturating_sub(1)
}

fn page(m: &Option<Arc<Shown>>) -> Option<u32> {
    m.as_ref().and_then(|m| m.page())
}

fn page_of(m: &Shown) -> Option<&PathBuf> {
    match &m.source {
        Source::Page(path, _) => Some(path),
        _ => None,
    }
}

/// A thumbnail in its padding, and the gap to the next row.
const ROW_H: f32 = 62.;
const THUMB: Size<Pixels> = size(px(80.), px(45.));
/// Round a thumbnail in its row, whose corners go round it.
const THUMB_PAD: f32 = 7.;

fn media_thumb(m: &Media, window: &Window, cx: &mut App) -> AnyElement {
    let icon = |icon: IconName| {
        div().absolute().inset_0().flex().items_center().justify_center().child(Icon::new(icon))
    };
    let made = match m.kind {
        MediaKind::Image => crate::media::image_thumb(&m.path, window, cx),
        MediaKind::Pdf => crate::media::page_image(&m.path, 1, true, Some(window), cx),
        MediaKind::Video => {
            let still = crate::media::video_still(&m.path, window, cx);
            let still = still.map(|still| crate::media::picture_file(still, ObjectFit::Cover, parts::TIGHT));
            let on_still = still.is_some();
            return div()
                .size_full()
                .children(still)
                .child(icon(IconName::Play).when(on_still, |d| d.text_color(white())))
                .into_any_element();
        }
        MediaKind::Audio => return icon(IconName::Music).into_any_element(),
    };
    match made {
        Some(png) => crate::media::picture(png, ObjectFit::Contain).rounded(parts::TIGHT).into_any_element(),
        None => div().into_any_element(),
    }
}

fn plain_media_error(name: &str, e: &anyhow::Error) -> String {
    let raw = format!("{e:#}").to_lowercase();
    if raw.contains("file is missing") || raw.contains("no such file") {
        t!("Can't play \"%{name}\" because the file is missing.", name = name).into_owned()
    } else if raw.contains("copy-protected") {
        t!("Can't play \"%{name}\" because it is copy-protected.", name = name).into_owned()
    } else if raw.contains("no decoder") || raw.contains("gstreamer") || raw.contains("media foundation") {
        t!(
            "Can't play \"%{name}\". Try converting it to an MP4 video or MP3 audio file.",
            name = name
        )
        .into_owned()
    } else {
        t!("Can't play \"%{name}\". The file may be damaged or in an unsupported format.", name = name).into_owned()
    }
}

fn plain_probe_error(name: &str, kind: MediaKind, e: anyhow::Error) -> anyhow::Error {
    if e.chain().any(|c| c.downcast_ref::<crate::diag::UserError>().is_some()) {
        return e;
    }
    let raw = format!("{e:#}").to_lowercase();
    let message = if raw.contains("locked with a password") {
        t!("\"%{name}\" is locked with a password. Remove the password and try again.", name = name)
    } else if raw.contains("has no pages") {
        t!("\"%{name}\" has no pages.", name = name)
    } else if raw.contains("more than the") && raw.contains("pages") {
        t!("\"%{name}\" has too many pages to add to Media.", name = name)
    } else if raw.contains("isn't a picture") {
        t!("\"%{name}\" isn't a picture Worship Badi can read.", name = name)
    } else if matches!(kind, MediaKind::Video | MediaKind::Audio)
        && (raw.contains("no decoder") || raw.contains("gstreamer") || raw.contains("media foundation"))
    {
        t!(
            "Couldn't add \"%{name}\". Try converting it to an MP4 video or MP3 audio file.",
            name = name
        )
    } else {
        t!("Couldn't add \"%{name}\". The file may be damaged or in an unsupported format.", name = name)
    };
    e.context(crate::diag::UserError(message.into_owned()))
}

/// `claimed`: as in `db::import_media_as`.
pub(super) fn copy_in(dir: &std::path::Path, src: &std::path::Path, claimed: impl FnOnce(&std::path::Path)) -> anyhow::Result<Media> {
    let file = src.file_name().map_or_else(|| src.display().to_string(), |n| n.to_string_lossy().into_owned());
    let kind = MediaKind::of(src).ok_or_else(|| {
        crate::diag::user_error(t!("\"%{name}\" isn't a supported media file.", name = file))
    })?;
    let path = crate::db::import_media_as(dir, src, claimed)?;
    let (duration_ms, pages) = crate::media::probe(&path, kind)
        .map_err(|e| {
            _ = std::fs::remove_file(&path);
            plain_probe_error(&file, kind, e)
        })?;
    let name = src.file_stem().map_or_else(|| "Media".into(), |s| s.to_string_lossy().into_owned());
    Ok(Media { id: 0, name, path, kind, duration_ms, pages, clip: Clip::default() })
}

#[cfg(test)]
mod tests {
    use super::{advances, detail, plain_media_error, plain_probe_error, starts_track, typed_times, Duration, Instant, advance, item_of, keep_take, new_place};
    use crate::db::{Item, Media, MediaKind};
    use crate::media::{Shown, Source};
    use std::sync::Arc;

    #[test]
    fn a_page_keeps_its_place_when_a_file_has_other_pages() {
        let (long, short) = ([5, 3], [2, 3]);
        assert_eq!(new_place(&long, &short, 0, Some(1)), 0);
        assert_eq!(new_place(&long, &short, 3, Some(4)), 1, "past the end: the new last page, not the next file's");
        assert_eq!(new_place(&short, &long, 1, Some(4)), 3, "put back: where it was");
        assert_eq!(new_place(&long, &short, 6, Some(2)), 3, "a page of the other file");
        assert_eq!(new_place(&short, &long, 3, Some(2)), 6);
        assert_eq!(new_place(&long, &short, 6, None), 3);
        assert_eq!(new_place(&[1, 5], &[1, 2], 0, None), 0, "a picture before it");
    }

    #[test]
    fn media_and_probe_errors_hide_os_jargon() {
        let mf = anyhow::anyhow!("this system has no decoder for it (media engine error 4, 0xC00D36C4)");
        assert_eq!(plain_media_error("Intro.mov", &mf), "Can't play \"Intro.mov\". Try converting it to an MP4 video or MP3 audio file.");
        let locked = anyhow::anyhow!("/tmp/secret.pdf is locked with a password");
        let wrapped = plain_probe_error("secret.pdf", MediaKind::Pdf, locked);
        assert_eq!(
            crate::diag::plain_error(&wrapped, None),
            "\"secret.pdf\" is locked with a password. Remove the password and try again."
        );
        let too_many = anyhow::anyhow!("it has 250 pages, more than the 200 the media bin takes");
        let wrapped = plain_probe_error("big.pdf", MediaKind::Pdf, too_many);
        assert_eq!(crate::diag::plain_error(&wrapped, None), "\"big.pdf\" has too many pages to add to Media.");
    }

    #[test]
    fn a_slide_show_advances_when_due_and_loops() {
        let (now, every) = (Instant::now(), Duration::from_secs(8));
        assert_eq!(advance(0, 3, now + Duration::from_secs(1), now, every), None);
        assert_eq!(advance(0, 3, now, now, every), Some((1, now + every)));
        // A late timer doesn't skip slides or bunch the next one up.
        let late = now + Duration::from_secs(3);
        assert_eq!(advance(1, 3, now, late, every), Some((2, late + every)));
        assert_eq!(advance(2, 3, now, now, every), Some((0, now + every)));
        assert_eq!(advance(0, 0, now, now, every), None);
    }

    #[test]
    fn rebuilding_keeps_the_playing_video() {
        let video = |path: &str, take, fill| {
            Some(Arc::new(Shown { name: "v".into(), source: Source::Video(path.into()), fill, repeat: false, take }))
        };
        let kept = keep_take(&video("/m/a.mp4", 0, true), &video("/m/a.mp4", 7, false)).unwrap();
        assert_eq!((kept.take, kept.fill), (7, true));
        assert_eq!(keep_take(&video("/m/b.mp4", 0, false), &video("/m/a.mp4", 7, false)).unwrap().take, 0);
        assert_eq!(keep_take(&None, &video("/m/a.mp4", 7, false)), None);
    }

    #[test]
    fn a_slide_show_knows_its_slide_and_its_pace() {
        let custom = |advance| Item::Custom { title: "".into(), text: "".into(), theme_id: None, advance };
        assert_eq!((advances(&custom(None)), advances(&custom(Some(8)))), (None, Some(8)));
        // Out of a package: never a loop without a pause.
        assert_eq!(advances(&custom(Some(0))), Some(1));
        assert_eq!(advances(&Item::song(1, "".into())), None);
    }

    #[test]
    fn a_song_starts_its_track_unless_it_is_on() {
        // Nothing plays, or something else does; the same song shown again after its track ended too.
        assert!(starts_track(None, false) && starts_track(None, true));
        // It plays already, from another song or this one.
        assert!(!starts_track(Some(false), false) && !starts_track(Some(false), true));
        // The operator paused it: the same song loaded again leaves it, another song starts it from the top.
        assert!(!starts_track(Some(true), true) && starts_track(Some(true), false));
    }

    #[test]
    fn a_videos_times_are_typed_within_its_length() {
        assert_eq!(typed_times("", "", 200_000), Ok((0, 0)));
        assert_eq!(typed_times("0:12", " 1:05 ", 200_000), Ok((12_000, 65_000)));
        assert_eq!(typed_times("0:12", "", 200_000), Ok((12_000, 0)));
        assert_eq!(typed_times("0:00", "1:05", 200_000), Ok((0, 65_000)));
        // The whole length, as the list rounds it, is the file's own end; a longer time isn't in the file.
        assert_eq!(typed_times("0:12", "3:20", 199_600), Ok((12_000, 0)));
        assert_eq!(typed_times("", "3:21", 200_000), Err("The video is only %{length} long."));
        assert_eq!(typed_times("3:20", "", 200_000), Err("The video is only %{length} long."));
        assert_eq!(typed_times("1:05", "0:12", 200_000), Err("The end must be after the start."));
        assert_eq!(typed_times("0:12", "0:12", 200_000), Err("The end must be after the start."));
        assert_eq!(typed_times("", "0:00", 200_000), Err("The end must be after the start."));
        for (start, end) in [("soon", ""), ("", "1:5"), ("0:12", "end")] {
            assert_eq!(typed_times(start, end, 200_000), Err("Type a time like 0:12 or 1:05, or leave the field empty."));
        }
        // A file that didn't say how long it is.
        assert_eq!(typed_times("1:00:00", "2:00:00", 0), Ok((3_600_000, 7_200_000)));
    }

    #[test]
    fn a_row_says_which_part_of_a_video_plays() {
        let row = |start_ms, end_ms| {
            let clip = crate::db::Clip { start_ms, end_ms, ..Default::default() };
            detail(&Media { id: 1, name: "x".into(), path: "/m/x".into(), kind: MediaKind::Video, duration_ms: 200_000, pages: 0, clip })
        };
        assert_eq!(row(0, 0), "Video · 3:20");
        assert_eq!(row(12_000, 65_000), "Video · 0:12–1:05 of 3:20");
        assert_eq!(row(12_000, 0), "Video · 0:12–3:20 of 3:20");
        // Times the file no longer has play all of it.
        assert_eq!(row(300_000, 0), "Video · 3:20");
    }

    #[test]
    fn picked_files_make_one_item_named_after_the_first() {
        let file = |id, name: &str| Media { id, name: name.into(), path: "/m/x".into(), kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Default::default() };
        let (a, b, c) = (file(3, "Welcome"), file(1, "Coffee"), file(2, "Kids"));
        assert_eq!(item_of(&[&a]), Item::Media { ids: vec![3], name: "Welcome".into(), fill: false, advance: None, repeat: false });
        let Item::Media { ids, name, .. } = item_of(&[&a, &b, &c]) else { unreachable!() };
        assert_eq!((ids, name.as_str()), (vec![3, 1, 2], "Welcome and 2 more"));
    }
}
