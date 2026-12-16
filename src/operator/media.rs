//! The Media tab (fifth library tab): the media bin's images, videos, audio and PDFs, imported
//! with a button or by dropping files. A media item loads as slides like a song; audio plays in
//! the background with its controls in the preview pane; an item may advance by itself, looping.
use super::*;
use crate::db::{Clip, Media};
use crate::media::{MediaKind, Shown, Source, clock, new_take, parse_clock};
use crate::video::Player;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use std::path::PathBuf;
use std::time::Duration;

/// The Media tab's index in the library's tab bar.
pub(super) const TAB: usize = 4;

/// Seconds between slides the options menu offers for a slide show.
pub(super) const ADVANCE: [u32; 6] = [5, 8, 10, 15, 20, 30];

/// A media time left (`Operator::media_clocks`): its sentence (an English key with `%{time}`), the seconds left and
/// whether they run down now.
pub(super) struct MediaClock {
    pub text: &'static str,
    pub left: f64,
    pub running: bool,
}

/// What the operator shows of the audio (`render_audio`, `media_times`): paused, ended, its position and
/// time left as the clock reads them.
type Readout = (bool, bool, String, Option<String>);

fn readout(player: &Player) -> Readout {
    let at = player.position();
    (player.paused(), player.ended(), clock(at), player.duration().map(|length| clock(length - at)))
}

/// The media bin's state in the operator.
pub(super) struct Bin {
    /// Every file in the bin, by name.
    files: Vec<Media>,
    /// Each file's name in lower case, for the search, beside `files`.
    lower: Vec<String>,
    pub(super) search: Entity<InputState>,
    /// Rows ⌘-clicked for a slide show, in click order.
    picked: Vec<i64>,
    /// Files being copied in.
    copying: usize,
    /// The loaded media item's slides, beside `Operator.slides`; empty for any other item.
    pub(super) slides: Vec<Arc<Shown>>,
    audio: Option<Audio>,
    /// The volume slider of the video on screen, by its file.
    video: Option<(PathBuf, Entity<SliderState>, Subscription)>,
    slideshow: Option<Slideshow>,
    /// The operator window, for the audio sliders, which want one to change.
    window: AnyWindowHandle,
}

/// An audio file playing in the background, whatever the output shows.
struct Audio {
    player: Player,
    name: SharedString,
    path: PathBuf,
    /// Where it is, as a share of its length; dragging it seeks.
    position: Entity<SliderState>,
    volume: Entity<SliderState>,
    /// The position slider is held: polling leaves it alone.
    seeking: bool,
    /// What the operator last drew of it (`readout`): polling redraws only when that changes.
    shown: Readout,
    /// Started in practice: it stops when practice ends.
    practice: bool,
    _poll: Task<()>,
    _sliders: [Subscription; 2],
}

/// A media item's or custom slide's slides advancing by themselves, round and round, until the operator shows
/// something else. Keeps its own slides, so loading another item doesn't stop it.
struct Slideshow {
    slides: Vec<Live>,
    /// Where each of them is in the item as it is now: edited while the output is locked, it has other slides already.
    rows: Vec<usize>,
    at: usize,
    every: Duration,
    /// When the next slide goes up.
    due: Instant,
    _tick: Task<()>,
}

impl Bin {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Operator>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search media")));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        // The placeholder is made once: made again in the new language.
        cx.observe_global_in::<crate::i18n::Language>(window, |this, window, cx| {
            this.bin.search.update(cx, |s, cx| s.set_placeholder(t!("Search media"), window, cx));
        })
        .detach();
        Bin {
            files: vec![],
            lower: vec![],
            search,
            picked: vec![],
            copying: 0,
            slides: vec![],
            audio: None,
            video: None,
            slideshow: None,
            window: window.window_handle(),
        }
    }

    /// Practice ended: the slide show stops, and the audio started in it. Music that played before plays on.
    pub(super) fn leave_practice(&mut self) {
        self.slideshow = None;
        self.audio.take_if(|audio| audio.practice);
    }
}

/// The slide a show moves to and when the one after it is due, once `due` has come: the next
/// slide, back to the first after the last.
fn advance(at: usize, len: usize, due: Instant, now: Instant, every: Duration) -> Option<(usize, Instant)> {
    (len > 0 && now >= due).then(|| ((at + 1) % len, now + every))
}

/// The seconds between `item`'s slides when it advances by itself. Never 0, whatever a package says.
pub(super) fn advances(item: &Item) -> Option<u32> {
    match item {
        Item::Media { advance, .. } | Item::Custom { advance, .. } => advance.map(|secs| secs.max(1)),
        _ => None,
    }
}

/// A choice of `ADVANCE`, or by hand.
pub(super) fn advance_label(advance: Option<u32>) -> SharedString {
    match advance {
        Some(s) => t!("Every %{seconds} seconds, looping", seconds = s).into(),
        None => t!("Advance by hand").into(),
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

/// A volume slider at `volume`.
fn volume_slider(volume: f32, cx: &mut App) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(0.).max(1.).step(0.05).default_value(volume))
}

fn volume_row(volume: &Entity<SliderState>, label: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .gap_1()
        .child(Icon::new(IconName::Volume2).small().text_color(cx.theme().muted_foreground))
        .child(div().flex_1().child(Slider::new(volume).accessibility_label(label)))
}

/// `m` with a showing of its own if it is a video: opened paused on its first frame where it is drawn
/// (NEXT, cued), started from there by `start_video`.
fn own_take(m: Arc<Shown>) -> Arc<Shown> {
    if m.is_video() { Arc::new(Shown { take: new_take(), ..(*m).clone() }) } else { m }
}

/// `live`'s video, if any, plays from its first frame.
fn start_video(live: &Live, cx: &mut App) {
    if let Some((path, take, repeat)) = live.media.as_ref().and_then(|m| m.video()) {
        crate::video::start(path, take, repeat, cx);
    }
}

/// `new`, rebuilt in place of `old` (a theme or option change): the same video keeps playing.
pub(super) fn keep_take(new: &Option<Arc<Shown>>, old: &Option<Arc<Shown>>) -> Option<Arc<Shown>> {
    match (new, old) {
        (Some(n), Some(o)) if n.source == o.source => Some(Arc::new(Shown { take: o.take, ..(**n).clone() })),
        _ => new.clone(),
    }
}

fn same_source(a: &Option<Arc<Shown>>, b: &Option<Arc<Shown>>) -> bool {
    a.as_ref().map(|m| &m.source) == b.as_ref().map(|m| &m.source)
}

/// Whether `live` still shows what the slide show put up: the words, or the file.
fn same_slide(live: &Live, slide: &Live) -> bool {
    live.text == slide.text && same_source(&live.media, &slide.media)
}

/// A video's start and end as typed, in ms; one left empty is 0, the file's own. `length_ms`: the file's, 0 if unknown.
/// Err: why they can't be, an English key with `%{length}`.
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

/// What the media list says under a file's name.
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

fn kind_icon(kind: MediaKind) -> IconName {
    match kind {
        MediaKind::Image => IconName::Image,
        MediaKind::Video => IconName::Film,
        MediaKind::Audio => IconName::Music,
        MediaKind::Pdf => IconName::FileText,
    }
}

/// A service item showing `files` in order, named after the first.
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

    /// The media bin's file `id`.
    pub(super) fn media_file(&self, id: i64) -> Option<&Media> {
        self.bin.files.iter().find(|m| m.id == id)
    }

    /// How the media bin's file at `path` plays.
    fn clip_of(&self, path: &std::path::Path) -> Clip {
        self.bin.files.iter().find(|m| m.path == path).map_or_else(Clip::default, |m| m.clip)
    }

    /// The volume slider of the file at `path` was let go: kept with the file, for each time it plays.
    fn save_volume(&mut self, path: &std::path::Path, volume: f32) {
        let Some(m) = self.bin.files.iter_mut().find(|m| m.path == path) else { return };
        m.clip.volume = volume;
        if let Err(e) = self.db.set_media_clip(m.id, m.clip) {
            log::error!("the volume of {} wasn't saved: {e:#}", path.display());
        }
    }

    /// What a service row says under a media item's name, and whether it has anything to show:
    /// files deleted from the bin are left out (the readiness check names them).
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

    /// What a media item shows, slide by slide: an image, each page of a PDF, a video, an audio
    /// file. Files no longer in the bin are left out.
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

    /// The loaded media item's slides: each named in the slide list, nothing in the text.
    pub(super) fn build_media(&mut self, item: &Item, prefs: &Prefs) {
        let Item::Media { name, .. } = item else { return };
        self.bin.slides = self.media_shown(item).into_iter().map(own_take).collect();
        let pages = |m: &Shown| self.bin.slides.iter().filter(|s| matches!(&s.source, Source::Page(p, _) if Some(p) == page_of(m))).count();
        self.slides = self
            .bin
            .slides
            .iter()
            .map(|m| {
                let text = match &m.source {
                    Source::Page(_, page) if pages(m) > 1 => t!("%{name} · page %{page}", name = m.name, page = page).into(),
                    Source::Video(_) => t!("Video: %{name}", name = m.name).into(),
                    Source::Audio(_) => t!("Audio: %{name} (plays in the background)", name = m.name).into(),
                    _ => m.name.to_string(),
                };
                SlideItem { label: "".into(), text: text.into(), caption: "".into(), verses: None, chords: "".into() }
            })
            .collect();
        self.group = Arc::default();
        self.footer = "".into();
        self.item_title = if name.trim().is_empty() { t!("Media").into() } else { name.clone().into() };
        // As its list row says it: "Video · 10:02", "PDF · 3 pages"; a slide show counts its slides.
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

    /// Loads `item` from the Media tab with its first slide cued, like a song from Songs.
    fn load_media_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.load(Loaded { custom: Some(item), ..Loaded::default() }, cx);
            this.cue = (!this.slides.is_empty()).then_some(0);
            window.focus(&this.focus, cx);
            cx.notify();
        });
    }

    /// `show`'s part for media: a video plays its cued take from the start (the slide gets a new one
    /// for its next showing), an audio slide starts its file playing, and a media item that advances
    /// by itself starts (or another slide stops) the slide show.
    pub(super) fn show_media(&mut self, ix: usize, live: Live, cx: &mut Context<Self>) -> Live {
        if let Some(m) = self.bin.slides.get_mut(ix) {
            *m = own_take(m.clone());
        }
        start_video(&live, cx);
        if let Some(Source::Audio(path)) = self.bin.slides.get(ix).map(|m| m.source.clone()) {
            let name = self.bin.slides[ix].name.clone();
            let repeat = matches!(self.custom, Some(Item::Media { repeat: true, .. }));
            self.play_audio(path, name, repeat, cx);
        }
        self.restart_slideshow(ix, live.clone(), cx);
        live
    }

    // ---- slide show ----------------------------------------------------------------------

    /// Starts the loaded item's slide show at slide `ix`, on screen as `live`, when it advances by itself; stops any
    /// other.
    fn restart_slideshow(&mut self, ix: usize, live: Live, cx: &mut Context<Self>) {
        self.bin.slideshow = None;
        let Some(secs) = self.custom.as_ref().and_then(advances) else { return };
        let mut slides: Vec<Live> = (0..self.slides.len()).filter_map(|i| self.slide_live(i)).collect();
        if let Some(slide) = slides.get_mut(ix) {
            *slide = live;
            self.run_slideshow(slides, ix, secs, cx);
        }
    }

    /// The custom slides on screen changed, or their look or how they advance: their slide show goes on with them as
    /// they are now, or stops. With `start` it starts if it isn't running.
    pub(super) fn refresh_slideshow(&mut self, start: bool, cx: &mut Context<Self>) {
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

    /// Runs `slides` from `ix`, on screen now, every `secs` seconds; one slide alone stays as it is.
    fn run_slideshow(&mut self, slides: Vec<Live>, ix: usize, secs: u32, cx: &mut Context<Self>) {
        self.bin.slideshow = None;
        if slides.len() < 2 || ix >= slides.len() {
            return;
        }
        let every = Duration::from_secs(secs.into());
        let tick = cx.spawn(async move |this, cx| {
            loop {
                // Wakes at least once a second for the time left, else when the next slide is due.
                let wait = this.update(cx, |this, _| {
                    let show = this.bin.slideshow.as_ref()?;
                    Some(show.due.saturating_duration_since(Instant::now()).min(Duration::from_secs(1)))
                });
                let Ok(Some(wait)) = wait else { break };
                cx.background_executor().timer(wait).await;
                if this.update(cx, |this, cx| this.tick_slideshow(cx)).is_err() {
                    break;
                }
            }
        });
        let due = Instant::now() + every;
        self.bin.slideshow = Some(Slideshow { rows: (0..slides.len()).collect(), slides, at: ix, every, due, _tick: tick });
    }

    /// The item on screen was edited: `to` says where a slide of it is now.
    pub(super) fn slides_edited(&mut self, to: impl Fn(usize) -> Option<usize>) {
        if let Some(show) = &mut self.bin.slideshow {
            show.rows.iter_mut().for_each(|row| *row = to(*row).unwrap_or(0));
        }
    }

    fn tick_slideshow(&mut self, cx: &mut Context<Self>) {
        let Some(show) = &mut self.bin.slideshow else { return };
        // Another slide, Esc, the logo…: the operator moved on, so it stops.
        if self.cleared || self.over.is_some() || !same_slide(self.live.read(cx), &show.slides[show.at]) {
            self.bin.slideshow = None;
            return cx.notify();
        }
        if let Some((at, due)) = advance(show.at, show.slides.len(), show.due, Instant::now(), show.every) {
            (show.at, show.due) = (at, due);
            let row = show.rows[at];
            let mut live = show.slides[at].clone();
            live.media = live.media.map(own_take);
            start_video(&live, cx);
            show.slides[at] = live.clone();
            self.live.update(cx, |l, cx| {
                *l = Live { black: l.black, layers: l.layers.clone(), ..live };
                cx.notify();
            });
            // Also while another item is loaded.
            self.note_shown(row, cx);
            self.slide_moved(row);
        }
        cx.notify();
    }

    // ---- audio ---------------------------------------------------------------------------

    /// The media bin's audio files, by name.
    pub(super) fn audio_files(&self) -> Rc<[(i64, SharedString)]> {
        self.bin.files.iter().filter(|m| m.kind == MediaKind::Audio).map(|m| (m.id, m.name.clone().into())).collect()
    }

    /// The loaded song's backing track (its media id), when the slide about to show is the song's first since it was
    /// loaded and the track isn't on already. For `show`, before it changes anything.
    pub(super) fn track_to_start(&self) -> Option<i64> {
        let song = self.song.as_ref().filter(|_| self.live_ix.is_none())?;
        let track = self.media_file(song.track_id?).filter(|m| m.kind == MediaKind::Audio)?;
        let playing = self.bin.audio.as_ref().filter(|a| a.path == track.path && !a.player.ended());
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

    /// Slide `ix` is an audio file that ended or was stopped: showing it again plays it again.
    pub(super) fn audio_over(&self, ix: usize) -> bool {
        let Some(Source::Audio(path)) = self.bin.slides.get(ix).map(|m| &m.source) else { return false };
        !self.bin.audio.as_ref().is_some_and(|audio| audio.path == *path && !audio.player.ended())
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
            cx.subscribe(&position, |this, _, event: &SliderEvent, _| {
                let Some(audio) = &mut this.bin.audio else { return };
                match event {
                    SliderEvent::Change(_) => audio.seeking = true,
                    SliderEvent::Release(v) => {
                        audio.seeking = false;
                        let length = audio.player.duration().unwrap_or(0.);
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
                // Looks four times a second, so a loop's restart, a short looping file's queue, an error and the end
                // are seen in time; `poll_audio` redraws only when the readout's second changes. Until the file has
                // loaded, far more often: on macOS it starts at the first look after that.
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
            _poll: poll,
            _sliders: sliders,
        });
        cx.notify();
    }

    /// Keeps the audio playing, and its readout and position slider moving when the readout's second
    /// changes, redrawing only the preview pane. False once it has stopped.
    fn poll_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(audio) = &mut self.bin.audio else { return false };
        if let Err(e) = audio.player.poll() {
            log::error!("can't play {}: {e:#}", audio.path.display());
            // The reason is the system's: on Windows it says what to do (convert the file, install codecs).
            let message = t!("Can't play “%{name}”: %{error}", name = audio.name, error = format!("{e:#}"));
            window.push_notification(Notification::error(message), cx);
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
        // Only the preview pane shows it (the player, the time left under LIVE); the stage ticks on its own.
        self.panes.preview.update(cx, |_, cx| cx.notify());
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
                audio.player.play();
            }
        } else if let Some(audio) = &mut self.bin.audio {
            audio.player.pause();
        }
        cx.notify();
    }

    // ---- import and delete ---------------------------------------------------------------

    fn choose_media_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("Add").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            _ = this.update_in(cx, |this, window, cx| this.import_media_files(paths, window, cx));
        })
        .detach();
    }

    /// Copies files into the media bin off the main thread (as theme backgrounds are), reading a
    /// video's or audio file's length and a PDF's pages there too; then records them. Files of a
    /// kind the bin doesn't take are named in a warning.
    pub(super) fn import_media_files(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let names = |paths: &[PathBuf]| -> String {
            paths.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy()).collect::<Vec<_>>().join(", ")
        };
        let (files, other): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| MediaKind::of(p).is_some());
        if !other.is_empty() {
            let message = t!("Not added: %{names}. The media bin takes images, videos, audio and PDFs.", names = names(&other));
            window.push_notification(Notification::warning(message), cx);
        }
        // Refused now rather than added and never shown.
        let (files, unavailable): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|p| MediaKind::of(p).is_some_and(MediaKind::available));
        // One message per reason, naming what to install where the system can say.
        let mut refused: Vec<(Option<String>, Vec<PathBuf>)> = vec![];
        for path in unavailable {
            let reason = MediaKind::of(&path).and_then(MediaKind::missing);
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
            window.push_notification(Notification::warning(message), cx);
        }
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
                    files.iter().map(|src| copy_in(&dir, src)).collect::<Vec<anyhow::Result<Media>>>()
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.bin.copying -= count;
                let mut added = 0;
                for media in copied {
                    let saved = media.and_then(|m| match this.db.add_media(&m) {
                        Ok(id) => Ok(id),
                        Err(e) => {
                            _ = std::fs::remove_file(&m.path);
                            Err(e)
                        }
                    });
                    added += this.report(saved, window, cx).is_some() as usize;
                }
                this.reload_media(window, cx);
                if added > 0 {
                    let message = match added {
                        1 => t!("Added 1 file to the media bin."),
                        _ => t!("Added %{count} files to the media bin.", count = added),
                    };
                    window.push_notification(Notification::success(message), cx);
                }
            });
        })
        .detach();
    }

    /// Rename… in a file's menu. An empty name keeps the old one.
    fn rename_media(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.media_file(id).map(|m| m.name.clone()) else { return };
        let labels = (tk!("Rename media"), tk!("Name"), tk!("Rename"));
        self.ask_text(labels, name, move |this, name, window, cx| {
            if !name.is_empty() {
                let renamed = this.db.rename_media(id, &name);
                this.report(renamed, window, cx);
                this.reload_media(window, cx);
                // Loaded from this tab, the file is the centre pane's title and slide: renamed there too. A
                // service item keeps the name it was added with.
                if let (None, Some(Item::Media { ids, name: title, .. })) = (this.loaded_item, &mut this.custom)
                    && ids.as_slice() == [id]
                {
                    *title = name;
                    this.rebuild_media(cx);
                }
            }
        }, window, cx);
    }

    /// The loaded media item again, after a change to one of its files in the bin.
    fn rebuild_media(&mut self, cx: &mut Context<Self>) {
        if let Some(item @ Item::Media { .. }) = self.custom.clone() {
            let prefs = self.prefs.read(cx).clone();
            self.build_media(&item, &prefs);
        }
    }

    /// Start and end… in a video's menu. Times that can't be leave it open, saying why.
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let save = {
                let (this, start, end, refused) = (this.clone(), start.clone(), end.clone(), refused.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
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
                }
            };
            let enter = save.clone();
            let enter = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                enter(event, window, cx);
                false
            };
            let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
            let time = |label: &'static str, input: &Entity<InputState>| {
                v_flex().flex_1().gap_1().child(div().text_sm().child(t!(label))).child(Input::new(input))
            };
            let times = h_flex().gap_3().child(time(tk!("Starts at"), &start)).child(time(tk!("Ends at"), &end));
            let why = refused.read(cx).clone().map(|why| div().text_sm().text_color(danger).child(why));
            let note = t!(
                "Only this part of the video plays. Type times like 0:12 or 1:05. If the video is on the screen now, the change counts from the next time you show it."
            );
            let note = div().text_sm().text_color(muted).child(note);
            let body = v_flex().gap_3().child(times).children(why).child(note);
            dialog.title(t!("Start and end")).w(scaled_px(380., cx)).on_ok(enter).child(body).footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("ok").primary().label(t!("Save")).on_click(save)),
            )
        });
        field.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    /// The part of video `id` that plays, from its next showing on: the one on screen stays as it is.
    fn set_times(&mut self, id: i64, (start_ms, end_ms): (u64, u64), window: &mut Window, cx: &mut Context<Self>) {
        let Some(volume) = self.media_file(id).map(|m| m.clip.volume) else { return };
        let set = self.db.set_media_clip(id, Clip { volume, start_ms, end_ms });
        self.report(set, window, cx);
        self.reload_media(window, cx);
        // Loaded, it says so under its title, and a showing cued at the old start is opened again at the new one.
        self.rebuild_media(cx);
    }

    /// `video_times/<name>` from the QA channel: Start and end… for the video of that name.
    pub fn qa_video_times(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.bin.files.iter().find(|m| m.name == name).map(|m| m.id) {
            self.edit_times(id, window, cx);
        }
    }

    fn confirm_delete_media(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, path)) = self.media_file(id).map(|m| (m.name.clone(), m.path.clone())) else { return };
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, name, path) = (this.clone(), name.clone(), path.clone());
            alert
                .confirm()
                .title(t!("Delete “%{name}”?", name = name))
                .description(t!("It is removed from the media bin, and its copy from the library folder."))
                .ok_text(t!("Delete"))
                .cancel_text(t!("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        let Some(users) = this.report(this.db.delete_media(id), window, cx) else { return };
                        if !users.is_empty() {
                            let users = users.join(", ");
                            let message = t!("“%{name}” is still used by %{users}. Remove it there first.", name = name, users = users);
                            window.push_notification(Notification::warning(message), cx);
                        } else {
                            crate::media::forget(&path, cx);
                            this.places.media_deleted(id);
                        }
                        this.reload_media(window, cx);
                    });
                    true
                })
        });
    }

    // ---- options -------------------------------------------------------------------------

    /// The options menu changed the loaded media item: saved with its service item, if it still
    /// has one, and rebuilt in place like a theme change.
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
        // Its slide on screen: the slide show starts, takes the new interval, or stops. Locked, the
        // output stays as it is.
        if !self.cleared
            && self.over.is_none()
            && !self.output_locked
            && let Some(ix) = self.live_ix
        {
            let live = self.live.read(cx).clone();
            self.restart_slideshow(ix, live, cx);
        }
    }

    /// The slide header's menu for a media item: letterbox or fill, advancing by itself, and
    /// playing a video or audio file again at its end.
    pub(super) fn render_media_options(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let Some(Item::Media { ids, name, fill, advance, repeat }) = self.custom.clone() else { return None };
        let kinds: Vec<MediaKind> = ids.iter().filter_map(|id| self.media_file(*id)).map(|m| m.kind).collect();
        let pictures = kinds.iter().any(|k| matches!(k, MediaKind::Image | MediaKind::Pdf));
        let plays = kinds.iter().any(|k| matches!(k, MediaKind::Video | MediaKind::Audio));
        let entity = cx.entity().downgrade();
        let label: SharedString = match advance {
            Some(s) => t!("Every %{seconds} s", seconds = s).into(),
            None if fill => t!("Fill").into(),
            None => t!("Letterbox").into(),
        };
        Some(
            Button::new("media-options")
                .small()
                .ghost()
                .icon(IconName::Settings2)
                .label(label)
                .dropdown_caret(true)
                .tooltip(t!("How this media shows"))
                .dropdown_menu(move |menu, _, _| {
                    let choose = |menu: PopupMenu, label: SharedString, checked: bool, item: Item| {
                        let entity = entity.clone();
                        menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, window, cx| {
                            _ = entity.update(cx, |this, cx| this.set_media_options(item.clone(), window, cx));
                        }))
                    };
                    let with = |fill: bool, advance: Option<u32>, repeat: bool| Item::Media { ids: ids.clone(), name: name.clone(), fill, advance, repeat };
                    let menu = choose(menu, t!("Letterbox").into(), !fill, with(false, advance, repeat));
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
                }),
        )
    }

    // ---- what plays, for the operator and the stage ------------------------------------

    /// The live media video's time left, the slide show's next slide, the audio's time left: for
    /// the LIVE preview and the stage display.
    pub(super) fn media_times(&self, cx: &App) -> Vec<SharedString> {
        self.media_clocks(cx).into_iter().map(|c| t!(c.text, time = clock(c.left)).into()).collect()
    }

    /// What `media_times` says, as numbers: a wireless stage screen ticks them itself.
    pub(super) fn media_clocks(&self, cx: &App) -> Vec<MediaClock> {
        let mut clocks = vec![];
        let live = self.live.read(cx);
        if let Some((path, take)) = live.media.as_deref().and_then(Shown::sound)
            && let Some((at, length)) = crate::video::progress(path, take, cx)
        {
            // shortcut: a live video counts as playing (the operator has no pause for one); pass its player's paused
            // state through `video::progress` if that changes.
            clocks.push(MediaClock { text: tk!("Video %{time} left"), left: length - at, running: true });
        }
        if let Some(show) = &self.bin.slideshow {
            let left = show.due.saturating_duration_since(Instant::now()).as_secs_f64().ceil();
            clocks.push(MediaClock { text: tk!("Next slide in %{time}"), left, running: true });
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

    /// Under the LIVE preview: what is playing and the time left.
    pub(super) fn render_media_times(&mut self, live: &Live, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let volume = self.render_video_volume(live, cx);
        let times = self.media_times(cx);
        let times = (!times.is_empty()).then(|| {
            div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(times.join(" · ")))
        });
        // On one line: with audio playing too, a small window has no room under LIVE for another.
        (times.is_some() || volume.is_some())
            .then(|| h_flex().gap_3().children(times).children(volume.map(|v| v.flex_1().min_w(px(80.)))))
    }

    /// While a video is on screen: its volume, as its file was left last. The slider is made
    /// here rather than when the video goes up, off the key's way to the output.
    fn render_video_volume(&mut self, live: &Live, cx: &mut Context<Self>) -> Option<Div> {
        let path = live.media.as_ref().and_then(|m| m.sound()).map(|(path, _)| path);
        if self.bin.video.as_ref().map(|(shown, ..)| shown.as_path()) != path {
            self.bin.video = path.map(|path| {
                let slider = volume_slider(self.clip_of(path).volume, cx);
                let changed = cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
                    let Some(path) = this.bin.video.as_ref().map(|(path, ..)| path.clone()) else { return };
                    match event {
                        SliderEvent::Change(v) => {
                            let clip = Clip { volume: v.start(), ..this.clip_of(&path) };
                            crate::video::set_clip(&path, clip, cx);
                        }
                        SliderEvent::Release(v) => this.save_volume(&path, v.start()),
                    }
                });
                (path.to_path_buf(), slider, changed)
            });
        }
        let (_, slider, _) = self.bin.video.as_ref()?;
        Some(volume_row(slider, t!("Video volume"), cx))
    }

    /// The sound's fields of the QA channel's `state.json`.
    pub(super) fn qa_media(&self, state: &mut crate::qa::State, cx: &App) {
        let live = self.live.read(cx);
        state.video_volume = live.media.as_ref().and_then(|m| m.sound()).map(|(path, _)| self.clip_of(path).volume);
        state.media_details = self.bin.files.iter().map(detail).collect();
        state.media_times = self.media_times(cx).join(" · ");
        if let Some(audio) = &self.bin.audio {
            state.audio = Some(audio.name.to_string());
            state.audio_playing = !audio.player.paused() && !audio.player.ended();
            state.audio_at = audio.player.position() as u64;
            state.audio_volume = Some(audio.volume.read(cx).value().start());
        }
    }

    /// The audio player in the preview pane: name, play/pause, stop, position and volume.
    pub(super) fn render_audio(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let audio = self.bin.audio.as_ref()?;
        let theme = cx.theme();
        let playing = !audio.player.paused() && !audio.player.ended();
        let at = audio.player.position();
        let times = match audio.player.duration() {
            Some(length) => format!("{} / {}", clock(at), clock(length)),
            None => clock(at),
        };
        Some(
            v_flex()
                .gap_1()
                .pt_2()
                .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child(t!("AUDIO")))
                .child(
                    h_flex()
                        .gap_1()
                        .child(Icon::new(IconName::Music).small().text_color(theme.muted_foreground))
                        .child(div().flex_1().min_w_0().text_sm().truncate().child(audio.name.clone()))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(times)),
                )
                .child(Slider::new(&audio.position).accessibility_label(t!("Audio position")))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("audio-play")
                                .small()
                                .ghost()
                                .icon(if playing { IconName::Pause } else { IconName::Play })
                                .accessibility_label(if playing { t!("Pause") } else { t!("Play") })
                                .tooltip(if playing { t!("Pause") } else { t!("Play") })
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_audio(window, cx))),
                        )
                        .child(
                            Button::new("audio-stop")
                                .small()
                                .ghost()
                                .icon(IconName::Square)
                                .accessibility_label(t!("Stop"))
                                .tooltip(t!("Stop and close the audio"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.bin.audio = None;
                                    cx.notify();
                                })),
                        )
                        .child(volume_row(&audio.volume, t!("Audio volume"), cx).flex_1()),
                ),
        )
    }

    // ---- the Media tab -------------------------------------------------------------------

    pub(super) fn render_media(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.bin.search.read(cx).value().trim().to_lowercase();
        // Rows by index into `files`: only the ones in view are built (`render_media_row`).
        let shown: Vec<usize> = self.bin.lower.iter().enumerate().filter(|(_, name)| name.contains(&query)).map(|(ix, _)| ix).collect();
        let picked: Vec<&Media> = self.bin.picked.iter().filter_map(|id| self.media_file(*id)).collect();
        let picked_item = (picked.len() > 1).then(|| item_of(&picked));
        let none_match = shown.is_empty();
        let theme = cx.theme();
        let empty = self.bin.files.is_empty();
        let copying = self.bin.copying;
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .gap_1()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.bin.search)
                                .small()
                                .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("add-media")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .accessibility_label(t!("Add media"))
                            .tooltip(t!("Add images, videos, audio or PDFs (or drop them on the window)"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose_media_files(window, cx))),
                    ),
            )
            .when(copying > 0, |d| {
                let text = if copying == 1 { t!("Copying 1 file…") } else { t!("Copying %{count} files…", count = copying) };
                d.child(div().px_3().pt_1().text_xs().text_color(theme.muted_foreground).child(text))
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
                            .flex_1()
                            .px_2()
                            .py_1(),
                        )
                    })
                    .when(empty, |d| {
                        // Only the kinds this system can show or play.
                        let body = match (MediaKind::Video.available(), MediaKind::Pdf.available()) {
                            (true, true) => t!("Add images, videos, audio or PDFs, or drop them here."),
                            (true, false) => t!("Add images, videos or audio, or drop them here."),
                            (false, true) => t!("Add images or PDFs, or drop them here."),
                            (false, false) => t!("Add images, or drop them here."),
                        };
                        let add = Button::new("first-media")
                            .icon(IconName::Plus)
                            .label(t!("Add media…"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose_media_files(window, cx)));
                        d.child(super::songs::library_empty(IconName::Images, t!("No media yet"), body, vec![add], cx))
                    })
                    .when(!empty && none_match, |d| {
                        d.child(div().p_2().text_sm().text_color(theme.muted_foreground).child(t!("No media matches your search")))
                    }),
            )
            .when_some(picked_item.filter(|_| !picked.is_empty()), |d, show| {
                let count = picked.len();
                let add = show.clone();
                d.child(
                    h_flex()
                        .gap_1()
                        .px_2()
                        .py_1p5()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(div().flex_1().text_xs().text_color(theme.muted_foreground).child(t!("%{count} picked", count = count)))
                        .child(
                            Button::new("load-picked")
                                .xsmall()
                                .outline()
                                .label(t!("Load"))
                                .tooltip(t!("Load the picked files as one slide show"))
                                .on_click(cx.listener(move |this, _, window, cx| this.load_media_item(show.clone(), window, cx))),
                        )
                        .child(
                            Button::new("add-picked")
                                .xsmall()
                                .outline()
                                .label(t!("Add to service"))
                                .on_click(cx.listener(move |this, _, window, cx| _ = this.add_to_service(add.clone(), window, cx))),
                        )
                        .child(
                            Button::new("clear-picked")
                                .xsmall()
                                .ghost()
                                .icon(IconName::X)
                                .accessibility_label(t!("Clear the picked files"))
                                .tooltip(t!("Clear the picked files"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.bin.picked.clear();
                                    cx.notify();
                                })),
                        ),
                )
            })
    }

    /// One row of the Media list: the file at `ix` in `files`, its thumbnail, name and kind, menu and clicks.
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
                .item(PopupMenuItem::new(t!("Load")).on_click(move |_, window, cx| {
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
        let check = is_picked.then(|| {
            div()
                .absolute()
                .top_0p5()
                .right_0p5()
                .rounded_full()
                .bg(theme.primary)
                .p_0p5()
                .child(Icon::new(IconName::Check).xsmall().text_color(theme.primary_foreground))
        });
        // One selected row for "⋯" and the keyboard: the file picked last, else the loaded item's first.
        let first = match (&self.custom, self.bin.picked.last()) {
            (_, Some(&picked)) => Some(picked),
            (Some(Item::Media { ids, .. }), None) => ids.first().copied(),
            _ => None,
        };
        let (key, is_sel) = (("media", id as u64), first == Some(id));
        let dots = self.has_dots(key, is_sel);
        let row = super::songs::list_row(h_flex().id(key), is_loaded || is_picked, cx)
            .role(Role::Button)
            .aria_label(spoken)
            .aria_selected(is_loaded)
            .gap_2()
            // Every kind the same frame: an image, a PDF page or a kind icon on black.
            .child(
                div()
                    .relative()
                    .w(px(64.))
                    .h(px(36.))
                    .flex_none()
                    .rounded_sm()
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .bg(black())
                    .child(thumb)
                    .children(check),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    // File-style names differ at the end ("…_001_720p-2"): keep both ends.
                    .child(
                        div().text_sm().overflow_hidden().whitespace_nowrap().text_ellipsis_middle().child(m.name.clone()),
                    )
                    .child(
                        div()
                            .when(dots, |d| d.pr(scaled(row_menu::ROOM)))
                            .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(detail(m))),
                    ),
            )
            .tooltip({
                let name = SharedString::from(m.name.clone());
                move |window, cx| {
                    let name = name.clone();
                    // The full name, which the row may cut short, then what a click does.
                    Tooltip::element(move |_, cx| {
                        v_flex().max_w(scaled(360.)).child(name.clone()).child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(t!(
                                    "Click to load, %{keys}-click to pick for a slide show",
                                    keys = secondary_label()
                                )),
                        )
                    })
                    .build(window, cx)
                }
            })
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
        let row = self.with_menu(row, key, is_sel, Styled::bottom_0p5, menu, cx);
        // Every row the same height (uniform_list measures the first), with the gap the list had under it.
        div().pb_0p5().child(row).into_any_element()
    }
}

/// The page of a PDF slide, to count a PDF's pages among the slides.
fn page_of(m: &Shown) -> Option<&PathBuf> {
    match &m.source {
        Source::Page(path, _) => Some(path),
        _ => None,
    }
}

/// A file's picture in the media list: a small copy of the image, a PDF's first page (both empty
/// until made), an icon for video and audio.
fn media_thumb(m: &Media, window: &Window, cx: &mut App) -> AnyElement {
    let made = match m.kind {
        MediaKind::Image => crate::media::image_thumb(&m.path, window, cx),
        MediaKind::Pdf => crate::media::page_image(&m.path, 1, true, window, cx),
        kind => {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(kind_icon(kind)).text_color(white().opacity(0.7)))
                .into_any_element();
        }
    };
    match made {
        Some(png) => crate::media::picture(png, ObjectFit::Contain).into_any_element(),
        None => div().into_any_element(),
    }
}

/// Copies `src` into the media folder `dir` and reads what the list shows of it. Runs off the
/// main thread; a copy that can't be read is removed again.
fn copy_in(dir: &std::path::Path, src: &std::path::Path) -> anyhow::Result<Media> {
    let kind = MediaKind::of(src).ok_or_else(|| anyhow::anyhow!("{} isn't media", src.display()))?;
    let path = crate::db::import_media(dir, src)?;
    let (duration_ms, pages) = crate::media::probe(&path, kind).inspect_err(|_| _ = std::fs::remove_file(&path))?;
    let name = src.file_stem().map_or_else(|| "Media".into(), |s| s.to_string_lossy().into_owned());
    Ok(Media { id: 0, name, path, kind, duration_ms, pages, clip: Clip::default() })
}

#[cfg(test)]
mod tests {
    use super::{advances, detail, same_slide, starts_track, typed_times, Duration, Instant, advance, item_of, keep_take};
    use crate::db::{Item, Media, MediaKind};
    use crate::media::{Shown, Source};
    use std::sync::Arc;

    #[test]
    fn a_slide_show_advances_when_due_and_loops() {
        let (now, every) = (Instant::now(), Duration::from_secs(8));
        // Not due yet: stays.
        assert_eq!(advance(0, 3, now + Duration::from_secs(1), now, every), None);
        // Due: the next slide, the one after due a full interval from now.
        assert_eq!(advance(0, 3, now, now, every), Some((1, now + every)));
        // A late timer doesn't skip slides or bunch the next one up.
        let late = now + Duration::from_secs(3);
        assert_eq!(advance(1, 3, now, late, every), Some((2, late + every)));
        // After the last, the first again; nothing to show, nothing to do.
        assert_eq!(advance(2, 3, now, now, every), Some((0, now + every)));
        assert_eq!(advance(0, 0, now, now, every), None);
    }

    #[test]
    fn rebuilding_keeps_the_playing_video() {
        let video = |path: &str, take, fill| {
            Some(Arc::new(Shown { name: "v".into(), source: Source::Video(path.into()), fill, repeat: false, take }))
        };
        // Same file, new options: the take that plays stays, with the new options.
        let kept = keep_take(&video("/m/a.mp4", 0, true), &video("/m/a.mp4", 7, false)).unwrap();
        assert_eq!((kept.take, kept.fill), (7, true));
        // Another file starts as new.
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
        // Two custom slides show no file: their words tell them apart.
        let words = |text: &str| crate::output::Live { text: text.to_string().into(), ..Default::default() };
        assert!(same_slide(&words("One"), &crate::output::Live { black: true, ..words("One") }) && !same_slide(&words("One"), &words("Two")));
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
