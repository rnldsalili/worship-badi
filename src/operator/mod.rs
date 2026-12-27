mod arrangements;
mod chord_chart;
mod commands;
mod controls;
mod download;
mod frame;
mod intel_mac;
mod listener;
mod media;
mod order;
mod output_layers;
mod output_window;
mod packages;
mod palette;
mod place;
mod practice;
mod print;
mod readiness;
mod remote;
mod row_menu;
mod samples;
mod scripture;
mod sermon;
mod service;
mod shortcuts;
mod songs;
mod stage;

pub use download::{CancelDownload, DownloadBible, ShowBibleList, bible_rows, press_download};
pub use remote::ConnectDevices;
pub use samples::{AddSamples, RemoveSamples, adding_samples};
pub(crate) use service::unique_name;
pub use shortcuts::ShowShortcuts;
pub(crate) use songs::{day_label, lines_label};
pub(crate) use shortcuts::{binding, key_label, secondary_label};

use crate::bible::{Book, Verse};
use crate::db::{Db, Item, Song, SongHead};
use crate::library::{Library, Prefs};
use crate::look::palette::{TALLY, TALLY_HOVER};
use crate::look::parts::{self, panel};
use crate::output::{self, Live, Motion, plain_text, render_slide_as, render_text};
use crate::outputs;
use crate::settings::{self, Section, large_text, scaled, scaled_px};
use crate::song::{SectionKind, section_kind};
use crate::theme::{self, Theme};
use gpui_kit::assets::IconName;
use gpui_kit::base::actions::Confirm;
use gpui_kit::base::input::Escape;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariant, ButtonVariants};
use gpui_kit::component::dialog::AlertDialog;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, Theme as UiTheme, TitleBar, WindowExt, h_flex, h_resizable,
    resizable_panel, v_flex,
};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::prelude::*;
use gpui_kit::*;
pub use frame::WINDOW_BUTTONS;
use frame::{Frame, filled_when};
use place::{Built, Loaded};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

actions!(
    operator,
    [
        NextSlide,
        PrevSlide,
        FirstSlide,
        LastSlide,
        ToggleClear,
        ToggleOutput,
        ToggleStage,
        ToggleSermonTimer,
        NewSong,
        SaveSong,
        FindFocus,
        OpenSettings,
        ShowSongs,
        ShowBible,
        ShowService,
        NextItem,
        PrevItem,
        MoveItemUp,
        MoveItemDown,
        LoadItem,
        RemoveItem,
        PutBackItem,
        EditSlide
    ]
);

/// Bindings that must not fire while the operator types in a field or has a menu open, which takes only some of the keys.
const NOT_TYPING: &str = "Operator && !Input && !PopupMenu && !Editor";
/// The slides' own, which also stay off in the library while an editor is open: only a click on the slides brings them
/// back.
const SLIDE_KEYS: &str = "Operator && !Input && !PopupMenu && !Editor && !Aside";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("down", NextSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("space", NextSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("left", PrevSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("up", PrevSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("home", FirstSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("end", LastSlide, Some(SLIDE_KEYS)),
        KeyBinding::new("escape", ToggleClear, Some(SLIDE_KEYS)),
        // Clickers send PageUp/PageDown: with no context they win over every field, dialog and window of the app.
        KeyBinding::new("pagedown", NextSlide, None),
        KeyBinding::new("pageup", PrevSlide, None),
        binding("secondary-shift-o", ToggleOutput, Some("Operator"), cx),
        binding("secondary-shift-m", ToggleStage, Some("Operator"), cx),
        binding("secondary-shift-t", ToggleSermonTimer, Some("Operator"), cx),
        binding("secondary-n", NewSong, Some("Operator"), cx),
        binding("secondary-s", SaveSong, Some("Operator"), cx),
        binding("secondary-f", FindFocus, Some("Operator"), cx),
        binding("secondary-,", OpenSettings, Some("Operator"), cx),
        binding("secondary-1", ShowSongs, Some("Operator"), cx),
        binding("secondary-2", ShowBible, Some("Operator"), cx),
        binding("secondary-3", ShowService, Some("Operator"), cx),
        KeyBinding::new("]", NextItem, Some(NOT_TYPING)),
        KeyBinding::new("[", PrevItem, Some(NOT_TYPING)),
        KeyBinding::new("alt-up", MoveItemUp, Some(NOT_TYPING)),
        KeyBinding::new("alt-down", MoveItemDown, Some(NOT_TYPING)),
        // Service tab only: elsewhere they pass the key on.
        KeyBinding::new("enter", LoadItem, Some(NOT_TYPING)),
        KeyBinding::new("backspace", RemoveItem, Some(NOT_TYPING)),
        KeyBinding::new("delete", RemoveItem, Some(NOT_TYPING)),
        // A field has its own undo.
        binding("secondary-z", PutBackItem, Some(NOT_TYPING), cx),
        // In `Operator`, so it opens while a field has focus.
        binding("secondary-k", palette::TogglePalette, Some("Operator"), cx),
        binding("secondary-/", shortcuts::ShowShortcuts, Some("Operator"), cx),
    ]);
    controls::bind_keys(cx);
    print::bind_keys(cx);
    output_layers::bind_keys(cx);
    listener::bind_keys(cx);
    enter_presses_button(cx);
}

/// In a dialog, Enter presses the button reached with Tab, as Space does. Until Tab is pressed Enter confirms: the kit
/// focuses the first button as a dialog opens, and would press that. The Enter that opened a question is no answer to
/// it, however long it is held down, and Space, the next slide's key elsewhere, answers none before Tab.
fn enter_presses_button(cx: &mut App) {
    cx.set_global(EnterDown(false));
    Root::register_plugin(cx, |window, cx| {
        // Pressed or let go in another app or in a file dialog, it isn't heard here.
        cx.observe_window_activation(window, |_, _, cx| cx.set_global(EnterDown(crate::platform::enter_down()))).detach();
        EnterLetGo
    });
    cx.set_global(QuestionButtons(vec![]));
    let reached: Rc<RefCell<Vec<WeakFocusHandle>>> = Rc::default();
    cx.intercept_keystrokes(move |event, window, cx| {
        let stroke = &event.keystroke;
        if stroke.key == "tab" {
            let reached = reached.clone();
            // Once this key has moved the focus.
            return window.defer(cx, move |window, cx| remember(&mut reached.borrow_mut(), window.focused(cx)));
        }
        let focus = window.focused(cx).map(|focus| focus.downgrade());
        let among = |buttons: &[WeakFocusHandle]| focus.as_ref().is_some_and(|focus| buttons.contains(focus));
        let tabbed = among(&reached.borrow());
        if stroke.key == "space" && !tabbed && among(&cx.global::<QuestionButtons>().0) {
            return cx.stop_propagation();
        }
        if stroke.key != "enter" {
            return;
        }
        let held = std::mem::replace(&mut cx.global_mut::<EnterDown>().0, true);
        // A field's own context is deeper than the dialog's content.
        let in_dialog = event.context_stack.last().is_some_and(|context| context.contains("DialogContent"));
        if stroke.modifiers.modified() || !in_dialog {
            return;
        }
        cx.stop_propagation();
        if held {
            return;
        }
        if tabbed {
            press_focused(window, cx);
        } else {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        }
    })
    .detach();
}

/// The button each question opened on: one can open over another, or in another window.
struct QuestionButtons(Vec<WeakFocusHandle>);

impl Global for QuestionButtons {}

fn remember(buttons: &mut Vec<WeakFocusHandle>, button: Option<FocusHandle>) {
    buttons.retain(|button| button.upgrade().is_some());
    let button = button.map(|button| button.downgrade()).filter(|button| !buttons.contains(button));
    buttons.extend(button);
}

/// Opens a question on its last button, the one Enter presses: the kit would show the focus on *Cancel*.
pub(crate) fn ask(window: &mut Window, cx: &mut App, build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static) {
    let opened = Cell::new(false);
    window.open_alert_dialog(cx, move |alert, window, cx| {
        if !opened.replace(true) {
            // Before the kit's own, which leaves a focus set by then.
            window.defer(cx, focus_last_button);
        }
        build(alert, window, cx)
    });
}

fn focus_last_button(window: &mut Window, cx: &mut App) {
    let Some(dialog) = window.focused(cx) else { return };
    let mut stops: Vec<FocusHandle> = vec![];
    loop {
        window.focus_next(cx);
        match window.focused(cx) {
            Some(stop) if stop != dialog && dialog.contains(&stop, window) && !stops.contains(&stop) => stops.push(stop),
            _ => break,
        }
    }
    let last = stops.pop();
    remember(&mut cx.global_mut::<QuestionButtons>().0, last.clone());
    window.focus(&last.unwrap_or(dialog), cx);
}

/// Whether Enter is down in the app. X11 marks no press as a held key's repeat, and GPUI's interceptors see no mark.
struct EnterDown(bool);

impl Global for EnterDown {}

/// Hears Enter let go anywhere in a window: a dialog is no child of the window's own view.
struct EnterLetGo;

impl RootPlugin for EnterLetGo {
    fn style(&self, root: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        root.interactivity().capture_key_up(|event, _, cx| {
            if event.keystroke.key == "enter" {
                cx.set_global(EnterDown(false));
            }
        });
    }

    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

impl Render for EnterLetGo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn press_focused(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        // Without its character the calendar takes it for a key of an input method.
        let keystroke = Keystroke { key: "space".into(), key_char: Some(" ".into()), ..Default::default() };
        let down = KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false };
        window.dispatch_event(PlatformInput::KeyDown(down), cx);
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    });
}

/// Tabular digits: a readout doesn't jitter as its numbers change.
static TABULAR: std::sync::LazyLock<FontFeatures> = std::sync::LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

/// Thumbnails are at least this wide (px), and this far apart.
const MIN_THUMB: f32 = 200.;
const GRID_GAP: f32 = 8.;

#[derive(Clone, PartialEq)]
struct SlideItem {
    label: SharedString,
    text: SharedString,
    caption: SharedString,
    verses: Option<Range<usize>>,
    /// The slide with its chords, for the stage's Chords layout; empty = no chords, use `text`.
    chords: SharedString,
}

/// A following service item's id, the item and where it reopens, and the slide it opens at with its section label.
type NextSlideCache = Option<((i64, Item, Option<usize>), Option<(Live, SharedString)>)>;

pub struct Operator {
    db: Rc<Db>,
    prefs: Entity<Prefs>,
    focus: FocusHandle,
    library_focus: FocusHandle,
    library_drawn: Rc<Cell<Pixels>>,
    audio_shown: bool,
    editor_focus: FocusHandle,
    live: Entity<Live>,
    /// By index into `Prefs.outputs`.
    outputs: Vec<output_window::OutputWindow>,
    /// What each output's window was opened for: a settings change that alters it reopens it.
    output_layout: Vec<output_window::Layout>,
    /// Display UUID; None = off.
    stage_display: Option<String>,
    /// The stage window, while open or opening.
    stage: Option<stage::StageWindow>,
    stage_controls: stage::StageControls,
    remote: remote::RemoteServer,
    tab: usize,

    song_search: Entity<InputState>,
    /// The whole song is read only when one is loaded.
    songs: Vec<SongHead>,
    song_rows: ListState,
    song: Option<Song>,
    editor: Option<songs::SongEditor>,
    song_list: songs::SongList,

    bibles: Vec<(i64, String)>,
    bible_ix: usize,
    bible_copyright: SharedString,
    second_bible: Option<i64>,
    books: Vec<Book>,
    reference: Entity<InputState>,
    chapter: Option<scripture::Chapter>,
    /// Book number and its number of chapters.
    browse_book: Option<(u32, u32)>,
    reference_hint: SharedString,
    verse_hits: Vec<Verse>,
    /// The words `verse_hits` were found by instead of the ones typed, which no verse has.
    hits_for: Option<SharedString>,
    /// The search for those, off this thread; dropping it drops its answer.
    close_search: Option<Task<()>>,
    /// The same for ⌘K.
    palette_close_search: Option<Task<()>>,
    suggestion: Option<scripture::Suggestion>,
    hit_rows: ListState,

    services: Vec<service::Service>,
    service_id: Option<i64>,
    service_name: Entity<InputState>,
    renaming: bool,
    service: Vec<service::Entry>,
    service_rows: ListState,
    service_rows_new: bool,
    service_rows_small: bool,
    service_reveal: Option<usize>,
    service_sel: Option<i64>,
    places: place::Places,
    /// Alive while the question about unsaved edits is open (`unless_unsaved`).
    asking_to_discard: std::rc::Weak<()>,
    /// Service item loaded last: `]`, `[` and Next at an item's end move on from it. It stays put
    /// while the operator loads something from Songs or Bible, or selects another item.
    service_resume: Option<i64>,
    /// Service item in the slide pane; None when it came from Songs or Bible.
    loaded_item: Option<i64>,
    /// Service item whose slide went to the output last. Like `loaded_item`, it stays when the item is removed or
    /// another service opens: an id is never another item's (`db::NEXT_ITEM_ID`), and Undo gives it back.
    live_item: Option<i64>,
    removed: HashSet<i64>,
    undos: Vec<service::Undo>,
    /// New choices for the item on screen (a song's lines per slide, its words from an import, a countdown's length) wait for the next slide:
    /// until then a restyle changes only the look of what is up.
    live_waits: bool,
    /// The service item loaded last from the service, when (for its planned time left) and at what
    /// local second of the day (for the service's pace against its start time).
    loaded_at: Option<(i64, Instant, f64)>,
    next_slide: RefCell<NextSlideCache>,
    custom: Option<Item>,
    /// The service item a loaded song came from: its slides follow the item's arrangement, theme
    /// and lines per slide, while `song` stays the song as saved. None for a song from Songs.
    song_item: Option<Item>,
    item_editor: Option<service::ItemEditor>,
    /// When each countdown shown reaches 0:00, by service item id, for the session: loading it again resumes it.
    countdowns: HashMap<i64, Instant>,
    ticker: Option<Task<()>>,

    item_title: SharedString,
    item_subtitle: SharedString,
    slides: Vec<SlideItem>,
    /// Every slide text of a song, so the output keeps one font size across it.
    group: Arc<[SharedString]>,
    footer: SharedString,
    theme: Arc<Theme>,
    live_ix: Option<usize>,
    /// Slide the next "next" press shows (set by a lookup or by Enter in the song search).
    cue: Option<usize>,
    cleared: bool,
    slide_rows: ListState,
    slide_rows_new: bool,
    thumbnails: bool,
    grid_scroll: UniformListScrollHandle,
    scroll_target: Option<usize>,
    palette: Option<palette::Palette>,
    over: Option<controls::Override>,
    quit_asked: Rc<Cell<bool>>,
    /// Nothing but Black changes what the audience sees.
    output_locked: bool,
    /// No output opens and nothing shown counts.
    practice: Option<practice::Practice>,
    message_hide: Option<Task<()>>,
    listener: listener::Listener,
    bin: media::Bin,
    row_menu: row_menu::RowMenu,
    /// The slide a right click is on, for the slide list's one menu.
    menu_slide: Option<usize>,
    /// The library and centre panes' sizes, which the centre header reads to fit its buttons.
    pane_sizes: Entity<ResizableState>,
    window_buttons: Point<Pixels>,
    panes: Panes,
    /// `output_aspect`, until the displays or the prefs change.
    aspect: Cell<Option<f32>>,
    /// What was live when the preview last drew, and the wait for it to be up on every output (`look_ahead`).
    preview_live: Option<Live>,
    coming_in: Option<Task<()>>,
    /// The slides the preview laid out last, by text and theme: their lines and glyphs need no laying out ahead.
    preview_drew: VecDeque<(SharedString, Arc<Theme>)>,
    preview_scroll: ScrollHandle,
    /// The prefs the slides were built with that change what they say: lines per slide and the CCLI licence.
    slides_built_with: (usize, String),
    /// A query-only second connection to the library file for searches off the main thread
    /// (`songs::search_library`), opened by the first one there; None inside when it couldn't open.
    reader: Arc<std::sync::OnceLock<Option<std::sync::Mutex<Db>>>>,
    /// QA channel only (`slow_search/<ms>`): a background search's answer lands no sooner than this after it starts,
    /// so a test can act while one is still running. Zero otherwise.
    pub(crate) qa_slow_search: std::time::Duration,
    qa_check: Option<Vec<String>>,
    /// The passages the notes saved last name, and their service item (`sermon::show_passages`).
    passages: Option<(i64, Vec<Item>)>,
    /// While the notice that this is the Intel version is up: what takes it down.
    intel_notice: Option<[Subscription; 2]>,
}

impl Operator {
    pub fn new(db: Rc<Db>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // A dialog or menu that closes can take the focus with it, and no key binding reaches an unfocused window.
        cx.on_focus_lost(window, Self::rest_focus).detach();
        // A clicker's keys from a dialog or another window, where no `Operator` element hears them. Deferred: a
        // dialog's key arrives while this window is being updated.
        let next = Self::from_outside(window, cx, |this, window, cx| this.step(1, window, cx));
        let prev = Self::from_outside(window, cx, |this, window, cx| this.step(-1, window, cx));
        App::on_action(cx, move |_: &NextSlide, cx| cx.defer(next.clone()));
        App::on_action(cx, move |_: &PrevSlide, cx| cx.defer(prev.clone()));
        // Quit (⌘Q, the menu) from any window, instead of `main`'s plain one, which runs after it unless stopped.
        let quit = Self::from_outside(window, cx, Self::ask_quit);
        App::on_action(cx, move |_: &crate::Quit, cx| {
            cx.stop_propagation();
            cx.defer(quit.clone())
        });
        // Settings' buttons for the samples and the Bible. Deferred: they are pressed while its window is being updated.
        let add = Self::from_outside(window, cx, Self::add_samples);
        let remove = Self::from_outside(window, cx, Self::remove_samples);
        App::on_action(cx, move |_: &AddSamples, cx| cx.defer(add.clone()));
        App::on_action(cx, move |_: &RemoveSamples, cx| cx.defer(remove.clone()));
        let (handle, operator) = (window.window_handle(), cx.entity().downgrade());
        App::on_action(cx, move |&DownloadBible(place), cx| {
            let operator = operator.clone();
            cx.defer(move |cx| {
                _ = handle.update(cx, |_, window, cx| operator.update(cx, |this, cx| this.download_bible(place, window, cx)));
            });
        });
        let cancel = Self::from_outside(window, cx, Self::cancel_download);
        let list = Self::from_outside(window, cx, Self::show_bible_list);
        App::on_action(cx, move |_: &CancelDownload, cx| cx.defer(cancel.clone()));
        App::on_action(cx, move |_: &ShowBibleList, cx| cx.defer(list.clone()));
        // The window's close button: it never closes by itself, `ask_quit` quits.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| this.update(cx, |this, cx| this.ask_quit(window, cx)).is_err());
        let song_search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search songs")));
        cx.subscribe_in(&song_search, window, Self::on_song_search).detach();
        let reference = cx.new(|cx| InputState::new(window, cx).placeholder(t!("John 3:16, or words to find")));
        cx.subscribe_in(&reference, window, Self::on_reference).detach();
        let service_name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Service name")));
        cx.subscribe_in(&service_name, window, Self::on_service_name).detach();
        // Placeholders are made once: made again in the new language. The rest is drawn with `t!` each time.
        cx.observe_global_in::<crate::i18n::Language>(window, |this, window, cx| {
            this.song_search.update(cx, |s, cx| s.set_placeholder(t!("Search songs"), window, cx));
            this.reference.update(cx, |s, cx| s.set_placeholder(t!("John 3:16, or words to find"), window, cx));
            this.service_name.update(cx, |s, cx| s.set_placeholder(t!("Service name"), window, cx));
            // Service row labels and the song list's "last shown" dates are made when read, not drawn.
            this.refresh_service(window, cx);
            this.refresh_last_shown();
            this.refresh_hint(cx);
        })
        .detach();
        // Releasing the operator quits, so nothing outside its window may hold a strong Entity<Operator>: a covered
        // projector would stay up with no window to close it from. A song use and a place just noted are still written.
        cx.on_release(|this, cx| {
            this.record_song_uses(cx);
            this.save_place();
            cx.quit()
        })
        .detach();
        cx.on_app_quit(|this, cx| {
            this.record_song_uses(cx);
            this.save_place();
            async {}
        })
        .detach();
        let prefs = cx.global::<Library>().prefs.clone();
        // Settings also notifies after adding songs (an import), merging duplicates, restoring a deleted song or
        // deleting a theme (its songs lose it): the song list and the open service, whose items may have their song
        // again, are read again only then, not on every slider tick.
        cx.observe_in(&prefs, window, |this, _, window, cx| {
            this.aspect.set(None);
            let merged = this.follow_merged_songs(window, cx);
            if this.db.song_writes() != this.song_list.writes {
                this.reload_songs(cx);
                this.refresh_service(window, cx);
                this.song_back(window, cx);
            }
            // After `song_back`, which may put the song on screen back.
            let changed = this.follow_changed_songs(window, cx);
            // A theme, the overlay or the captions (each tick of a slider) leave the slides as they are: only their
            // look changes, and the loaded song isn't parsed again.
            let (p, built) = (this.prefs.read(cx), &this.slides_built_with);
            let rebuild = merged || changed || (p.max_lines, &p.ccli_licence) != (built.0, &built.1);
            this.restyle_as(rebuild, cx);
            this.sync_remote(window, cx);
            // Locked: outputs open, close and change look when unlocking.
            if !this.output_locked {
                this.outputs_changed(window, cx);
            }
        })
        .detach();

        let setting = |key: &str| db.setting(key).ok().flatten();
        let stage_display = setting("stage_display").filter(|uuid| !uuid.is_empty());
        let output_layout = output_window::layout(prefs.read(cx));
        let stage_controls = stage::StageControls::new(setting("stage_layout"), setting("stage_language"), setting("stage_sermon_minutes"));
        let last_bible = setting("bible").and_then(|v| v.parse().ok());
        let second_bible = setting("second_bible").and_then(|v| v.parse().ok());
        let thumbnails = setting("slide_view").as_deref() == Some("thumbnails");
        let last_service = setting("service").and_then(|v| v.parse().ok());
        let live = cx.new(|_| Live::default());
        let operator = cx.entity();
        let mut pane = |kind| cx.new(|cx| Pane::new(kind, &operator, &live, &prefs, cx));
        let panes = Panes {
            toolbar: pane(PaneKind::Toolbar),
            library: pane(PaneKind::Library),
            center: pane(PaneKind::Center),
            preview: pane(PaneKind::Preview),
            timers: pane(PaneKind::Timers),
        };

        let mut this = Self {
            db,
            prefs,
            focus,
            library_focus: cx.focus_handle(),
            library_drawn: Rc::default(),
            audio_shown: false,
            editor_focus: cx.focus_handle(),
            live,
            outputs: output_layout.iter().map(|_| Default::default()).collect(),
            output_layout,
            stage_display,
            stage: None,
            stage_controls,
            remote: Default::default(),
            tab: 0,
            song_search,
            songs: vec![],
            // Only rows in view and 200 pt past it are measured: measuring 3,000 after each search took a 40-60 ms
            // frame. Up/Down's next row is always in that overdraw, so it is revealed from its real height; the rest
            // count as a two-line row, the tallest there is, so a reveal from far off errs toward showing the row.
            song_rows: ListState::new(0, ListAlignment::Top, px(200.)).with_uniform_item_height(scaled_px(songs::SONG_ROW_H, cx)),
            song: None,
            editor: None,
            song_list: songs::SongList::default(),
            bibles: vec![],
            bible_ix: 0,
            bible_copyright: "".into(),
            second_bible,
            books: vec![],
            reference,
            chapter: None,
            browse_book: None,
            reference_hint: "".into(),
            verse_hits: vec![],
            hits_for: None,
            close_search: None,
            palette_close_search: None,
            suggestion: None,
            hit_rows: ListState::new(0, ListAlignment::Top, px(200.)),
            services: vec![],
            service_id: None,
            service_name,
            renaming: false,
            service: vec![],
            service_rows: ListState::new(0, ListAlignment::Top, px(200.)).measure_all(),
            service_rows_new: false,
            service_rows_small: false,
            service_reveal: None,
            service_sel: None,
            places: Default::default(),
            asking_to_discard: Default::default(),
            service_resume: None,
            loaded_item: None,
            live_item: None,
            removed: HashSet::new(),
            undos: Vec::new(),
            live_waits: false,
            loaded_at: None,
            next_slide: RefCell::default(),
            custom: None,
            song_item: None,
            item_editor: None,
            countdowns: HashMap::new(),
            ticker: None,
            item_title: "".into(),
            item_subtitle: "".into(),
            slides: vec![],
            group: Arc::default(),
            footer: "".into(),
            theme: Arc::default(),
            live_ix: None,
            cue: None,
            cleared: false,
            // Measured once per change, so a jump to a slide out of view scrolls exactly to it.
            slide_rows: ListState::new(0, ListAlignment::Top, px(200.)).measure_all(),
            slide_rows_new: false,
            thumbnails,
            grid_scroll: UniformListScrollHandle::new(),
            scroll_target: None,
            palette: None,
            over: None,
            quit_asked: Rc::default(),
            output_locked: false,
            practice: None,
            message_hide: None,
            listener: Default::default(),
            bin: media::Bin::new(window, cx),
            row_menu: row_menu::RowMenu::new(cx),
            menu_slide: None,
            pane_sizes: cx.new(|_| ResizableState::default()),
            window_buttons: WINDOW_BUTTONS,
            panes,
            aspect: Cell::default(),
            preview_live: None,
            coming_in: None,
            preview_drew: VecDeque::new(),
            preview_scroll: ScrollHandle::new(),
            slides_built_with: Default::default(),
            reader: Default::default(),
            qa_slow_search: Default::default(),
            qa_check: None,
            passages: None,
            intel_notice: None,
        };
        // Before the service: its media items are available when their files are in the bin.
        this.reload_media(window, cx);
        this.build_slides(cx);
        let theme = this.theme.clone();
        this.live.update(cx, |live, _| live.theme = theme);
        this.reload_songs(cx);
        // The service is read once, by `open_first_service`.
        this.load_bibles(last_bible, window, cx);
        this.open_first_service(last_service, window, cx);
        this.offer_resume(window, cx);
        // The window's notification layer isn't up while the operator is being built.
        cx.defer_in(window, |this, window, cx| this.offer_apple_silicon(crate::platform::translated(), window, cx));
        cx.observe(&this.live, |this, _, cx| this.feed_outputs(cx)).detach();
        Self::watch_displays(window, cx);
        let operator = cx.entity().downgrade();
        cx.observe_displays(move |_, cx| _ = operator.update(cx, |this, _| this.aspect.set(None))).detach();
        // The kit places the panes after they are rendered, and the header is laid out by the width it finds.
        let mut placed = None;
        cx.observe(&this.pane_sizes, move |this, _, cx| {
            let library_w = this.library_w(cx);
            if placed.replace(library_w) != Some(library_w) {
                this.redraw([Some(&this.panes.center)], cx);
            }
        })
        .detach();
        cx.defer_in(window, Self::sync_stage);
        cx.defer_in(window, |this, window, cx| this.sync_remote(window, cx));
        cx.observe_global_in::<crate::library::MediaAdded>(window, |this, window, cx| this.reload_media(window, cx)).detach();
        // The connect dialog's count of screens.
        cx.observe_global::<crate::remote::Status>(|_, cx| cx.notify()).detach();
        cx.observe_global::<crate::download::Download>(|this, cx| this.redraw([Some(&this.panes.library)], cx)).detach();
        // The text size is the theme's: every row may have another height, and a virtual list keeps the heights it
        // measured, so each one is measured again here.
        cx.observe_global::<UiTheme>(|this, cx| {
            this.measure_song_rows(cx);
            for rows in [&this.slide_rows, &this.service_rows, &this.hit_rows] {
                rows.remeasure();
            }
        })
        .detach();
        this
    }

    fn report<T>(&self, result: anyhow::Result<T>, window: &mut Window, cx: &mut App) -> Option<T> {
        result
            .map_err(|e| {
                log::error!("{e:#}");
                window.push_notification(Notification::error(format!("{e:#}")), cx)
            })
            .ok()
    }

    /// Quits; asks first while an output is open (its display would show the desktop) or an edit isn't saved.
    fn ask_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (output, draft) = (self.output_open(cx), self.draft(cx));
        if !output && draft.is_none() {
            return cx.quit();
        }
        // Asked from Settings, perhaps in front of this window.
        if !crate::qa::behind() {
            window.activate_window();
        }
        if self.quit_asked.get() && window.has_active_dialog(cx) {
            return;
        }
        self.quit_asked.set(true);
        let title = if output { t!("Quit while the output is on?") } else { t!("Quit without saving?") };
        let closes = output.then(|| t!("The output closes and its screen shows what is behind it."));
        let unsaved = draft.map(|title| match title.trim() {
            "" => t!("Your edits haven't been saved."),
            title => t!("Your edits to \"%{name}\" haven't been saved.", name = title),
        });
        let description = closes.into_iter().chain(unsaved).collect::<Vec<_>>().join(" ");
        let asked = self.quit_asked.clone();
        ask(window, cx, move |alert, _, _| {
            let asked = asked.clone();
            alert
                .confirm()
                .title(title.clone())
                .description(description.clone())
                .ok_text(t!("Quit"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("Cancel"))
                .on_ok(|_, _, cx| {
                    cx.quit();
                    true
                })
                .on_close(move |_, _, _| asked.set(false))
        });
    }

    fn reset_position(&mut self) {
        self.live_ix = None;
        self.cue = None;
        self.loaded_item = None;
        self.scroll_target = None;
        self.slide_rows.scroll_to(ListOffset::default());
        self.grid_scroll.0.borrow().base_handle.set_offset(point(px(0.), px(0.)));
    }

    fn build_slides(&mut self, cx: &App) {
        let before = std::mem::take(&mut self.slides);
        self.bin.slides.clear();
        let prefs = self.prefs.read(cx);
        if let Some(song) = self.song.take() {
            self.build_song(&song, prefs);
            self.song = Some(song);
        } else if self.chapter.is_some() {
            self.build_chapter(prefs);
        } else if let Some(item) = self.custom.clone() {
            self.build_custom(&item, prefs);
        } else {
            // Until something goes live, the output shows the song theme's background.
            self.theme = theme::pick(&prefs.themes, &[prefs.song_theme]);
        }
        debug_assert_eq!(self.loaded_theme(prefs).id, self.theme.id, "loaded_theme picks as the builders do");
        self.slides_built_with = (prefs.max_lines, prefs.ccli_licence.clone());
        let moved = |ix: Option<usize>| place::same_place(&before, &self.slides, ix?);
        (self.live_ix, self.cue) = (moved(self.live_ix), moved(self.cue));
        if self.slides != before {
            self.reset_slide_rows();
        }
    }

    fn reset_slide_rows(&mut self) {
        let top = self.slide_rows.logical_scroll_top();
        self.slide_rows.reset(self.slides.len());
        self.slide_rows.scroll_to(top);
        self.slide_rows_new = true;
    }

    fn loaded_theme(&self, prefs: &Prefs) -> Arc<Theme> {
        let ids = match (&self.song, &self.custom) {
            // A service item's own theme over the song's (`Item::present`).
            (Some(song), _) => match &self.song_item {
                Some(Item::Song { theme_id, .. }) => [theme_id.or(song.theme_id), prefs.song_theme],
                _ => [song.theme_id, prefs.song_theme],
            },
            _ if self.chapter.is_some() => [prefs.bible_theme, None],
            (None, Some(item)) => [service::item_theme(item), prefs.song_theme],
            (None, None) => [None, prefs.song_theme],
        };
        theme::pick(&prefs.themes, &ids)
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        self.restyle_as(true, cx);
    }

    fn restyle_as(&mut self, rebuild: bool, cx: &mut Context<Self>) {
        self.next_slide.take();
        match rebuild {
            true => self.build_slides(cx),
            false => self.theme = self.loaded_theme(self.prefs.read(cx)),
        }
        let slide = match self.live_ix {
            Some(ix) => self.slide_live(ix),
            None if rebuild => self.on_air_live(cx),
            None => None,
        };
        // Cleared text, and words that wait for the next slide, keep the item's background. Anything else on screen
        // belongs to an item that is no longer loaded: it gets the new version of its own theme.
        let item_theme = self.live_ix.map(|_| self.theme.clone()).or(slide.as_ref().map(|s| s.theme.clone()));
        let slide = slide.filter(|_| !self.cleared && !self.live_waits);
        let prefs = self.prefs.read(cx);
        let (themes, song_theme) = (prefs.themes.clone(), prefs.song_theme);
        // Locked: the output keeps its look until unlocking restyles it.
        if self.output_locked {
            return cx.notify();
        }
        let restyled = |l: &Live| match slide.clone() {
            // A playing video plays on.
            Some(slide) => Live { black: l.black, layers: l.layers.clone(), media: media::keep_take(&slide.media, &l.media), ..slide },
            None => Live {
                theme: item_theme.clone().unwrap_or_else(|| theme::pick(&themes, &[Some(l.theme.id), song_theme])),
                ..l.clone()
            },
        };
        match self.over.take() {
            // The logo stays up, in its new look, over the restyled screen beneath. A quick text there stays as it is.
            Some(controls::Override::Logo { under, was }) => {
                let under = if was.is_some() { under } else { restyled(&under) };
                self.cover_with_logo(under, was, cx)
            }
            over @ Some(_) => self.over = over,
            None => self.live.update(cx, |l, cx| {
                *l = restyled(l);
                cx.notify();
            }),
        }
        self.refresh_slideshow(false, cx);
        self.refresh_overlay(cx);
        self.refresh_captions(cx);
        cx.notify();
    }

    /// None = the default song theme.
    fn choose_theme(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        if self.item_theme_chosen() {
            self.choose_song_item_theme(id, window, cx);
        } else if let Some(song) = &self.song {
            self.set_song_themes(&[song.id], id, window, cx);
        } else if self.custom.is_some() {
            self.choose_item_theme(id, window, cx);
        } else if let Some(id) = id {
            // The prefs observer restyles.
            let used = crate::library::use_theme(&self.db, &self.prefs, "bible_theme", id, cx);
            self.report(used, window, cx);
        }
    }

    fn slide_live(&self, ix: usize) -> Option<Live> {
        let slide = self.slides.get(ix)?;
        let countdown_end = self.countdown();
        let clock_end = countdown_end.or_else(|| service::ends_at(self.custom.as_ref()?));
        let shown = self.bin.slides.get(ix);
        Some(Live {
            text: match shown {
                Some(_) => "".into(),
                None => clock_end.map_or(slide.text.clone(), |end| service::clock(end).into()),
            },
            caption: slide.caption.clone(),
            footer: if ix == 0 { self.footer.clone() } else { "".into() },
            item_footer: self.footer.clone(),
            group: self.group.clone(),
            prose: slide.verses.is_some(),
            rows: 0,
            theme: self.theme.clone(),
            black: false,
            countdown: countdown_end,
            test_pattern: false,
            layers: Default::default(),
            media: shown.filter(|m| !matches!(m.source, crate::media::Source::Audio(_))).cloned(),
        })
    }

    /// The one path that puts slide `ix` on screen: it also notes song usage and ends a logo, quick text or test pattern.
    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.start_countdown();
        let Some(live) = self.slide_live(ix) else { return };
        let was = (self.cleared, self.over.is_some(), self.live_item, self.live_ix.is_none());
        let track = self.track_to_start();
        let live = self.show_media(ix, live, cx);
        if self.live_ix.is_none() {
            self.note_recent();
        }
        self.live_ix = Some(ix);
        self.set_live_item(self.loaded_item);
        self.live_waits = false;
        self.places.shown_another();
        self.cue = None;
        self.cleared = false;
        self.over = None;
        let countdown = live.countdown;
        self.live.update(cx, |l, cx| {
            *l = Live { black: l.black, layers: l.layers.clone(), ..live };
            cx.notify();
        });
        if let Some(end) = countdown {
            self.tick_countdown(end, cx);
        }
        // After the slide: the output's frame doesn't wait for the song usage report or the song's track.
        self.note_song_use(cx);
        if let Some(track) = track {
            self.start_track(track, cx);
        }
        self.note_shown(ix, cx);
        self.scroll_target = Some(ix);
        // `Live`'s change redraws the preview, the stage, the phones, and the toolbar and library if they show
        // what changed of it. Of the rest, the toolbar shows Clear and the logo, the library which song or service item
        // is live and whether its words are cleared. A media item's audio and slide show are in more places: all of it then.
        if !self.bin.slides.is_empty() {
            return cx.notify();
        }
        let panes = &self.panes;
        let toolbar = (was.0, was.1) != (self.cleared, self.over.is_some());
        let library = was.2 != self.live_item || was.0 || was.3;
        self.redraw([Some(&panes.center), toolbar.then_some(&panes.toolbar), library.then_some(&panes.library)], cx);
    }

    /// Redraws only these panes, for a change the others don't show (a plain `cx.notify()` redraws them all, and
    /// the stage and the phones look again). Every state a pane draws must reach it through one or the other.
    fn redraw<const N: usize>(&self, panes: [Option<&Entity<Pane>>; N], cx: &mut App) {
        for pane in panes.into_iter().flatten() {
            pane.update(cx, |_, cx| cx.notify());
        }
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let following = (delta > 0 && self.at_item_end()).then(|| self.item_at(1)).flatten();
        let on_air = self.places.on_air.is_some();
        match step_target(delta, self.cue, self.live_ix, self.cleared, following, on_air) {
            Step::Following(ix) => self.load_behind_editor(ix, window, cx),
            Step::Back => self.back_on_air(cx),
            Step::Show(ix) => {
                let ix = ix.min(self.slides.len().saturating_sub(1));
                // Nowhere further to go: the slide on screen stays, so a video in it plays on.
                let up = self.live_ix == Some(ix) && self.cue.is_none() && !self.cleared && !self.live_waits;
                if !up || self.over.is_some() || self.audio_over(ix) {
                    self.show(ix, cx);
                }
            }
        }
    }

    /// What NEXT previews, and the stage display shows as next, with its section label: the
    /// slide Next goes to, or at the end of a service item the following item's first slide
    /// (Next loads it, one more press shows it).
    fn up_next(&self, cx: &App) -> (Live, SharedString) {
        self.next_slide(cx).unwrap_or_else(|| self.nothing_next())
    }

    fn nothing_next(&self) -> (Live, SharedString) {
        (Live { theme: self.theme.clone(), ..Live::default() }, "".into())
    }

    fn next_slide(&self, cx: &App) -> Option<(Live, SharedString)> {
        match next_target(self.cue, self.live_ix, self.cleared, self.at_item_end(), self.item_at(1)) {
            Next::Slide(ix) => self.slide_live(ix).zip(self.slides.get(ix).map(|s| s.label.clone())),
            Next::Item(ix) => self.next_first_slide(ix, cx),
        }
    }

    fn next(&mut self, _: &NextSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.step(1, window, cx);
    }

    fn prev(&mut self, _: &PrevSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, window, cx);
    }

    fn first(&mut self, _: &FirstSlide, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked_out(window, cx) {
            self.show(0, cx);
        }
    }

    fn last(&mut self, _: &LastSlide, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked_out(window, cx) {
            self.show(self.slides.len().saturating_sub(1), cx);
        }
    }

    fn toggle_clear(&mut self, _: &ToggleClear, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        // Over the logo, a quick text or the test pattern, Esc leaves it for a background.
        let beneath = self.leave_override(cx);
        match self.live_ix {
            Some(ix) if self.cleared && beneath.is_none() => self.show(ix, cx),
            // Another item is loaded since: the words back are those of the one on air.
            None if self.cleared && beneath.is_none() && self.places.on_air.is_some() => {
                self.back_on_air(cx);
                self.show(self.live_ix.unwrap_or(0), cx);
            }
            _ => {
                self.cleared = true;
                // The background stays up behind the cleared text.
                self.live.update(cx, |live, cx| {
                    let (theme, prose) = beneath.unwrap_or_else(|| (live.theme.clone(), live.prose));
                    *live = Live { theme, prose, black: live.black, layers: live.layers.clone(), ..Live::default() };
                    cx.notify();
                });
                cx.notify();
            }
        }
    }

    /// Moving between slides stays black until pressed again.
    fn toggle_black(&mut self, cx: &mut Context<Self>) {
        self.live.update(cx, |live, cx| {
            live.black = !live.black;
            cx.notify();
        });
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        // Shift is allowed: "+" is shift-= on most layouts.
        if !self.focus.is_focused(window) || m.control || m.alt || m.platform || m.function {
            return;
        }
        let target = match ks.key.as_str() {
            "c" => (SectionKind::Chorus, None),
            "b" => (SectionKind::Bridge, None),
            "p" => (SectionKind::PreChorus, None),
            "t" => (SectionKind::Tag, None),
            "i" => (SectionKind::Intro, None),
            "e" => (SectionKind::Ending, None),
            // "=" and "_" are on the same keys of most layouts.
            key @ ("+" | "=" | "-" | "_") => {
                if !self.locked_out(window, cx) {
                    self.extend_passage(matches!(key, "-" | "_"), cx);
                }
                return;
            }
            "." => return self.toggle_black(cx),
            "r" => return self.go_back(window, cx),
            "l" => return self.toggle_logo(window, cx),
            k => match k.parse::<u32>() {
                Ok(n) if n > 0 => (SectionKind::Verse, Some(n)),
                _ => return,
            },
        };
        if let Some(ix) = self.find_section(target)
            && !self.locked_out(window, cx)
        {
            self.show(ix, cx);
        }
    }

    fn find_section(&self, (kind, number): (SectionKind, Option<u32>)) -> Option<usize> {
        let n = self.slides.len();
        let from = self.cue.or(self.live_ix).map_or(0, |ix| ix + 1);
        (0..n).map(|i| (from + i) % n).find(|&ix| {
            let starts = ix == 0 || self.slides[ix - 1].label != self.slides[ix].label;
            let (k, num) = section_kind(&self.slides[ix].label);
            starts && k == kind && (number.is_none() || num.unwrap_or(1) == number.unwrap())
        })
    }

    fn render_display_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let target = self.output_target(cx);
        let window_first = self.prefs.read(cx).outputs.first().is_some_and(|o| o.target == outputs::Target::Window);
        let by_hand = !crate::platform::places_windows(cx);
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let display_name = move |ix: usize, d: &std::rc::Rc<dyn PlatformDisplay>| display_name(ix, d, primary);
        let displays = cx.displays();
        let (target_label, target_full): (SharedString, _) = match target.as_ref().and_then(|t| {
            displays.iter().position(|d| d.id() == t.id()).map(|ix| (ix, display_name(ix, t)))
        }) {
            Some((ix, full)) => (t!("Display %{n}", n = ix + 1).into(), full),
            None if window_first => (t!("Window").into(), t!("Window, for screen capture").into_owned()),
            None => (t!("No display").into(), t!("No display").into_owned()),
        };
        let entity = cx.entity().downgrade();
        button
            .accessibility_label(target_label)
            .tooltip(format!(
                "{target_full}\n{}{}",
                t!("Where the first output shows. More outputs and looks: Settings → Outputs"),
                match by_hand {
                    true => format!(
                        "\n{}",
                        t!("On this desktop the output opens as a window: drag it onto this display and click Fill screen.")
                    ),
                    false => String::new(),
                }
            ))
            .dropdown_menu(move |menu, _, cx| {
                let current = entity
                    .upgrade()
                    .and_then(|e| e.read(cx).output_target(cx))
                    .map(|d| d.id());
                let pick = |menu: PopupMenu, label: String, checked: bool, target: outputs::Target| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_display(target.clone(), window, cx));
                    }))
                };
                let menu = cx.displays().iter().enumerate().fold(menu, |menu, (ix, d)| {
                    let target = outputs::Target::Display(d.uuid().ok().map(|u| u.to_string()));
                    pick(menu, display_name(ix, d), !window_first && Some(d.id()) == current, target)
                });
                let menu = pick(menu, t!("Window, for screen capture").into_owned(), window_first, outputs::Target::Window);
                Self::display_tools(menu, &entity).separator().item(
                    PopupMenuItem::new(t!("Outputs and looks…")).on_click(|_, _, cx| settings::open(Section::Outputs, cx)),
                )
            })
    }

    fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::library(None);
        let small = Frame::of(window).pill < 44.;
        if std::mem::replace(&mut self.audio_shown, self.bin.has_audio()) != self.bin.has_audio() {
            self.keep_row_in_view(cx);
        }
        let body = match self.tab {
            0 => self.render_songs(window, cx).into_any_element(),
            1 => self.render_bible(window, cx).into_any_element(),
            listener::TAB => self.render_listener(window, cx).into_any_element(),
            media::TAB => self.render_media(window, cx).into_any_element(),
            _ => self.render_service(small, window, cx).into_any_element(),
        };
        let width = self.library_drawn.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if width.replace(bounds.size.width) != bounds.size.width {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        v_flex()
            .relative()
            .size_full()
            .pt(px(if small { 13. } else { 15. }))
            // Esc in a search box gives the keys back to the slides (the field passes it on); the next one clears.
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.rest_focus(window, cx)))
            .when(self.editing(), |d| d.track_focus(&self.library_focus).key_context("Aside"))
            .child(measure)
            .child(body)
            .children(self.render_audio(window, cx))
    }

    fn set_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.row_menu.leave();
        match tab {
            0 => focus_search(&self.song_search, window, cx),
            1 => focus_search(&self.reference, window, cx),
            media::TAB => focus_search(&self.bin.search, window, cx),
            _ => self.focus_list(window, cx),
        }
        cx.notify();
    }

    fn editing(&self) -> bool {
        self.editor.is_some() || self.item_editor.is_some()
    }

    /// Where the keys go when nothing else has them: to the slides, but to the open editor while there is one. A letter
    /// typed there must never change the output.
    fn rest_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ed) = &self.editor {
            return ed.focus_tab(window, cx);
        }
        match &self.item_editor {
            Some(ed) => ed.focus_first(window, cx),
            None => window.focus(&self.focus, cx),
        }
    }

    /// The list's keys work without the slides' while an editor is open.
    fn focus_list(&self, window: &mut Window, cx: &mut App) {
        window.focus(if self.editing() { &self.library_focus } else { &self.focus }, cx);
    }

    /// Between the library panel's edges, as drawn last: the kit's `library_w` is a frame late as the window's size changes.
    fn library_inner(&self, cx: &App) -> Pixels {
        match self.library_drawn.get() {
            Pixels::ZERO => self.library_w(cx) - px(PANES_GAP + 2.),
            width => width,
        }
    }

    /// Between a list row's own spaces, in points; `dots`: beside its "⋯".
    fn row_room(&self, dots: bool, cx: &App) -> f32 {
        let dots = if dots { f32::from(scaled_px(row_menu::ROOM, cx)) } else { 0. };
        f32::from(self.library_inner(cx)) - 2. * (songs::LIST_PAD + songs::ROW_PAD) - dots
    }

    /// The library pane's width. The kit's own number can be under the pane's smallest after the window got smaller:
    /// larger text, whose smallest is wider, counts with that.
    fn library_w(&self, cx: &App) -> Pixels {
        let width = self.pane_sizes.read(cx).sizes().first().copied().unwrap_or(px(300.));
        if large_text(cx) { width.max(library_min_w(cx)) } else { width }
    }

    fn center_w(&self, window: &Window, cx: &App) -> Pixels {
        let frame = Frame::of(window);
        window.viewport_size().width - self.library_w(cx) - px(2. * frame.margin + frame.right_w + 2. * PANES_GAP + 1.)
    }

    fn render_center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.editing() {
            let editor = match self.editor {
                Some(_) => self.render_editor(window, cx).into_any_element(),
                None => self.render_item_editor(window, cx).into_any_element(),
            };
            return div()
                .size_full()
                .track_focus(&self.editor_focus)
                .key_context("Editor")
                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                    if !this.editor_focus.contains_focused(window, cx) {
                        this.rest_focus(window, cx);
                    }
                }))
                .on_any_mouse_down(|_, window, _| window.prevent_default())
                .child(editor)
                .into_any_element();
        }

        let media_options = self.render_media_options(cx);
        // A song, passage or media from its tab, or an item that isn't in the open service (any more).
        let addable = self.ix_of(self.loaded_item).is_none()
            && (self.song.is_some() || self.chapter.is_some() || self.media_loaded());
        let edit_item = self.loaded_item.filter(|&id| self.custom.is_some() && !self.media_loaded() && self.of_service(id));
        // The header's buttons drop their labels (keeping tooltips) when the pane is too narrow for them and
        // 120 pt of title. An icon button is 24 wide, a label adds 10 and its text, a caret 18;
        // the media options keep their label. Each child adds a gap of 8.
        let k = f32::from(scaled_px(1., cx));
        let label = |text: &str| 10. * k + text_width(text, 0.875, FontWeight::NORMAL, window, cx);
        let media_words = [t!("Letterbox"), t!("Fill"), t!("Every %{seconds} s", seconds = 10)];
        let buttons = [
            (self.chapter.is_some(), 56. * k),
            (addable, 24. * k + label(&t!("Add to service"))),
            (media_options.is_some(), 42. * k + media_words.iter().map(|w| label(w)).fold(0., f32::max)),
            (media_options.is_none(), 42. * k + label(&self.theme.name)),
            (true, 48. * k),
            (self.song.is_some() || edit_item.is_some(), 24. * k + label(&t!("Edit"))),
            (matches!(self.custom, Some(Item::Countdown { until: None, .. })), 24. * k),
        ];
        let pane = f32::from(self.center_w(window, cx));
        let need = 144. * k + buttons.iter().filter(|b| b.0).map(|b| b.1 + 8. * k).sum::<f32>();
        let compact = pane < need;
        crate::qa::slide_header(!compact);
        let theme_menu = media_options.is_none().then(|| self.render_theme_menu(compact, cx));
        let view_toggle = ButtonGroup::new("slide-view")
            .small()
            .ghost()
            .child(
                Button::new("list")
                    .icon(IconName::List)
                    .accessibility_label(t!("List"))
                    .tooltip(t!("List"))
                    .selected(!self.thumbnails),
            )
            .child(
                Button::new("grid")
                    .icon(IconName::LayoutGrid)
                    .accessibility_label(t!("Thumbnails"))
                    .tooltip(t!("Thumbnails"))
                    .selected(self.thumbnails),
            )
            .on_click(cx.listener(|this, clicked: &Vec<usize>, window, cx| {
                this.set_thumbnails(clicked.contains(&1), window, cx)
            }));
        let position =
            self.loaded_item.and_then(|id| self.item_number(id)).map(|(n, of)| t!("Item %{n} of %{count}", n = n, count = of));
        let subtitle: SharedString = match position {
            Some(p) if self.item_subtitle.is_empty() => p.into(),
            Some(p) => format!("{} · {p}", self.item_subtitle).into(),
            None => self.item_subtitle.clone(),
        };
        let header = (!self.item_title.is_empty()).then(|| h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(60.))
                    .child({
                        // The whole title on hover, only once it is cut off (measured while painting).
                        let (cut, title) = (Rc::new(Cell::new(false)), self.item_title.clone());
                        let tip = {
                            let (cut, title) = (cut.clone(), title.clone());
                            move |window: &mut Window, cx: &mut App| match cut.get() {
                                true => Tooltip::new(title.clone()).build(window, cx),
                                false => cx.new(|_| EmptyView).into(),
                            }
                        };
                        div()
                            .id("item-title")
                            .relative()
                            .font_semibold()
                            .truncate()
                            .child(title.clone())
                            .child(service::cut_off(title, cut))
                            .tooltip(tip)
                    })
                    .when(!subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(subtitle),
                        )
                    }),
            )
            .when(self.chapter.is_some(), |d| {
                d.child(
                    Button::new("prev-ch")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .accessibility_label(t!("Previous chapter"))
                        .tooltip(t!("Previous chapter"))
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(-1, window, cx))),
                )
                .child(
                    Button::new("next-ch")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .accessibility_label(t!("Next chapter"))
                        .tooltip(t!("Next chapter"))
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(1, window, cx))),
                )
            })
            .when(addable, |d| {
                d.child(
                    Button::new("add-to-service")
                        .small()
                        .ghost()
                        .icon(IconName::ListPlus)
                        .when(!compact, |b| b.label(t!("Add to service")))
                        .accessibility_label(t!("Add to service"))
                        .tooltip(t!("Add to the service, after the selected item"))
                        .on_click(cx.listener(|this, _, window, cx| this.add_loaded(window, cx))),
                )
            })
            .children(media_options)
            .children(theme_menu)
            .child(view_toggle)
            .when(self.song.is_some(), |d| {
                d.child(
                    Button::new("edit")
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .when(!compact, |b| b.label(t!("Edit")))
                        .accessibility_label(t!("Edit song"))
                        .tooltip(t!("Edit song"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(song) = this.song.clone() {
                                this.edit_song(song, window, cx);
                            }
                        })),
                )
            })
            .when_some(edit_item, |d, id| {
                let what = match self.custom {
                    Some(Item::Countdown { .. }) => t!("Edit countdown"),
                    _ => t!("Edit custom slide"),
                };
                d.child(
                    Button::new("edit-item")
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .when(!compact, |b| b.label(t!("Edit")))
                        .accessibility_label(what.clone())
                        .tooltip(what)
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_entry(id, window, cx))),
                )
            })
            .when(matches!(self.custom, Some(Item::Countdown { until: None, .. })), |d| {
                d.child(
                    Button::new("restart-countdown")
                        .small()
                        .ghost()
                        .icon(IconName::TimerReset)
                        .accessibility_label(t!("Restart the countdown"))
                        .tooltip(t!("Restart the countdown"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.locked_out(window, cx) {
                                this.restart_countdown(cx);
                            }
                        })),
                )
            }));

        let search_empty = self.song_search.read(cx).value().is_empty();
        let body = if self.slides.is_empty() && self.loaded_item.is_some() {
            empty_state(IconName::CircleAlert, t!("Unavailable"), t!("Press ] for the next item, or remove this one."), cx)
                .flex_1()
                .justify_center()
                .into_any_element()
        } else if self.slides.is_empty() && self.songs.is_empty() && self.bibles.is_empty() && search_empty {
            let body = t!("Try it with a sample service: hymns, a Bible passage and a short plan, easy to remove \
                later. Or bring in your own songs and Bible: drop their files on this window.");
            empty_state(IconName::Presentation, t!("Welcome to Worship Badi"), body, cx)
                .flex_1()
                .justify_center()
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("welcome-samples")
                                .small()
                                .primary()
                                .icon(IconName::Presentation)
                                .label(t!("Try a sample service"))
                                .tooltip(t!("The %{name} isn't part of it: the Bible tab downloads it, %{size} from %{site}.",
                                    name = crate::download::BIBLE, size = crate::download::BIBLES[0].size(), site = crate::download::SITE))
                                .loading(adding_samples(cx))
                                .on_click(cx.listener(|this, _, window, cx| this.add_samples(window, cx))),
                        )
                        .child(
                            Button::new("welcome-import-songs")
                                .small()
                                .outline()
                                .icon(IconName::FileUp)
                                .label(t!("Import songs…"))
                                .on_click(|_, window, cx| settings::import_songs(window, cx)),
                        )
                        .child(
                            Button::new("welcome-import-bible")
                                .small()
                                .outline()
                                .icon(IconName::BookOpen)
                                .label(t!("Import Bible…"))
                                .on_click(cx.listener(|this, _, window, cx| this.import_bible(window, cx))),
                        )
                        .child(
                            Button::new("welcome-new-song")
                                .small()
                                .outline()
                                .icon(IconName::Plus)
                                .label(t!("New song"))
                                .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                        ),
                )
                .into_any_element()
        } else if self.slides.is_empty() {
            let planned = self.service.iter().any(|e| e.available && e.item.is_presentable());
            let load = match planned {
                true => t!("Double-click an item in the Service tab."),
                false => t!("Pick a song, or look up a Bible passage."),
            };
            let output = (self.practice.is_none() && !self.output_in_use(cx))
                .then(|| t!("Press %{keys} to show the output on the projector.", keys = key_label("secondary-shift-o")));
            let steps = [Some(load), Some(t!("Press → to show its first slide.")), output].into_iter().flatten();
            let muted = cx.theme().muted_foreground;
            empty_state(IconName::Presentation, t!("Nothing loaded"), t!("To put something on the screen:"), cx)
                .flex_1()
                .justify_center()
                .child(v_flex().w_full().max_w(scaled(340.)).gap_1().text_sm().text_left().text_color(muted).children(
                    steps.enumerate().map(|(ix, step)| {
                        let number = div().flex_none().w_4().child(format!("{}.", ix + 1));
                        h_flex().items_start().gap_1().child(number).child(div().flex_1().min_w_0().child(step))
                    }),
                ))
                .into_any_element()
        } else {
            let slides = if self.thumbnails { self.render_grid(cx) } else { self.render_list(cx) };
            let this = cx.entity().downgrade();
            // One menu for them all, so a slide costs no more to draw. Nothing to offer, no menu.
            let menu = move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
                let slide = this.update(cx, |this, _| this.menu_slide.take().filter(|_| this.slides_editable()));
                let Some(ix) = slide.ok().flatten() else { return menu };
                let this = this.clone();
                menu.item(PopupMenuItem::new(t!("Edit this slide")).on_click(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.edit_slide(ix, window, cx));
                }))
            };
            v_flex().id("slides").flex_1().min_h_0().child(slides).context_menu(menu).into_any_element()
        };

        let hints: &[(&str, &str)] = if self.chapter.is_some() {
            &[("→", tk!("next")), ("←", tk!("previous")), ("- +", tk!("add verse")), ("Esc", tk!("clear")), (".", tk!("black"))]
        } else if self.custom.is_some() {
            &[("→", tk!("next")), ("←", tk!("previous")), ("Esc", tk!("clear")), (".", tk!("black"))]
        } else {
            &[
                ("→", tk!("next")),
                ("←", tk!("previous")),
                ("C", tk!("chorus")),
                ("1–9", tk!("verse")),
                ("Esc", tk!("clear")),
                (".", tk!("black")),
            ]
        };
        let item_hints: &[(&str, &str)] = if self.loaded_item.is_some() { &[("[ ]", tk!("item"))] } else { &[] };
        v_flex()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .children(header)
            .children(self.loaded_note().map(|note| {
                div()
                    .flex_none()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(service::note_line("item-note", note, cx))
            }))
            .child(body)
            // The hints do nothing until something is loaded. They wrap onto a second line that is cut off, so
            // a narrow pane drops whole hints from the end.
            .when(!self.slides.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(h_flex().flex_wrap().h(scaled(16.)).overflow_hidden().gap_x_3().children(
                            hints.iter().chain(item_hints).map(|&(key, what)| {
                                h_flex().h(scaled(16.)).gap_1().child(Kbd::label(key)).child(t!(what))
                            }),
                        )),
                )
            })
            .into_any_element()
    }

    fn render_theme_menu(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let prefs = self.prefs.read(cx);
        let themes: Vec<(i64, SharedString)> = prefs.themes.iter().map(|t| (t.id, t.name.clone().into())).collect();
        let default_name = theme::pick(&prefs.themes, &[prefs.song_theme]).name.clone();
        // Some(None) = the song (custom slide, countdown) follows the default song theme.
        let own = self.song.as_ref().map(|s| s.theme_id).or(self.custom.as_ref().map(service::item_theme));
        // A service song item with its own theme: the menu changes that one, so it has no Default.
        let own = own.filter(|_| !self.item_theme_chosen());
        let song_choice = own.map(|id| own_theme(id, &prefs.themes));
        let tooltip = match (&self.song, &self.custom) {
            (Some(_), _) if self.item_theme_chosen() => t!("Theme for this song in this service"),
            (Some(_), _) => t!("Theme for this song"),
            (None, Some(_)) => t!("Theme for this slide"),
            _ => t!("Theme for Bible passages"),
        };
        let current = song_choice.unwrap_or(Some(self.theme.id));
        let edit_id = self.theme.id;
        let entity = cx.entity().downgrade();
        Button::new("theme")
            .small()
            .ghost()
            .icon(IconName::Palette)
            .when(!compact, |b| b.label(self.theme.name.clone()))
            .accessibility_label(self.theme.name.clone())
            // Icon-only, a button is a 24 pt square that would cut the caret off.
            .dropdown_caret(!compact)
            .tooltip(if compact { format!("{}\n{tooltip}", self.theme.name) } else { tooltip.into_owned() })
            .dropdown_menu(move |menu, _, _| {
                let item = |menu: PopupMenu, label: SharedString, id: Option<i64>| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).checked(current == id).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_theme(id, window, cx));
                    }))
                };
                let menu = match song_choice {
                    Some(_) => item(menu, t!("Default (%{theme})", theme = default_name).into(), None),
                    None => menu,
                };
                themes
                    .iter()
                    .fold(menu, |menu, (id, name)| item(menu, name.clone(), Some(*id)))
                    .separator()
                    .item(
                        PopupMenuItem::new(t!("Edit themes…"))
                            .on_click(move |_, _, cx| settings::open(Section::Themes(Some(edit_id)), cx)),
                    )
            })
    }

    fn set_thumbnails(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.thumbnails = on;
        let saved = self.db.set_setting("slide_view", if on { "thumbnails" } else { "list" });
        self.report(saved, window, cx);
        self.scroll_target = self.cue.or(self.live_ix);
        cx.notify();
    }

    fn render_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The slide count changed without `build_slides` (an unavailable item has none).
        if self.slide_rows.item_count() != self.slides.len() {
            self.reset_slide_rows();
        }
        let new = std::mem::take(&mut self.slide_rows_new);
        if let Some(ix) = self.scroll_target.take() {
            self.scroll_target = reveal_row(&self.slide_rows, ix, new, &self.panes.center, cx);
        }
        list(self.slide_rows.clone(), cx.processor(|this, ix, window, cx| this.render_slide_row(ix, window, cx)))
            .flex_1()
            .min_h_0()
            .p_2()
            .into_any_element()
    }

    /// Not asked of a passage: the operator doesn't write it, and the list would measure all of a long psalm as it loads.
    fn too_small(&self, ix: usize, window: &Window, cx: &App) -> bool {
        let Some(slide) = self.slide_live(ix).filter(|slide| !slide.prose) else { return false };
        let prefs = self.prefs.read(cx);
        let looks = prefs.all_looks();
        // Alone, so the icon marks the slide that makes the whole song small.
        let alone = Live { group: Arc::from([]), ..slide };
        let look = outputs::find(&looks, prefs.outputs.first().map_or(outputs::FULL, |o| &o.look));
        output::too_small(&look.apply(&alone, &prefs.themes), self.output_aspect(cx), window)
    }

    fn qa_small_slides(&self, window: &Window, cx: &App) -> usize {
        (0..self.slides.len()).filter(|&ix| self.too_small(ix, window, cx)).count()
    }

    fn render_slide_row(&mut self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(slide) = self.slides.get(ix) else { return div().into_any_element() };
        let small = self.too_small(ix, window, cx);
        let theme = cx.theme();
        let is_live = Some(ix) == self.live_ix;
        let is_cue = Some(ix) == self.cue;
        let starts = ix == 0 || self.slides[ix - 1].label != slide.label;
        let tally = Tally::of(is_live, is_cue, self.cleared);
        let pill = (starts && !slide.label.is_empty()).then(|| SectionPill { strong: tally.is_some(), ..section_pill(&slide.label) });
        let tag = tally.map(|t| t.tag(cx));
        // One 20 pt slot per line of the gutter: the tag takes the pill's second slot, or the
        // first when there is no pill, so the row's height never changes when it comes or goes.
        let slot = || div().h_5().flex().items_center();
        let gutter = match pill {
            Some(pill) => v_flex().child(slot().child(pill)).child(slot().children(tag)),
            None => v_flex().child(slot().children(tag)),
        };
        let row = h_flex()
            .id(("slide", ix))
            .role(Role::Button)
            .aria_label(slide_name(slide, small, tally))
            .aria_selected(is_live)
            .items_start()
            .gap_3()
            .px_2()
            .py_1p5()
            .rounded_md()
            .border_1()
            .cursor_pointer()
            .border_color(theme.border)
            .map(|d| match tally.map(|t| t.color(cx)) {
                Some(c) => d.border_color(c).bg(c.opacity(TALLY)).hover(move |d| d.bg(c.opacity(TALLY_HOVER))),
                None => d.hover(|d| d.bg(theme.list_hover)),
            })
            .child(gutter.w(scaled(76.)).flex_none().items_start())
            .child(div().flex_1().min_w_0().text_sm().map(|d| match slide.text.is_empty() {
                true => d.italic().text_color(crate::look::secondary(tally.is_some(), cx)).child(t!("Background only")),
                false => d.child(plain_text(&slide.text)),
            }))
            .when(small, |d| d.child(small_text_icon(ix, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, _| this.menu_slide = Some(ix)))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                if !this.locked_out(window, cx) {
                    this.show(ix, cx);
                }
            }));
        // A list row is laid out on its own: as wide as the list, with the space a column's gap gave as padding.
        div()
            .w_full()
            // Space between sections, so a song's sections read as groups. Bible slides are one verse each: they
            // stay evenly spaced.
            .when(starts && ix > 0 && self.song.is_some(), |d| d.pt_2())
            .when(ix + 1 < self.slides.len(), |d| d.pb_1())
            .child(row)
            .into_any_element()
    }

    fn render_grid(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The grid's width from the last layout; the first frame guesses and corrects itself.
        let width = self.grid_scroll.0.borrow().last_item_size.map_or(600., |s| f32::from(s.item.width));
        let (cols, thumb_w) = grid_layout(width);
        if let Some(ix) = self.scroll_target.take() {
            self.grid_scroll.scroll_to_item(ix / cols, ScrollStrategy::Nearest);
        }
        let aspect = self.output_aspect(cx);
        let rows = self.slides.len().div_ceil(cols);
        uniform_list(
            "slide-grid",
            rows,
            cx.processor(move |this, range: Range<usize>, window, cx| {
                if this.grid_scroll.0.borrow().last_item_size.is_some_and(|s| f32::from(s.item.width) != width) {
                    window.request_animation_frame();
                }
                let parts = section_parts(&this.slides);
                range
                    .map(|row| {
                        let slides = row * cols..((row + 1) * cols).min(this.slides.len());
                        h_flex()
                            .items_start()
                            .gap(px(GRID_GAP))
                            .pb(px(GRID_GAP))
                            .children(slides.map(|ix| this.render_thumb(ix, parts[ix], thumb_w, aspect, window, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.grid_scroll)
        .flex_1()
        .min_h_0()
        .p_2()
        .into_any_element()
    }

    /// `part`: (n, of) for one slide of a section split over several.
    fn render_thumb(
        &self,
        ix: usize,
        part: Option<(usize, usize)>,
        w: f32,
        aspect: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_live = Some(ix) == self.live_ix;
        let tally = Tally::of(is_live, Some(ix) == self.cue, self.cleared);
        let small = self.too_small(ix, window, cx);
        let label = self.slides[ix].label.clone();
        let inner = size(px(w - 4.), px((w - 4.) / aspect));
        let slide = render_slide_as(&self.slide_live(ix).unwrap_or_default(), inner, Motion::Still, window, cx);
        let theme = cx.theme();
        let hover = theme.muted_foreground;
        v_flex()
            .id(("thumb", ix))
            .role(Role::Button)
            .aria_label(slide_name(&self.slides[ix], small, tally))
            .aria_selected(is_live)
            .w(px(w))
            .gap_1()
            .cursor_pointer()
            .child(
                div()
                    .w(px(w))
                    .h(inner.height + px(4.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_2()
                    .map(|d| match tally.map(|t| t.color(cx)) {
                        Some(c) => d.border_color(c),
                        None => d.border_color(theme.border).hover(|d| d.border_color(hover)),
                    })
                    .child(slide),
            )
            .child(
                h_flex()
                    .h_5()
                    .gap_1()
                    .when(!label.is_empty(), |d| d.child(section_pill(&label)))
                    .when_some(part, |d, (n, of)| {
                        d.child(div().text_xs().text_color(theme.muted_foreground).child(format!("{n}/{of}")))
                    })
                    .child(div().flex_1())
                    .when(small, |d| d.child(small_text_icon(ix, cx)))
                    .children(tally.map(|t| t.tag(cx))),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, _| this.menu_slide = Some(ix)))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                if !this.locked_out(window, cx) {
                    this.show(ix, cx);
                }
            }))
    }

    /// Width / height of the output display, so previews and thumbnails match it. Kept until the displays or
    /// the prefs change: a video's frames redraw the preview.
    fn output_aspect(&self, cx: &App) -> f32 {
        let aspect = self.aspect.get().unwrap_or_else(|| {
            self.output_target(cx).map_or(16. / 9., |d| {
                let b = d.bounds();
                f32::from(b.size.width) / f32::from(b.size.height).max(1.)
            })
        });
        self.aspect.set(Some(aspect));
        aspect
    }

    /// Starts the wait for `live` to be up, if it is a change that moves on an output: its whole transition and a
    /// beat (with Cut, a beat). Another change within it starts it over, and the last one's never ends.
    fn wait_for_transition(&mut self, live: &Live, cx: &mut Context<Self>) {
        let old = self.preview_live.replace(live.clone());
        if old.is_some_and(|old| output::fades(&old, live) == (false, false)) {
            return;
        }
        let length = self.longest_transition(live, cx) + BEAT;
        self.coming_in = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(length).await;
            _ = this.update(cx, |this, cx| this.look_ahead(cx));
        }));
    }

    /// Once the slide just shown is up: the outputs lay out what Go shows next (`output::cue`), and the preview the
    /// slide after it, unless it has drawn that one before. Not sooner: a frame of either within a transition makes
    /// the transition's own frames late, and one in the key's own draw makes the key slower.
    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        self.coming_in = None;
        let next = self.next_slide(cx).map(|(next, _)| next);
        self.cue_outputs(next.as_ref(), cx);
        if self.slide_after_next().is_some_and(|after| !self.preview_has_drawn(&after)) {
            self.panes.preview.update(cx, |_, cx| cx.notify());
        }
    }

    fn slide_after_next(&self) -> Option<Live> {
        match next_target(self.cue, self.live_ix, self.cleared, self.at_item_end(), self.item_at(1)) {
            Next::Slide(ix) => self.slide_live(ix + 1),
            Next::Item(_) => None,
        }
    }

    fn preview_has_drawn(&self, slide: &Live) -> bool {
        self.preview_drew.iter().any(|(text, theme)| *text == slide.text && *theme == slide.theme)
    }

    fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // In practice the strip under the title bar says it.
        let hint = !self.output_open(cx) && self.practice.is_none();
        let live = self.live.read(cx).clone();
        let media_times = self.render_media_times(&live, cx);
        let preview = self.preview_size(hint as usize * 2 + media_times.is_some() as usize, window, cx);
        let next = self.next_slide(cx);
        let nothing_next = next.is_none();
        let (next, _) = next.unwrap_or_else(|| self.nothing_next());
        // What Go shows next (a cue, a loaded item's first slide, the next item's): its pictures are
        // decoded for the outputs now, so they go up sharp in the first frame.
        self.warm_pictures(&next, cx);
        self.wait_for_transition(&live, cx);
        let settled = self.coming_in.is_none();
        if settled {
            self.cue_outputs((!nothing_next).then_some(&next), cx);
        }
        let open = self.output_open(cx);
        let live_slide = render_slide_as(&live, preview, Motion::Preview, window, cx);
        let next_slide = render_slide_as(&next, preview, Motion::Next, window, cx);
        // The slide after NEXT, its text laid out unseen once: Next makes it NEXT, drawn in the key's own frame, and
        // then finds its lines shaped and its glyphs drawn.
        let after = self.slide_after_next().filter(|a| settled && !self.preview_has_drawn(a));
        for slide in [&live, &next].into_iter().chain(&after) {
            if !self.preview_has_drawn(slide) {
                self.preview_drew.push_back((slide.text.clone(), slide.theme.clone()));
            }
        }
        while self.preview_drew.len() > PREVIEW_DREW {
            self.preview_drew.pop_front();
        }
        let (live_shield, next_shield) = (self.shield(cx), self.shield(cx));
        let status = self.render_status(cx);
        let border = cx.theme().border;
        let frame = |el: Div, highlight: Option<Hsla>| {
            div()
                .w(preview.width + px(4.))
                .h(preview.height + px(4.))
                .rounded_md()
                .overflow_hidden()
                .border_2()
                .border_color(highlight.unwrap_or(border))
                .child(el)
        };
        let palette = crate::look::palette(cx);
        let live_border = (open && !live.black && live.shows_something()).then_some(palette.live.into());
        let overlay = if live.black {
            Some(t!("BLACK · . to restore"))
        } else if let Some(text) = self.override_text() {
            Some(text)
        } else {
            match (self.cleared, live.layers.hide_background) {
                (true, true) => Some(t!("TEXT AND BACKGROUND CLEARED")),
                (true, false) => Some(t!("CLEARED · Esc to show")),
                (false, true) => Some(t!("BACKGROUND CLEARED")),
                (false, false) => None,
            }
        };
        let live_name = preview_name(
            if self.practice.is_some() { t!("PRACTICE") } else { t!("LIVE") },
            overlay.clone(),
            &live,
        );
        let next_name = preview_name(t!("NEXT"), nothing_next.then(|| t!("NOTHING NEXT")), &next);
        v_flex()
            .w_full()
            .gap(px(PREVIEW_GAP))
            .p(px(Frame::of(window).margin))
            .child(status)
            .child(
                div()
                    .relative()
                    .child(frame(live_slide, live_border).id("live-preview").role(Role::Image).aria_label(live_name))
                    .when_some(overlay, |d, text| d.child(over_preview(text, cx)))
                    .child(live_shield),
            )
            .children(media_times)
            .when(hint, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(palette.secondary)
                        .child(if self.output_waiting() {
                            t!("Waiting for the projector. The output comes back black when it reconnects.")
                        } else {
                            t!("Output window is hidden. Press %{keys} to show it.", keys = key_label("secondary-shift-o"))
                        }),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .child(crate::look::parts::heading(t!("Next")).flex_none())
                    .children(self.next_note().map(|note| service::note_line("next-note", note, cx))),
            )
            // Dimmed with an overlay: `.opacity()` doesn't fade a video background.
            .child(
                div()
                    .relative()
                    .child(
                        frame(next_slide.child(div().absolute().inset_0().bg(black().opacity(0.15))), self.cue.map(|_| palette.primary.into()))
                            .id("next-preview")
                            .role(Role::Image)
                            .aria_label(next_name),
                    )
                    .children(after.map(|a| frame(render_text(&a, preview, window), None).absolute().top_0().opacity(0.)))
                    // A bare background would read as a blank slide coming.
                    .when(nothing_next, |d| {
                        d.child(over_preview(t!("NOTHING NEXT"), cx))
                    })
                    .child(next_shield),
            )
            .child(self.render_transport(window, cx))
    }

    /// Over a preview, whose video's layer would take the mouse from the window, and with a click the keyboard: clicks,
    /// scrolling and dropped files there go where the rest of the pane's go.
    fn shield(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let by = event.delta.pixel_delta(window.line_height()).y;
                this.preview_scroll.set_offset(this.preview_scroll.offset() + point(px(0.), by));
                this.panes.preview.update(cx, |_, cx| cx.notify());
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.import_dropped(paths.paths(), window, cx)))
    }

    /// Through `step`, like the keys, so the output lock and the service run-through apply.
    fn render_transport(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.slides.is_empty();
        let height = Frame::of(window).transport();
        h_flex()
            .gap(px(10.))
            .child(
                Button::new("prev-slide")
                    .w(px(height))
                    .h(px(height))
                    .rounded(px(height / 2.))
                    .border_0()
                    .icon(Icon::new(IconName::ArrowLeft).size_5())
                    .accessibility_label(t!("Previous"))
                    .disabled(empty && self.places.on_air.is_none())
                    .tooltip(t!("Previous slide (← or ↑)"))
                    .on_click(cx.listener(|this, _, window, cx| this.step(-1, window, cx))),
            )
            .child(
                Button::new("next-slide")
                    .primary()
                    .flex_1()
                    .h(px(height))
                    .rounded(px(height / 2.))
                    .accessibility_label(t!("Next"))
                    .child(div().text_base().font_extrabold().child(t!("Next")))
                    .child(Icon::new(IconName::ArrowRight).size_5())
                    .disabled(empty)
                    .tooltip(t!("Next slide; at an item's end, the next item (→ or Space)"))
                    .on_click(cx.listener(|this, _, window, cx| this.step(1, window, cx))),
            )
    }

    /// A preview's slide, inside its frame's border: as wide as the panel, but never so high that Next would leave the
    /// window. `lines` of small text come between the two.
    fn preview_size(&self, lines: usize, window: &Window, cx: &App) -> Size<Pixels> {
        let (frame, k) = (Frame::of(window), f32::from(scaled_px(1., cx)));
        let line = |size: f32| (size * k * std::f32::consts::GOLDEN_RATIO).ceil();
        let practice = if self.practice.is_some() { practice::STRIP_H + frame.margin } else { 0. };
        let timers = if self.timer_readouts().is_some() { frame::timers_h(k) } else { 0. };
        let panel = f32::from(window.viewport_size().height) - frame.bar - frame.margin - 2. - practice - timers;
        let rest = 2. * frame.margin + 2. * line(15.) + 4. * PREVIEW_GAP + frame.transport() + lines as f32 * (line(12.) + PREVIEW_GAP);
        let (w, h) = (frame.right_w - 2. * frame.margin - 2. - 4., (panel - rest) / 2. - 4.);
        let aspect = self.output_aspect(cx);
        let w = w.min(h * aspect).max(120.).floor();
        size(px(w), px(w / aspect))
    }
}

/// Words over a preview, readable on any slide.
fn over_preview(words: Cow<'static, str>, cx: &App) -> Div {
    let words = crate::look::parts::tag(words, crate::look::parts::Tag::Strong, cx);
    div().absolute().inset_0().flex().items_center().justify_center().child(words)
}

impl Render for Operator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render("operator", cx);
        let frame = Frame::of(window);
        let Frame { margin, right_w, .. } = frame;
        if self.window_buttons != frame.window_buttons() {
            self.window_buttons = frame.window_buttons();
            crate::platform::place_window_buttons(window, self.window_buttons);
        }
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Operator")
            // A click beside everything leaves the keys with the editor: here the slides would get them.
            .when(self.editing(), |d| d.on_any_mouse_down(|_, window, _| window.prevent_default()))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::toggle_clear))
            .on_action(cx.listener(Self::toggle_output))
            .on_action(cx.listener(|this, _: &practice::TogglePractice, window, cx| this.toggle_practice(window, cx)))
            .on_action(cx.listener(Self::resume))
            .on_action(cx.listener(|this, _: &ToggleStage, window, cx| this.toggle_stage(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSermonTimer, _, cx| this.toggle_timer(true, cx)))
            .on_action(cx.listener(|_, _: &OpenSettings, _, cx| settings::open(Section::General, cx)))
            .on_action(cx.listener(|this, _: &NewSong, window, cx| this.edit_song(Song::default(), window, cx)))
            .on_action(cx.listener(|this, _: &PutBackItem, window, cx| this.put_back_last(window, cx)))
            .on_action(cx.listener(|this, _: &EditSlide, window, cx| {
                if let Some(ix) = this.live_ix.or(this.cue) {
                    this.edit_slide(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SaveSong, window, cx| match this.item_editor {
                Some(_) => this.save_item(window, cx),
                None => this.save_song(window, cx),
            }))
            .on_action(cx.listener(|this, _: &ShowSongs, window, cx| this.set_tab(0, window, cx)))
            .on_action(cx.listener(|this, _: &ShowBible, window, cx| this.set_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &ShowService, window, cx| this.set_tab(2, window, cx)))
            .on_action(cx.listener(|this, _: &NextItem, window, cx| _ = this.step_item(1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevItem, window, cx| _ = this.step_item(-1, window, cx)))
            .on_action(cx.listener(|this, _: &MoveItemUp, window, cx| this.move_item(-1, window, cx)))
            .on_action(cx.listener(|this, _: &MoveItemDown, window, cx| this.move_item(1, window, cx)))
            .on_action(cx.listener(|this, _: &LoadItem, window, cx| match (this.tab, this.sel_ix()) {
                (2, Some(ix)) => this.load_entry(ix, window, cx),
                (listener::TAB, _) => this.load_heard(None, window, cx),
                _ => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &RemoveItem, window, cx| match (this.tab, this.sel_ix()) {
                (2, Some(_)) => this.remove_item(window, cx),
                _ => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &FindFocus, window, cx| match this.tab {
                // The palette is a search already.
                _ if this.palette.is_some() => {}
                // No search box of their own: letters typed after ⌘F must not reach the slides.
                2 | listener::TAB => this.toggle_palette(window, cx),
                tab => this.set_tab(tab, window, cx),
            }))
            .on_key_down(cx.listener(Self::on_key))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                if event.keystroke.key == "enter" {
                    this.enter_let_go();
                }
            }))
            .on_action(cx.listener(Self::open_row_menu))
            .on_action(cx.listener(|this, _: &palette::TogglePalette, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &print::Print, window, cx| this.open_print(window, cx)))
            .on_action(cx.listener(|this, _: &order::NewServiceFromList, window, cx| this.new_from_list(window, cx)))
            .on_action(cx.listener(|this, _: &shortcuts::ShowShortcuts, window, cx| this.show_shortcuts(window, cx)))
            .on_action(cx.listener(|_, _: &ConnectDevices, window, cx| settings::open_connect_dialog(window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.import_dropped(paths.paths(), window, cx)))
            .relative()
            .map(|d| Self::control_actions(d, cx))
            .map(|d| Self::layer_actions(d, cx))
            .map(|d| Self::listener_actions(d, cx))
            .text_color(cx.theme().foreground)
            .child(crate::look::backdrop(cx))
            // The title bar stays outside the cache: a reused view doesn't replay the window-control
            // areas (drag, minimize, close) it sets on Windows.
            .child(
                frame::title_bar(window)
                    // The kit's own × (Linux), which would close the window without asking.
                    .on_close_window(cx.listener(|this, _, window, cx| this.ask_quit(window, cx)))
                    .child(cached_pane(&self.panes.toolbar, window))
                    .children(crate::look::parts::window_buttons(window, cx)),
            )
            .children(self.render_practice(margin, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .px(px(margin))
                    .pb(px(margin))
                    .child(
                        div().flex_1().min_w_0().h_full().child(
                            frame::panes_handle(h_resizable("panes"))
                                .with_state(&self.pane_sizes)
                                .child(
                                    resizable_panel()
                                        .size(library_min_w(cx) + px(34.))
                                        .size_range(library_min_w(cx)..px(480.))
                                        .child(div().size_full().pr(px(PANES_GAP)).child(
                                            panel(cx).size_full().child(cached_pane(&self.panes.library, window)),
                                        )),
                                )
                                .child(resizable_panel().child(
                                    div().size_full().px(px(PANES_GAP)).child(cached_pane(&self.panes.center, window)),
                                )),
                        ),
                    )
                    .child(
                        panel(cx)
                            .w(px(right_w))
                            .flex_none()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().min_h_0().child(cached_pane(&self.panes.preview, window)))
                            .when(self.timer_readouts().is_some(), |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .h(px(frame::timers_h(f32::from(scaled_px(1., cx)))))
                                        .p(px(4.))
                                        .border_t_1()
                                        .border_color(cx.theme().border)
                                        .child(cached_pane(&self.panes.timers, window)),
                                )
                            }),
                    ),
            )
            .child(div().absolute().inset_0().drag_over::<ExternalPaths>(|style, _, _, cx| {
                style.bg(cx.theme().primary.opacity(0.12)).border_4().border_color(cx.theme().primary)
            }))
            .children(self.render_palette(cx))
    }
}

#[derive(Clone, Copy)]
enum PaneKind {
    Toolbar,
    Library,
    Center,
    Preview,
    Timers,
}

/// Past a transition's length before anything is laid out ahead (`Operator::look_ahead`): an output starts its
/// transition a frame or two after the key, and draws a last frame when it is over.
const BEAT: Duration = Duration::from_millis(100);
/// How many slides `preview_drew` keeps: GPUI holds the last 16,384 glyphs it shaped, a hundred slides or so.
const PREVIEW_DREW: usize = 64;

struct Panes {
    toolbar: Entity<Pane>,
    library: Entity<Pane>,
    center: Entity<Pane>,
    preview: Entity<Pane>,
    timers: Entity<Pane>,
}

/// A part of the operator window in a view of its own, drawn by the operator's render function for
/// it. A playing video or a ticker redraws the view that drew it: the preview, not the operator.
/// Every pane is drawn `cached_pane`, reused until the operator or the prefs notify, the live slide changes
/// what it shows (`shown_of_live`), `Operator::redraw` names it, the window refreshes or its bounds change,
/// so a state a pane shows must reach it through one of those when it changes.
struct Pane {
    kind: PaneKind,
    operator: WeakEntity<Operator>,
    live: Option<LiveShown>,
    _watch: [Subscription; 3],
}

/// What the toolbar (Black, Clear menu, message pill, Listen) and the library (a service row's LIVE
/// tag) show of `Live`: a slide change within an item or a caption word changes none of it.
#[derive(PartialEq)]
struct LiveShown {
    black: bool,
    blank: bool,
    hide_background: bool,
    message: Option<SharedString>,
    overlay: bool,
    captions: bool,
}

fn shown_of_live(kind: PaneKind, live: &Live) -> Option<LiveShown> {
    matches!(kind, PaneKind::Toolbar | PaneKind::Library).then(|| LiveShown {
        black: live.black,
        blank: live.text.is_empty() && live.media.is_none(),
        hide_background: live.layers.hide_background,
        message: live.layers.message.as_ref().map(|m| m.text.clone()),
        overlay: live.layers.overlay.is_some(),
        captions: live.layers.captions.is_some(),
    })
}

impl Pane {
    fn new(
        kind: PaneKind,
        operator: &Entity<Operator>,
        live: &Entity<Live>,
        prefs: &Entity<Prefs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _watch = [
            cx.observe(operator, |_, _, cx| cx.notify()),
            cx.observe(live, |this, live, cx| {
                let shown = shown_of_live(this.kind, live.read(cx));
                if matches!(this.kind, PaneKind::Preview) || shown != this.live {
                    this.live = shown;
                    cx.notify();
                }
            }),
            cx.observe(prefs, |_, _, cx| cx.notify()),
        ];
        Self { kind, operator: operator.downgrade(), live: shown_of_live(kind, live.read(cx)), _watch }
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        crate::qa::render(["toolbar", "library", "center", "preview", "timers"][kind as usize], cx);
        let Some(operator) = self.operator.upgrade() else { return div().into_any_element() };
        // Each pane sits in a box laid out like the one it filled before it had a view: the title
        // bar's row, a resizable panel.
        operator.update(cx, |this, cx| match kind {
            PaneKind::Toolbar => h_flex().size_full().child(this.render_toolbar(window, cx)).into_any_element(),
            PaneKind::Library => div().flex().size_full().child(this.render_library(window, cx)).into_any_element(),
            PaneKind::Center => div().flex().size_full().child(this.render_center(window, cx)).into_any_element(),
            // The audio panel is past the end of a small window.
            PaneKind::Preview => {
                let pane = div().id("preview-pane").size_full().overflow_y_scroll().track_scroll(&this.preview_scroll);
                pane.child(this.render_preview(window, cx)).into_any_element()
            }
            PaneKind::Timers => this.render_timers(cx),
        })
    }
}

/// Drawn afresh every frame while assistive technology is on: GPUI builds the accessibility tree while prepainting,
/// which a reused view skips, so its controls would drop out of the tree.
fn cached_pane(pane: &Entity<Pane>, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        return pane.clone().into_any_element();
    }
    pane.clone().cached(StyleRefinement::default().size_full()).into_any_element()
}

/// Not for a click in the box, which places the cursor.
fn focus_search(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    field.update(cx, |s, cx| {
        s.focus(window, cx);
        s.select_all(window, cx);
    });
}

fn section_pill(label: &SharedString) -> SectionPill {
    SectionPill { label: label.clone(), strong: false }
}

#[derive(IntoElement)]
struct SectionPill {
    label: SharedString,
    /// On a tinted row.
    strong: bool,
}

impl RenderOnce for SectionPill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div().text_xs().font_bold().text_color(crate::look::secondary(self.strong, cx)).child(self.label)
    }
}

pub(crate) fn display_name(ix: usize, d: &Rc<dyn PlatformDisplay>, primary: Option<DisplayId>) -> String {
    let b = d.bounds();
    let (n, size) = (ix + 1, format!("{}×{}", f32::from(b.size.width), f32::from(b.size.height)));
    if Some(d.id()) == primary {
        t!("Display %{n} · %{size} (this screen)", n = n, size = size).into_owned()
    } else {
        t!("Display %{n} · %{size}", n = n, size = size).into_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Slide(usize),
    Item(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Following(usize),
    /// Loads the item on air again: the loaded one hasn't shown anything.
    Back,
    Show(usize),
}

/// Where Next (`delta` 1) or Previous (-1) goes, from the cue, else the live slide. `following`: the item after
/// a service item Next is at the end of; `on_air`: another item is on air. A slide past the last one means the last.
fn step_target(
    delta: isize,
    cue: Option<usize>,
    live: Option<usize>,
    cleared: bool,
    following: Option<usize>,
    on_air: bool,
) -> Step {
    match (following, cue, live) {
        (Some(item), ..) => Step::Following(item),
        (_, _, None) if delta < 0 && on_air => Step::Back,
        (_, Some(cue), _) => Step::Show(cue),
        (_, None, Some(ix)) if cleared => Step::Show(ix),
        (_, None, Some(ix)) => Step::Show(ix.saturating_add_signed(delta)),
        (_, None, None) => Step::Show(0),
    }
}

/// What NEXT previews. `at_end`: the loaded service item has nothing left (`at_item_end`);
/// `following`: the service item `]` loads. Cleared text comes back before anything moves on.
fn next_target(cue: Option<usize>, live: Option<usize>, cleared: bool, at_end: bool, following: Option<usize>) -> Next {
    match (cue, live, following) {
        (_, _, Some(item)) if at_end => Next::Item(item),
        (Some(cue), ..) => Next::Slide(cue),
        (None, Some(ix), _) if cleared => Next::Slide(ix),
        (None, Some(ix), _) => Next::Slide(ix + 1),
        (None, None, _) => Next::Slide(0),
    }
}

/// An `aria_label` is read only on an element with an id and a `Role`.
fn preview_name(heading: Cow<'static, str>, tag: Option<Cow<'static, str>>, live: &Live) -> SharedString {
    let words = (!live.black && !live.text.is_empty()).then(|| plain_text(&live.text).into());
    // A picture or a video has no words to say.
    let empty = tag.is_none() && words.is_none() && live.media.is_none();
    let parts = [Some(heading), tag, words, empty.then(|| t!("Background only"))];
    parts.into_iter().flatten().collect::<Vec<_>>().join(". ").into()
}

/// Which slide is live is its selected state, not its name.
fn slide_name(slide: &SlideItem, small: bool, tally: Option<Tally>) -> SharedString {
    let name = match (slide.label.is_empty(), slide.text.is_empty()) {
        (_, true) => t!("Background only").into(),
        (true, false) => plain_text(&slide.text),
        (false, false) => format!("{}: {}", slide.label, plain_text(&slide.text)),
    };
    let name = if tally == Some(Tally::Cleared) { format!("{name}, {}", t!("cleared")) } else { name };
    if small { format!("{name}. {}", t!("Small on the screen. Split this slide with a blank line.")).into() } else { name.into() }
}

fn small_text_icon(ix: usize, cx: &App) -> impl IntoElement {
    let tip = |window: &mut Window, cx: &mut App| {
        Tooltip::new(SharedString::from(t!("Small on the screen. Split this slide with a blank line."))).build(window, cx)
    };
    div()
        .id(("small-text", ix))
        .flex_none()
        .child(Icon::new(IconName::TriangleAlert).small().text_color(cx.theme().warning))
        .tooltip(tip)
}

const PANES_GAP: f32 = 8.;
const PREVIEW_GAP: f32 = 10.;

/// The library panel's smallest width, with the space beside it.
fn library_min_w(cx: &App) -> Pixels {
    px(PANES_GAP) + scaled_px(256., cx)
}

/// Scrolls a list measured whole (`ListState::measure_all`) the least that shows row `ix`. A list reset and not drawn
/// since (`new`) has no row heights yet, so a reveal now would put the row at the top: the row comes back instead, to
/// be revealed in `pane`'s next frame, which this asks for, when every row is measured.
fn reveal_row(rows: &ListState, ix: usize, new: bool, pane: &Entity<Pane>, cx: &mut Context<Operator>) -> Option<usize> {
    if !new {
        rows.scroll_to_reveal_item(ix);
        return None;
    }
    let pane = pane.clone();
    cx.defer(move |cx| pane.update(cx, |_, cx| cx.notify()));
    Some(ix)
}

fn on_air(open: bool, live: &Live) -> bool {
    open && (!live.text.is_empty() || live.media.is_some()) && !live.black
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tally {
    Live,
    Cleared,
    Cued,
}

impl Tally {
    /// Live wins over the cue.
    fn of(is_live: bool, is_cue: bool, cleared: bool) -> Option<Self> {
        match (is_live, is_cue) {
            (true, _) => Some(if cleared { Tally::Cleared } else { Tally::Live }),
            (false, true) => Some(Tally::Cued),
            _ => None,
        }
    }

    /// Its tag's text, an English key.
    fn name(self) -> &'static str {
        match self {
            Tally::Live => tk!("LIVE"),
            Tally::Cleared => tk!("CLEARED"),
            Tally::Cued => tk!("NEXT"),
        }
    }

    fn color(self, cx: &App) -> Hsla {
        let palette = crate::look::palette(cx);
        match self {
            Tally::Live => palette.live,
            Tally::Cleared => palette.secondary,
            Tally::Cued => palette.primary,
        }
        .into()
    }

    fn tag(self, cx: &App) -> Div {
        frame::tally_tag(self, cx)
    }
}

/// For each slide, the index of the first one of its run: the slides of one section in a row (a verse split by lines
/// per slide). A slide repeating the run's first one starts a new run (C C). Never decreases.
fn section_starts(slides: &[SlideItem]) -> Vec<usize> {
    let mut starts: Vec<usize> = Vec::with_capacity(slides.len());
    for (ix, s) in slides.iter().enumerate() {
        let start = match starts.last() {
            Some(&st) if !s.label.is_empty() && slides[ix - 1].label == s.label && slides[st].text != s.text => st,
            _ => ix,
        };
        starts.push(start);
    }
    starts
}

fn section_parts(slides: &[SlideItem]) -> Vec<Option<(usize, usize)>> {
    let starts = section_starts(slides);
    starts
        .iter()
        .enumerate()
        .map(|(ix, &st)| {
            let of = starts.partition_point(|&o| o <= st) - st;
            (of > 1).then_some((ix - st + 1, of))
        })
        .collect()
}

/// In points, `size` in rems. Measure with this, never by drawing a control twice: with a screen reader on, a debug
/// build panics.
fn text_width(text: &str, size: f32, weight: FontWeight, window: &Window, cx: &App) -> f32 {
    line_width(text, size, Font { weight, ..font(cx.theme().font_family.clone()) }, window)
}

/// Tells the QA channel when a part of `row`, in its first children, lies over the next one or past the row's end.
fn watched(row: Div) -> Div {
    if !crate::qa::on() {
        return row;
    }
    row.relative().child(div().absolute().inset_0()).on_children_prepainted(|parts, _, _| {
        let [row, parts @ ..] = &parts[..] else { return };
        let beside = |a: &Bounds<Pixels>, b: &Bounds<Pixels>| a.top() < b.bottom() && b.top() < a.bottom();
        let next = parts.windows(2).filter(|two| beside(&two[0], &two[1])).map(|two| two[0].right() - two[1].left());
        let out = parts.iter().map(|part| (part.right() - row.right()).max(row.left() - part.left()));
        let over = out.chain(next).fold(px(0.), Pixels::max);
        crate::qa::library(Some(f32::from(over).round()));
    })
}

fn line_width(text: &str, size: f32, font: Font, window: &Window) -> f32 {
    let run = TextRun { len: text.len(), font, color: black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(text.to_string().into(), window.rem_size() * size, &[run], None).width)
}

/// `shown`, as wide as the widest of `all`, so a control keeps its width when its text changes.
fn steady_label(shown: SharedString, all: impl IntoIterator<Item = SharedString>) -> Div {
    v_flex().child(shown).children(all.into_iter().map(|text| div().h_0().overflow_hidden().child(text)))
}

fn empty_state(icon: IconName, title: impl Into<SharedString>, body: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .items_center()
        .gap_2()
        .py_8()
        .px_4()
        .text_center()
        .child(Icon::new(icon).size_8().text_color(cx.theme().muted_foreground))
        .child(div().font_semibold().child(title.into()))
        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(body.into()))
}

/// None also when its theme was deleted.
fn own_theme(theme_id: Option<i64>, themes: &[Arc<Theme>]) -> Option<i64> {
    theme_id.filter(|id| themes.iter().any(|t| t.id == *id))
}

fn grid_layout(width: f32) -> (usize, f32) {
    let cols = ((width + GRID_GAP) / (MIN_THUMB + GRID_GAP)).floor().max(1.) as usize;
    (cols, ((width - GRID_GAP * (cols - 1) as f32) / cols as f32).max(MIN_THUMB / 4.))
}

#[cfg(test)]
mod tests {
    use super::{
        GRID_GAP, Live, MIN_THUMB, Next, PaneKind, SlideItem, Step, Tally, grid_layout, next_target, preview_name, section_parts,
        shown_of_live, step_target,
    };
    use crate::layers::{Captions, Layers};
    use std::sync::Arc;

    #[test]
    fn a_slide_says_live_only_while_its_words_are_up() {
        let name = |live, cue, cleared| Tally::of(live, cue, cleared).map(Tally::name);
        assert_eq!(name(true, true, false), Some("LIVE"));
        assert_eq!(name(true, true, true), Some("CLEARED"));
        // Clear says nothing of the cue, or of another slide.
        assert_eq!(name(false, true, true), Some("NEXT"));
        assert_eq!(name(false, false, true), None);
    }

    #[test]
    fn a_preview_says_what_the_audience_sees() {
        let live = Live { text: "Amazing\nGrace".into(), ..Live::default() };
        assert_eq!(preview_name("LIVE".into(), None, &live), "LIVE. Amazing\nGrace");
        assert_eq!(preview_name("LIVE".into(), Some("BLACK".into()), &Live { black: true, ..live }), "LIVE. BLACK");
        assert_eq!(preview_name("LIVE".into(), Some("CLEARED".into()), &Live::default()), "LIVE. CLEARED");
        assert_eq!(preview_name("NEXT".into(), None, &Live::default()), "NEXT. Background only");
    }

    #[test]
    fn panes_redraw_for_the_live_state_they_show() {
        let slide = Live { text: "one".into(), ..Live::default() };
        let words = |heard: &str| {
            let current = heard.to_string().into();
            let captions = Captions { previous: "".into(), current, style: Default::default() };
            Live { layers: Layers { captions: Some(Arc::new(captions)), ..Layers::default() }, ..slide.clone() }
        };
        for kind in [PaneKind::Toolbar, PaneKind::Library] {
            let shown = |live: &Live| shown_of_live(kind, live);
            // A slide change and a caption's new word change nothing the toolbar's buttons or the library's live
            // tag show.
            assert!(shown(&slide) == shown(&Live { text: "two".into(), ..slide.clone() }));
            assert!(shown(&words("a")) == shown(&words("a b")));
            // Black, a blank screen and captions coming on do.
            assert!(shown(&slide) != shown(&Live { black: true, ..slide.clone() }));
            assert!(shown(&slide) != shown(&Live { text: "".into(), ..slide.clone() }));
            assert!(shown(&slide) != shown(&words("a")));
        }
        // The centre shows none of it; the preview all of it, so it redraws for every change.
        assert!(shown_of_live(PaneKind::Center, &slide).is_none());
        assert!(shown_of_live(PaneKind::Preview, &slide).is_none());
    }

    #[test]
    fn next_follows_the_cue_then_the_live_slide() {
        assert_eq!(next_target(Some(3), Some(1), false, false, Some(2)), Next::Slide(3));
        assert_eq!(next_target(None, Some(1), false, false, None), Next::Slide(2));
        // Cleared text comes back first.
        assert_eq!(next_target(None, Some(1), true, false, None), Next::Slide(1));
        assert_eq!(next_target(None, None, false, false, Some(0)), Next::Slide(0));
    }

    #[test]
    fn next_at_the_end_of_a_service_item_is_the_following_item() {
        assert_eq!(next_target(None, Some(4), false, true, Some(2)), Next::Item(2));
        // The last item: past the end, which shows the background only.
        assert_eq!(next_target(None, Some(4), false, true, None), Next::Slide(5));
    }

    #[test]
    fn previous_goes_back_to_the_item_on_air_until_the_loaded_one_shows() {
        let (next, previous) = (1, -1);
        // Loaded after an overshoot, or looked up: cued or not, nothing of it shown.
        assert_eq!(step_target(previous, Some(0), None, false, None, true), Step::Back);
        assert_eq!(step_target(previous, None, None, true, None, true), Step::Back);
        assert_eq!(step_target(next, Some(0), None, false, None, true), Step::Show(0));
        // Nothing is on air, or the loaded item is.
        assert_eq!(step_target(previous, Some(3), None, false, None, false), Step::Show(3));
        assert_eq!(step_target(previous, None, Some(2), false, None, false), Step::Show(1));
        assert_eq!(step_target(previous, None, Some(0), false, None, false), Step::Show(0));
        // Cleared text comes back first, both ways.
        assert_eq!(step_target(previous, None, Some(2), true, None, false), Step::Show(2));
        assert_eq!(step_target(next, None, Some(2), true, None, false), Step::Show(2));
        assert_eq!(step_target(next, None, Some(2), false, Some(4), false), Step::Following(4));
        assert_eq!(step_target(next, None, Some(2), false, None, false), Step::Show(3));
    }

    #[test]
    fn split_sections_are_numbered() {
        let slide = |label: &'static str, text: &'static str| SlideItem {
            label: label.into(),
            text: text.into(),
            caption: "".into(),
            verses: None,
            chords: "".into(),
        };
        let slides = [("Verse 1", "a"), ("Verse 1", "b"), ("Chorus", "c"), ("Chorus", "c"), ("", "x"), ("", "y")];
        let parts = section_parts(&slides.map(|(l, t)| slide(l, t)));
        assert_eq!(parts, [Some((1, 2)), Some((2, 2)), None, None, None, None]);
        // A two-slide chorus sung twice in a row: two runs of two.
        let parts = section_parts(&["a", "b", "a", "b"].map(|t| slide("Chorus", t)));
        assert_eq!(parts, [Some((1, 2)), Some((2, 2)), Some((1, 2)), Some((2, 2))]);
    }

    #[test]
    fn grid_fills_the_width() {
        for width in [120., 200., 407., 408., 600., 1000., 1700.] {
            let (cols, w) = grid_layout(width);
            assert!(cols >= 1);
            assert!(cols == 1 || w >= MIN_THUMB, "{width}: {cols} x {w}");
            assert!((w * cols as f32 + GRID_GAP * (cols - 1) as f32 - width).abs() < 0.01 || width < MIN_THUMB);
        }
        assert_eq!(grid_layout(407.).0, 1);
        assert_eq!(grid_layout(408.).0, 2);
        assert_eq!(grid_layout(1000.).0, 4);
    }
}
