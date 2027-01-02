mod arrangements;
mod chord_chart;
mod commands;
mod controls;
mod decks;
mod frame;
mod glide;
mod intel_mac;
mod listener;
mod media;
mod menu_bar;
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
mod scripture;
mod sermon;
mod service;
mod shortcuts;
mod slides;
mod songs;
mod stage;
mod stage_look;

pub use menu_bar::menus;
pub use remote::ConnectDevices;
pub use stage::{SERMON_LENGTHS, StageChoices, StageLanguage, StageLayout, StagePreview};
pub use stage_look::{StageColor, StageLook, StageNext, StageText};
pub use shortcuts::ShowShortcuts;
pub(crate) use songs::{day_label, lines_label};
pub(crate) use shortcuts::{binding, key_label, secondary_label};

use output_window::Waits;
use crate::look::notice::Notice;
use crate::bible::{Book, Verse};
use crate::db::{Db, Item, Song, SongHead};
use crate::library::{Library, Prefs};
use crate::look::dialog::{self, Dialog, Question, TextQuestion, ask, ask_final};
use crate::look::parts::{self, OpensMenu, Type, Typed, panel, words};
use crate::qa::watched;
use crate::output::{self, Live, Motion, plain_text, render_rounded, render_text};
use crate::outputs;
use crate::settings::{self, Section, large_text, scaled, scaled_px};
use crate::song::{SectionKind, section_kind};
use crate::theme::{self, Theme};
use gpui_kit::assets::IconName;
use gpui_kit::base::input::Escape;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem, ShowContextMenu};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, Theme as UiTheme, TitleBar, WindowExt, h_flex, h_resizable,
    resizable_panel, v_flex,
};
use gpui_kit::component::resizable::{ResizablePanelEvent, ResizableState};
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
        ToggleVideo,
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
        EditSlide,
        ToggleBlack,
        ShowMedia,
        SelectNext,
        SelectPrev,
        ShowSelected
    ]
);

/// Bindings that must not fire while the operator types in a field or has a menu open, which takes only some of the keys.
const NOT_TYPING: &str = "Operator && !Input && !PopupMenu && !Editor";
/// The slides' own, which also stay off in the library while an editor is open: only a click on the slides brings them
/// back.
const SLIDE_KEYS: &str = "Operator && !Input && !PopupMenu && !Editor && !Aside";
/// Those the video's position bar takes once Tab has reached it.
const STEP_KEYS: &str = "Operator && !Input && !PopupMenu && !Editor && !Aside && !Position";

/// Those that press a button reached with Tab, else run the service (`Operator::pressing`).
const PRESS_KEYS: &str = "Operator && !Input && !PopupMenu && !Editor && !Button";
const ADVANCE_KEY: &str = "Operator && !Input && !PopupMenu && !Editor && !Aside && !Button";
/// Black and the logo, which a menu has no use for.
const COVER_KEYS: &str = "Operator && !Input && !Editor && !Aside";
/// Of the service list and the slides once Tab brought the keys there.
const ROWS: &str = "Rows";
const SLIDE_ROWS: &str = "SlideRows";

/// After the Esc that closed something, one this soon was meant for it too, and clears nothing.
const ESC_SPENT: Duration = Duration::from_millis(500);

pub fn bind_keys(cx: &mut App) {
    menu_bar::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("right", NextSlide, Some(STEP_KEYS)),
        KeyBinding::new("down", NextSlide, Some(STEP_KEYS)),
        KeyBinding::new("space", NextSlide, Some(ADVANCE_KEY)),
        KeyBinding::new("left", PrevSlide, Some(STEP_KEYS)),
        KeyBinding::new("up", PrevSlide, Some(STEP_KEYS)),
        KeyBinding::new("home", FirstSlide, Some(STEP_KEYS)),
        KeyBinding::new("end", LastSlide, Some(STEP_KEYS)),
        KeyBinding::new("escape", ToggleClear, Some(SLIDE_KEYS)),
        KeyBinding::new(".", ToggleBlack, Some(COVER_KEYS)),
        KeyBinding::new("l", controls::ToggleLogo, Some(COVER_KEYS)),
        // The way out of any trouble: in every field, dialog and window of the app.
        binding("secondary-shift-b", ToggleBlack, None, cx),
        KeyBinding::new("down", SelectNext, Some(ROWS)),
        KeyBinding::new("up", SelectPrev, Some(ROWS)),
        KeyBinding::new("enter", ShowSelected, Some(SLIDE_ROWS)),
        KeyBinding::new("escape", Escape, Some("Editor && !Input && !PopupMenu")),
        // Clickers send PageUp/PageDown: with no context they win over every field, dialog and window of the app.
        KeyBinding::new("pagedown", NextSlide, None),
        KeyBinding::new("pageup", PrevSlide, None),
        binding("secondary-shift-o", ToggleOutput, Some("Operator"), cx),
        binding("secondary-shift-m", ToggleStage, Some("Operator"), cx),
        binding("secondary-shift-t", ToggleSermonTimer, Some("Operator"), cx),
        binding("secondary-shift-p", ToggleVideo, Some("Operator"), cx),
        binding("secondary-n", NewSong, Some("Operator"), cx),
        binding("secondary-s", SaveSong, Some("Operator"), cx),
        binding("secondary-f", FindFocus, Some("Operator"), cx),
        binding("secondary-,", OpenSettings, Some("Operator"), cx),
        binding("secondary-1", ShowSongs, Some("Operator"), cx),
        binding("secondary-2", ShowBible, Some("Operator"), cx),
        binding("secondary-3", ShowService, Some("Operator"), cx),
        // Where there is no Listen tab its number is the next one's. The other tab's key is `listener::bind_keys`'s.
        if crate::platform::SPEECH {
            binding("secondary-5", ShowMedia, Some("Operator"), cx)
        } else {
            binding("secondary-4", ShowMedia, Some("Operator"), cx)
        },
        KeyBinding::new("]", NextItem, Some(NOT_TYPING)),
        KeyBinding::new("[", PrevItem, Some(NOT_TYPING)),
        // Brackets need AltGr or Option on many keyboards. In a field these move the cursor.
        binding("secondary-right", NextItem, Some(NOT_TYPING), cx),
        binding("secondary-left", PrevItem, Some(NOT_TYPING), cx),
        KeyBinding::new("alt-up", MoveItemUp, Some(NOT_TYPING)),
        KeyBinding::new("alt-down", MoveItemDown, Some(NOT_TYPING)),
        // Service tab only: elsewhere they pass the key on.
        KeyBinding::new("enter", LoadItem, Some(PRESS_KEYS)),
        KeyBinding::new("backspace", RemoveItem, Some(NOT_TYPING)),
        KeyBinding::new("delete", RemoveItem, Some(NOT_TYPING)),
        // A field has its own undo.
        binding("secondary-z", PutBackItem, Some(NOT_TYPING), cx),
        // In `Operator`, so it opens while a field has focus.
        binding("secondary-k", palette::TogglePalette, Some("Operator"), cx),
        binding("secondary-/", shortcuts::ShowShortcuts, Some("Operator"), cx),
        // The key beside Ctrl on a keyboard for Windows. The kit binds only Shift+F10.
        KeyBinding::new("menu", ShowContextMenu, None),
    ]);
    controls::bind_keys(cx);
    frame::bind_keys(cx);
    print::bind_keys(cx);
    output_layers::bind_keys(cx);
    listener::bind_keys(cx);
    crate::look::dialog::bind_keys(cx);
}

/// Tabular digits: a readout doesn't jitter as its numbers change.
static TABULAR: std::sync::LazyLock<FontFeatures> = std::sync::LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

#[derive(Clone, PartialEq)]
struct SlideItem {
    label: SharedString,
    text: SharedString,
    caption: SharedString,
    verses: Option<Range<usize>>,
    /// The slide with its chords, for the stage's Chords layout; empty = no chords, use `text`.
    chords: SharedString,
}

/// The slide a service item starts with, its section label, and those after it, as many as may be in view once it loads.
type ItemStart = (Live, SharedString, Rc<[Live]>);
/// A following service item's id, the item and where it reopens, and how it starts.
type NextSlideCache = Option<((i64, Item, Option<usize>), Option<ItemStart>)>;

pub struct Operator {
    db: Rc<Db>,
    prefs: Entity<Prefs>,
    focus: FocusHandle,
    library_focus: FocusHandle,
    /// The service list's and the slides', which only Tab reaches.
    service_focus: FocusHandle,
    slides_focus: FocusHandle,
    /// What Tab brought the focus to last, until the mouse is used.
    tabbed: Option<WeakFocusHandle>,
    /// When Esc last closed something.
    esc_spent: Option<Instant>,
    library_drawn: Rc<Cell<Pixels>>,
    /// What was under the library's lists when it drew last: the audio player, the file being added.
    foot_shown: (bool, bool),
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
    /// The text the last search found nothing for.
    found_nothing: Option<SharedString>,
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
    /// The loaded item was gone back to with Previous, so Next is the way back (`went_back`).
    came_back: bool,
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
    clock: SharedString,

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
    slide_pane: slides::Slides,
    /// Where the center pane left room for the slides, if it shows them.
    slides_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    thumbnails: bool,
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
    decks: decks::Decks,
    row_menu: row_menu::RowMenu,
    /// The slide a right click is on, for the slide list's one menu.
    menu_slide: Option<usize>,
    /// The library and centre panes' sizes, which the centre header reads to fit its buttons.
    pane_sizes: Entity<ResizableState>,
    /// The library pane's width as the operator dragged it, and as `fit_library` asked for it last.
    library_dragged: Option<Pixels>,
    library_asked: Option<Pixels>,
    window_buttons: Point<Pixels>,
    tab_focus: [FocusHandle; 5],
    clear_focus: FocusHandle,
    output_focus: FocusHandle,
    panes: Panes,
    /// `output_aspect`, until the displays or the prefs change.
    aspect: Cell<Option<f32>>,
    /// What was live when the preview last drew, and the wait for it to be up on every output (`look_ahead`).
    preview_live: Option<Live>,
    coming_in: Option<Task<()>>,
    /// The slides the preview laid out last, by text and theme: their lines and glyphs need no laying out ahead.
    preview_drew: VecDeque<(SharedString, Arc<Theme>)>,
    /// The preview's next draw is the one that lays out `ahead`.
    looks_ahead: bool,
    preview_scroll: ScrollHandle,
    timers_scroll: ScrollHandle,
    /// When *Unlock* in the place of Next was pressed.
    unlocked: Option<Instant>,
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
        let black = Self::from_outside(window, cx, |this, _, cx| this.toggle_black(cx));
        App::on_action(cx, move |_: &ToggleBlack, cx| cx.defer(black.clone()));
        Self::hear_menu_bar(window, cx);
        Self::watch_keys(cx);
        // Quit (⌘Q, the menu) from any window, instead of `main`'s plain one, which runs after it unless stopped.
        let quit = Self::from_outside(window, cx, Self::ask_quit);
        App::on_action(cx, move |_: &crate::Quit, cx| {
            cx.stop_propagation();
            cx.defer(quit.clone())
        });
        // The window's close button: it never closes by itself, `ask_quit` quits.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| this.update(cx, |this, cx| this.ask_quit(window, cx)).is_err());
        let song_search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search songs")));
        cx.subscribe_in(&song_search, window, Self::on_song_search).detach();
        let reference = cx.new(|cx| InputState::new(window, cx).placeholder(t!("John 3:16 or words")));
        cx.subscribe_in(&reference, window, Self::on_reference).detach();
        let service_name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Service name")));
        cx.subscribe_in(&service_name, window, Self::on_service_name).detach();
        // Placeholders are made once: made again in the new language. The rest is drawn with `t!` each time.
        cx.observe_global_in::<crate::i18n::Language>(window, |this, window, cx| {
            this.song_search.update(cx, |s, cx| s.set_placeholder(t!("Search songs"), window, cx));
            this.reference.update(cx, |s, cx| s.set_placeholder(t!("John 3:16 or words"), window, cx));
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
            // First: a launch must not be taken while a presentation is being stopped.
            crate::quit(cx);
            this.leave_decks();
        })
        .detach();
        cx.on_app_quit(|this, cx| {
            this.record_song_uses(cx);
            this.save_place();
            this.leave_decks();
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
        let stage_controls = stage::StageControls::new(setting("stage_layout"), setting("stage_look"), setting("stage_language"), setting("stage_sermon_minutes"));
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
            slides: pane(PaneKind::Slides),
            preview: pane(PaneKind::Preview),
            timers: pane(PaneKind::Timers),
            palette: pane(PaneKind::Palette),
        };

        let mut this = Self {
            db,
            prefs,
            focus,
            library_focus: cx.focus_handle(),
            service_focus: cx.focus_handle().tab_stop(true),
            slides_focus: cx.focus_handle().tab_stop(true),
            tabbed: None,
            esc_spent: None,
            library_drawn: Rc::default(),
            foot_shown: (false, false),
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
            found_nothing: None,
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
            came_back: false,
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
            clock: stage::time_of_day(crate::platform::now()).into(),
            item_title: "".into(),
            item_subtitle: "".into(),
            slides: vec![],
            group: Arc::default(),
            footer: "".into(),
            theme: Arc::default(),
            live_ix: None,
            cue: None,
            cleared: false,
            slide_pane: Default::default(),
            slides_at: Default::default(),
            thumbnails,
            scroll_target: None,
            palette: None,
            over: None,
            quit_asked: Rc::default(),
            output_locked: false,
            practice: None,
            message_hide: None,
            listener: Default::default(),
            bin: media::Bin::new(window, cx),
            decks: Default::default(),
            row_menu: row_menu::RowMenu::new(cx),
            menu_slide: None,
            pane_sizes: cx.new(|_| ResizableState::default()),
            library_dragged: None,
            library_asked: None,
            window_buttons: WINDOW_BUTTONS,
            tab_focus: std::array::from_fn(|_| cx.focus_handle()),
            clear_focus: cx.focus_handle(),
            output_focus: cx.focus_handle(),
            panes,
            aspect: Cell::default(),
            preview_live: None,
            coming_in: None,
            preview_drew: VecDeque::new(),
            looks_ahead: false,
            preview_scroll: ScrollHandle::new(),
            timers_scroll: ScrollHandle::new(),
            unlocked: None,
            slides_built_with: Default::default(),
            reader: Default::default(),
            qa_slow_search: Default::default(),
            qa_check: None,
            passages: None,
            intel_notice: None,
        };
        this.clear_decks();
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
        Self::start_clock(cx);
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
        cx.subscribe(&this.pane_sizes, |this, sizes, _: &ResizablePanelEvent, cx| {
            let width = sizes.read(cx).sizes().first().copied();
            if this.library_asked.zip(width).is_some_and(|(asked, width)| (asked - width).abs() > px(1.)) {
                (this.library_dragged, this.library_asked) = (width, width);
            }
        })
        .detach();
        cx.defer_in(window, Self::sync_stage);
        cx.defer_in(window, |this, window, cx| this.sync_remote(window, cx));
        cx.observe_global_in::<crate::library::MediaAdded>(window, |this, window, cx| this.reload_media(window, cx)).detach();
        // The connect dialog's count of screens.
        cx.observe_global::<crate::remote::Status>(|_, cx| cx.notify()).detach();
        // The text size is the theme's: every row may have another height, and a virtual list keeps the heights it
        // measured, so each one is measured again here.
        cx.observe_global::<UiTheme>(|this, cx| {
            this.measure_song_rows(cx);
            for rows in [&this.service_rows, &this.hit_rows] {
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
                Notice::error(crate::diag::plain_error(&e, None)).show(window, cx)
            })
            .ok()
    }

    /// Quits; asks first while an output is open (its display would show the desktop), then about an edit that isn't
    /// saved.
    fn ask_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let output = self.output_open(cx);
        if !output && self.draft(cx).is_none() {
            return crate::quit(cx);
        }
        // Asked from Settings, perhaps in front of this window.
        if !crate::qa::behind() {
            window.activate_window();
        }
        if self.quit_asked.get() && window.has_active_dialog(cx) {
            return;
        }
        if !output {
            return self.unless_unsaved(window, cx, |_, _, cx| crate::quit(cx));
        }
        self.quit_asked.set(true);
        let closes = t!("The output closes and its screen shows what is behind it.");
        let (asked, this) = (self.quit_asked.clone(), cx.entity().downgrade());
        let question =
            Question::new(t!("Quit while the output is on?"), closes, t!("Quit and close the output")).on_leave(move |_, _| asked.set(false));
        ask_final(question, window, cx, move |window, cx| {
            _ = this.update(cx, |this, cx| {
                this.quit_asked.set(false);
                this.unless_unsaved(window, cx, |_, _, cx| crate::quit(cx));
            });
        });
    }

    fn reset_position(&mut self) {
        self.live_ix = None;
        self.cue = None;
        self.loaded_item = None;
        self.came_back = false;
        self.scroll_target = None;
        self.slide_pane.start_at_top();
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
            self.slide_pane.changed();
        }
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
        if let Some(slide) = &slide {
            self.bin.up = slide.media.clone();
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
            whole_words: false,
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
        self.places.take_offer_down(cx);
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
        // what changed of it. Of the rest, the toolbar shows Clear, once there is something to clear, and the logo, the library which song or service item
        // is live and whether its words are cleared. A media item's audio and slide show are in more places: all of it then.
        if !self.bin.slides.is_empty() {
            return cx.notify();
        }
        let panes = &self.panes;
        let toolbar = was.3 || (was.0, was.1) != (self.cleared, self.over.is_some());
        let library = was.2 != self.live_item || was.0 || was.3;
        // Its header has a button only while the countdown hasn't started.
        let center = countdown.is_some();
        self.redraw(
            [
                Some(&panes.slides),
                center.then_some(&panes.center),
                toolbar.then_some(&panes.toolbar),
                library.then_some(&panes.library),
            ],
            cx,
        );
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
        let went_back = self.went_back();
        let at_edge = if delta > 0 { !went_back && self.at_item_end() } else { self.at_item_start() };
        let beside = at_edge.then(|| self.item_at(delta)).flatten();
        let way_back = self.places.on_air.is_some().then_some(if went_back { 1 } else { -1 });
        match step_target(delta, self.cue, self.live_ix, self.slide_due(), beside, way_back) {
            Step::Item(ix) if delta < 0 => self.load_at_end(ix, window, cx),
            Step::Item(ix) => self.load_behind_editor(ix, window, cx),
            Step::Back => self.back_on_air(cx),
            Step::Show(ix) => {
                // Nowhere further to go.
                self.show_unless_up(ix.min(self.slides.len().saturating_sub(1)), cx);
            }
        }
    }

    /// The slide on screen stays, so a video in it plays on.
    fn show_unless_up(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.is_up(ix) {
            self.show(ix, cx);
        }
    }

    /// Slide `ix` is on screen as it is now: showing it would change nothing.
    fn is_up(&self, ix: usize) -> bool {
        let up = self.live_ix == Some(ix) && self.cue.is_none() && !self.cleared && !self.live_waits;
        up && self.over.is_none() && !self.audio_over(ix)
    }

    /// Next and Previous show the live slide first: it is cleared, or a new one in its place.
    pub(super) fn slide_due(&self) -> bool {
        self.cleared || self.past_the_end()
    }

    /// The loaded item was gone back to and hasn't shown anything: Previous shows its last slide, and Next returns to
    /// the item on air.
    fn went_back(&self) -> bool {
        self.came_back && self.live_ix.is_none() && self.places.on_air.is_some()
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

    fn next_target(&self) -> Next {
        next_target(self.cue, self.live_ix, self.slide_due(), self.at_item_end(), self.item_at(1))
    }

    /// Whether Next would do something: load an item, or show a slide that isn't up already (`step`).
    fn next_does(&self) -> bool {
        match (self.next_target(), self.slides.len().checked_sub(1)) {
            (Next::Item(_), _) => true,
            (Next::Slide(ix), Some(last)) => ix <= last || self.over.is_some() || self.live_waits || self.audio_over(last),
            (Next::Slide(_), None) => false,
        }
    }

    /// The loaded item's slide with the NEXT tag, or READY (`went_back`).
    fn tagged_next(&self) -> Option<usize> {
        match self.next_target() {
            Next::Slide(ix) if ix < self.slides.len() => Some(ix),
            _ => None,
        }
    }

    fn next_slide(&self, cx: &App) -> Option<(Live, SharedString)> {
        match self.next_target() {
            Next::Slide(ix) => self.slide_live(ix).zip(self.slides.get(ix).map(|s| s.label.clone())),
            Next::Item(ix) => self.next_first_slide(ix, cx).map(|(slide, label, _)| (slide, label)),
        }
    }

    fn next(&mut self, _: &NextSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu.in_library = false;
        self.step(1, window, cx);
    }

    fn prev(&mut self, _: &PrevSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu.in_library = false;
        self.step(-1, window, cx);
    }

    fn first(&mut self, _: &FirstSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu.in_library = false;
        if !self.locked_out(window, cx) {
            self.show(0, cx);
        }
    }

    fn last(&mut self, _: &LastSlide, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu.in_library = false;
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
            _ if beneath.is_none() && !self.can_clear(cx) => {}
            _ => {
                self.cleared = self.stays_cleared();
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

    /// Whether a slide is on air whose words Clear can take away and show again.
    pub(super) fn comes_back(&self) -> bool {
        self.live_ix.is_some() || self.places.on_air.is_some()
    }

    /// Whether the words are cleared once they are taken away: they come back, if only with the song deleted under them.
    pub(super) fn stays_cleared(&self) -> bool {
        self.comes_back() || self.places.song_deleted()
    }

    /// Whether Clear does something: there are words to take away, or to bring back.
    pub(super) fn can_clear(&self, cx: &App) -> bool {
        self.over.is_some() || self.comes_back() || self.live.read(cx).shows_something()
    }

    /// The one answer to whether the audience sees the slide that went up last.
    fn seen(&self, cx: &mut App) -> Tally {
        let shown = self.output_open(cx) || self.phones_see(cx);
        Tally::seen(self.practice.is_some(), shown, self.live.read(cx).black, self.over.as_ref(), self.cleared)
    }

    /// The audience sees a slide now, not something that stands in for it.
    fn words_up(&self, cx: &mut App) -> bool {
        self.seen(cx) == Tally::Live && self.live.read(cx).shows_something()
    }

    /// People's phones get the words while the outputs are hidden too.
    fn phones_see(&self, cx: &App) -> bool {
        let prefs = self.prefs.read(cx);
        prefs.remote && prefs.remote_words && prefs.remote_words_hidden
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
        let ours = [&self.focus, &self.service_focus, &self.slides_focus].iter().any(|focus| focus.is_focused(window));
        // Shift is allowed: "+" is shift-= on most layouts.
        if !ours || m.control || m.alt || m.platform || m.function {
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
            "r" => return self.go_back(window, cx),
            k => match k.parse::<u32>() {
                Ok(n) if n > 0 => (SectionKind::Verse, Some(n)),
                _ => return,
            },
        };
        if let Some(ix) = self.find_section(target)
            && !self.locked_out(window, cx)
        {
            self.row_menu.in_library = false;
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

    fn render_output_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
            None if window_first => (t!("Window").into(), t!("Window (for OBS or recording)").into_owned()),
            None => (t!("No display").into(), t!("No display").into_owned()),
        };
        let entity = cx.entity().downgrade();
        button
            .accessibility_label(format!("{}, {target_label}", t!("Where the output shows")))
            .tooltip(format!(
                "{target_full}\n{}{}",
                t!("Where the first output shows. More outputs and looks: Settings → Outputs"),
                match by_hand {
                    true => format!(
                        "\n{}",
                        t!("Your system opens the output as a window: drag it onto this display and click Fill screen.")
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
                let menu = pick(menu, t!("Window (for OBS or recording)").into_owned(), window_first, outputs::Target::Window);
                type Act = fn(&mut Operator, &mut Window, &mut Context<Operator>);
                let item = |label: Cow<'static, str>, act: Act| {
                    let entity = entity.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| act(this, window, cx));
                    })
                };
                let (words_up, practising) =
                    entity.update(cx, |this, cx| (this.words_up(cx), this.practice.is_some())).unwrap_or_default();
                let practice = if practising { t!("End practice") } else { t!("Practice") };
                menu.separator()
                    .item(item(t!("Show a number on each screen"), Self::identify_displays))
                    // One press of it would take the words the audience is reading off the screen.
                    .item(item(t!("Show test pattern"), Self::show_test_pattern).disabled(words_up))
                    .separator()
                    .item(item(practice, Self::toggle_practice))
                    .separator()
                    .item(item(t!("Screen settings…"), |_, _, cx| settings::open(Section::Outputs, cx)))
            })
    }

    fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::library(None);
        let small = Frame::of(window).pill < 44.;
        let foot = (self.bin.has_audio(), self.decks.adding());
        if std::mem::replace(&mut self.foot_shown, foot) != foot {
            self.keep_row_in_view(cx);
        }
        let body = match self.tab {
            0 => self.render_songs(cx).into_any_element(),
            1 => self.render_bible(cx).into_any_element(),
            listener::TAB => self.render_listener(window, cx).into_any_element(),
            media::TAB => self.render_media(cx).into_any_element(),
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
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.row_menu.in_library = false;
                this.rest_focus(window, cx);
            }))
            .when(self.editing(), |d| d.track_focus(&self.library_focus).key_context("Aside"))
            .child(measure)
            .child(body)
            .children(self.render_adding(cx))
            .children(self.render_audio(window, cx))
    }

    /// Notes what Tab reached, and each Esc that is not the slides': it closes a dialog, a menu or a search.
    fn watch_keys(cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let slides = KeyBindingContextPredicate::parse(SLIDE_KEYS).unwrap();
        cx.intercept_keystrokes(move |event, window, cx| match event.keystroke.key.as_str() {
            "tab" => {
                let this = this.clone();
                window.defer(cx, move |window, cx| {
                    let focus = window.focused(cx).map(|focus| focus.downgrade());
                    _ = this.update(cx, |this, _| this.tabbed = focus);
                });
            }
            "escape" if !event.keystroke.modifiers.modified() && slides.depth_of(&event.context_stack).is_none() => {
                _ = this.update(cx, |this, _| this.esc_spent = Some(Instant::now()));
            }
            _ => {}
        })
        .detach();
    }

    /// A button reached with Tab has the focus: Space and Enter press it, instead of what they do in the service.
    fn pressing(&self, window: &Window) -> bool {
        let tabbed = self.tabbed.as_ref().and_then(WeakFocusHandle::upgrade);
        tabbed.is_some_and(|focus| focus.is_focused(window) && focus != self.service_focus && focus != self.slides_focus)
    }

    fn searching(&self, window: &Window, cx: &App) -> bool {
        [&self.song_search, &self.reference, &self.bin.search].iter().any(|field| field.focus_handle(cx).is_focused(window))
    }

    fn set_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.row_menu.leave();
        self.row_menu.in_library = true;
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

    /// The library pane keeps the width it was dragged to, else the one for this window, in every window that leaves the
    /// slides their room.
    fn fit_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Pixels {
        let frame = Frame::of(window);
        let most = window.viewport_size().width - px(2. * frame.margin + frame.right_w + CENTER_LEAST);
        let least = library_min_w(cx);
        let width = self.library_dragged.unwrap_or(px(PANES_GAP) + scaled_px(frame.library_w(window), cx)).min(most).max(least);
        let first = self.library_asked.is_none();
        if self.library_asked != Some(width) && !self.pane_sizes.read(cx).is_resizing() {
            self.library_asked = Some(width);
            if !first {
                let sizes = self.pane_sizes.clone();
                window.defer(cx, move |window, cx| sizes.update(cx, |sizes, cx| sizes.resize_panel(0, width, window, cx)));
            }
        }
        width
    }

    fn center_w(&self, window: &Window, cx: &App) -> Pixels {
        let frame = Frame::of(window);
        window.viewport_size().width - self.library_w(cx) - px(2. * frame.margin + frame.right_w + PANES_GAP + center_right(frame) + 1.)
    }

    fn render_center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.slides_at.set(None);
        if self.editing() {
            let editor = match self.editor {
                Some(_) => self.render_editor(window, cx).into_any_element(),
                None => self.render_item_editor(window, cx).into_any_element(),
            };
            return div()
                .size_full()
                .track_focus(&self.editor_focus)
                .key_context("Editor")
                // Esc is Cancel: from a field, which passes it on, and from anything else in the editor.
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                    if !this.editor_focus.contains_focused(window, cx) {
                        this.rest_focus(window, cx);
                    }
                }))
                .on_any_mouse_down(|_, window, _| window.prevent_default())
                .pr(px(if Frame::of(window).small() { 10. } else { 0. }))
                .child(editor)
                .into_any_element();
        }

        // A song, passage or media from its tab, or an item that isn't in the open service (any more).
        let addable = self.ix_of(self.loaded_item).is_none()
            && (self.song.is_some() || self.chapter.is_some() || self.media_loaded());
        let edit_item = self.loaded_item.filter(|&id| self.custom.is_some() && !self.media_loaded() && self.of_service(id));
        let frame = Frame::of(window);
        let small = frame.small();
        // A button that has its word is its paddings, icon, the space between and the word; else a circle. The words go
        // one by one, *Edit* first, before the name is cut short.
        let k = f32::from(scaled_px(1., cx));
        let pane = f32::from(self.center_w(window, cx));
        let button = |text: &str| 56. * k + typed_width(text, Type::Name, window, cx);
        let media_words = [t!("Fit"), t!("Fill"), t!("Every %{seconds} s", seconds = 10)];
        let round = parts::LARGE * k;
        let edits = self.song.is_some() || edit_item.is_some();
        let icons = [
            (self.chapter.is_some(), 2. * round + HEADER_GAP),
            (true, 2. * parts::NORMAL * k + 2. * parts::PILL_PAD + 2.),
            (matches!(self.custom, Some(Item::Countdown { until: None, .. })), round),
        ];
        let labels = [
            (self.media_loaded(), media_words.iter().map(|w| button(w)).fold(0., f32::max)),
            (!self.media_loaded(), button(&self.theme.name)),
            (addable, button(&t!("Add to service"))),
            (edits, button(&t!("Edit"))),
        ];
        let width = |shown: &[(bool, f32)]| shown.iter().filter(|b| b.0).map(|b| b.1 + HEADER_GAP).sum::<f32>();
        let position =
            self.loaded_item.and_then(|id| self.item_number(id)).map(|(n, of)| t!("Item %{n} of %{count}", n = n, count = of));
        let subtitle: SharedString = match position {
            Some(p) if self.item_subtitle.is_empty() => p.into(),
            Some(p) => format!("{} · {p}", self.item_subtitle).into(),
            None => self.item_subtitle.clone(),
        };
        // Over two lines, broken between words.
        let under = 0.6 * typed_width(&subtitle, Type::Body, window, cx);
        let title = typed_width(&self.item_title, Type::Large, window, cx).max(under);
        let room = pane - 48. - title.min(360. * k) - width(&icons);
        let words = (0..=labels.len()).rev().find(|&words| {
            !small && width(&labels[..words]) + width(&labels[words..].iter().map(|b| (b.0, round)).collect::<Vec<_>>()) <= room
        });
        let has_word = |ix: usize| words.is_some_and(|words| ix < words);
        crate::qa::slide_header(words == Some(labels.len()));
        let style = |id: &'static str, icon: IconName, word: Option<SharedString>| header_button(id, icon, word, small);
        let media_options = self.render_media_options(|id, icon, word| style(id, icon, word.filter(|_| has_word(0))), cx);
        let theme_menu = media_options.is_none().then(|| {
            self.render_theme_menu(style("theme", IconName::Palette, has_word(1).then(|| self.theme.name.clone().into())), has_word(1), cx)
        });
        let views = [("list", IconName::List, t!("List"), false), ("grid", IconName::LayoutGrid, t!("Thumbnails"), true)];
        // At the smallest size only the one not shown.
        let views = views.into_iter().filter(|view| !small || view.3 != self.thumbnails).map(|(id, icon, name, grid)| {
            let on = grid == self.thumbnails;
            header_button(id, icon, None, true)
                .when(!small, |b| parts::round(b, true).toggled(on))
                .when(on, |b| b.bg(crate::look::palette(cx).selection))
                .accessibility_label(name.clone())
                .tooltip(name)
                .on_click(cx.listener(move |this, _, window, cx| this.set_thumbnails(grid, window, cx)))
        }).collect::<Vec<_>>();
        let view_toggle = h_flex().flex_none().map(|d| match small {
            true => d.children(views),
            false => d.child(parts::pill_group("slide-view", scaled(parts::LARGE).to_pixels(window.rem_size()), cx).gap_1().children(views)),
        });
        let header = (!self.item_title.is_empty()).then(|| {
            let buttons = h_flex()
                .flex_none()
                .gap(px(if small { 4. } else { HEADER_GAP }))
                .when(self.chapter.is_some(), |d| {
                    let step = [
                        ("prev-ch", IconName::ChevronLeft, t!("Previous chapter"), -1),
                        ("next-ch", IconName::ChevronRight, t!("Next chapter"), 1),
                    ];
                    d.children(step.map(|(id, icon, name, by)| {
                        style(id, icon, None)
                            .accessibility_label(name.clone())
                            .tooltip(name)
                            .on_click(cx.listener(move |this, _, window, cx| this.step_chapter(by, window, cx)))
                    }))
                })
                .when(addable, |d| {
                    d.child(
                        style("add-to-service", IconName::ListPlus, has_word(2).then(|| t!("Add to service").into()))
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
                        style("edit", IconName::Pencil, has_word(3).then(|| t!("Edit").into()))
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
                        style("edit-item", IconName::Pencil, has_word(3).then(|| t!("Edit").into()))
                            .accessibility_label(what.clone())
                            .tooltip(what)
                            .on_click(cx.listener(move |this, _, window, cx| this.edit_entry(id, window, cx))),
                    )
                })
                .when(matches!(self.custom, Some(Item::Countdown { until: None, .. })), |d| {
                    d.child(
                        style("restart-countdown", IconName::TimerReset, None)
                            .accessibility_label(t!("Restart the countdown"))
                            .tooltip(t!("Restart the countdown"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.locked_out(window, cx) {
                                    this.restart_countdown(cx);
                                }
                            })),
                    )
                });
            // The whole title on hover, only once it is cut off (measured while painting).
            let (cut, title) = (Rc::new(Cell::new(false)), self.item_title.clone());
            let tip = {
                let (cut, title) = (cut.clone(), title.clone());
                move |window: &mut Window, cx: &mut App| match cut.get() {
                    true => Tooltip::new(title.clone()).build(window, cx),
                    false => cx.new(|_| EmptyView).into(),
                }
            };
            let title = div()
                .id("item-title")
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(title.clone())
                .relative()
                .truncate()
                .child(title.clone())
                .child(service::cut_off(title, cut))
                .tooltip(tip);
            h_flex()
                .flex_none()
                .gap(px(HEADER_GAP))
                .map(|d| if small { d.px(px(16.)).pt_1().pb_2() } else { d.px(px(24.)).pt_2().pb_3() })
                .child(parts::title(title, Some(subtitle).filter(|s| !s.is_empty()), small, cx))
                .child(match small {
                    true => parts::pill_group("slide-tools", px(36.), cx).child(buttons).into_any_element(),
                    false => buttons.into_any_element(),
                })
        });

        let search_empty = self.song_search.read(cx).value().is_empty();
        let body = if self.slides.is_empty() && self.loaded_item.is_some() {
            empty_state(IconName::CircleAlert, t!("Unavailable"), t!("Press ] for the next item, or remove this one."), cx)
                .flex_1()
                .justify_center()
                .into_any_element()
        } else if self.slides.is_empty() && self.songs.is_empty() && self.bibles.is_empty() && search_empty {
            let body = t!("Import the songs and the Bible you have, or write a new song. You can also drop their files on this window.");
            let action = |id: &'static str, icon, label| parts::pill(Button::new(id), true).icon(icon).label(label);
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
                            action("welcome-songs", IconName::FileUp, t!("Import songs…"))
                                .primary()
                                .on_click(|_, window, cx| settings::import_songs(window, cx)),
                        )
                        .child(
                            action("welcome-bible", IconName::BookOpen, t!("Import Bible…"))
                                .on_click(cx.listener(|this, _, window, cx| this.import_bible(window, cx))),
                        )
                        .child(
                            action("welcome-new-song", IconName::Plus, t!("New song"))
                                .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                        ),
                )
                .into_any_element()
        } else if self.slides.is_empty() {
            let planned = self.service.iter().any(|e| e.available && e.item.is_presentable());
            let load = match planned {
                true => t!("Press Next for the first item, or double-click any item in the Service tab."),
                false => t!("Pick a song, or look up a Bible passage."),
            };
            let output = (self.practice.is_none() && !self.output_in_use(cx))
                .then(|| t!("Press %{keys} to show the output on the projector.", keys = key_label("secondary-shift-o")));
            let steps = [Some(load), Some(t!("Press → to show its first slide.")), output].into_iter().flatten();
            let muted = crate::look::secondary(false, cx);
            empty_state(IconName::Presentation, t!("Nothing loaded"), t!("To put something on the screen:"), cx)
                .flex_1()
                .justify_center()
                .child(v_flex().w_full().max_w(scaled(340.)).gap_1().typed(Type::Body).text_left().text_color(muted).children(
                    steps.enumerate().map(|(ix, step)| {
                        let number = div().flex_none().w_4().child(format!("{}.", ix + 1));
                        h_flex().items_start().gap_1().child(number).child(div().flex_1().min_w_0().child(step))
                    }),
                ))
                .into_any_element()
        } else {
            let at = self.slides_at.clone();
            canvas(move |bounds, _, _| at.set(Some(bounds)), |_, _, _, _| {}).flex_1().min_h_0().into_any_element()
        };

        let searching = self.searching(window, cx);
        let hints: &[(&str, &str)] = if searching {
            &[("Esc", tk!("back to the slides"))]
        } else if self.chapter.is_some() {
            &[("→", tk!("next")), ("←", tk!("previous")), ("Esc", tk!("clear")), (".", tk!("black")), ("- +", tk!("add verse before / after"))]
        } else if self.custom.is_some() {
            &[("→", tk!("next")), ("←", tk!("previous")), ("Esc", tk!("clear")), (".", tk!("black"))]
        } else {
            &[
                ("→", tk!("next")),
                ("←", tk!("previous")),
                ("Esc", tk!("clear")),
                (".", tk!("black")),
                ("C", tk!("chorus")),
                ("1–9", tk!("verse")),
            ]
        };
        let item_hints: &[(&str, &str)] = if self.loaded_item.is_some() && !searching { &[("[ ]", tk!("item"))] } else { &[] };
        v_flex()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.row_menu.in_library = false))
            .children(header)
            .children(self.loaded_note().map(|note| {
                div()
                    .flex_none()
                    .px(px(if small { 16. } else { 24. }))
                    .pb_2()
                    .child(service::note_line("item-note", note, cx))
            }))
            .child(body)
            // The hints do nothing until something is loaded. They wrap onto a second line that is cut off, so
            // a narrow pane drops whole hints from the end.
            .when(!self.slides.is_empty() && !small, |d| {
                let hints = hints.iter().chain(item_hints).map(|&(key, what)| frame::key_hint(key, t!(what), cx));
                d.child(
                    div().flex_none().px(px(24.)).pt_3().pb_2()
                        .child(h_flex().flex_wrap().h(scaled(parts::KEY_CAP)).overflow_hidden().gap_x_5().children(hints)),
                )
            })
            .into_any_element()
    }

    /// The cue moves among the slides, a row at a time; nothing goes up.
    fn move_cue(&mut self, rows: isize, cx: &mut Context<Self>) {
        let Some(last) = self.slides.len().checked_sub(1) else { return };
        let by = rows * self.slide_pane.columns() as isize;
        let to = self.cue.or(self.live_ix).map_or(0, |ix| ix.saturating_add_signed(by).min(last));
        self.cue = (self.live_ix != Some(to)).then_some(to);
        // A slide picked by hand is what Next shows.
        self.came_back = false;
        self.scroll_target = Some(to);
        cx.notify();
    }

    fn render_theme_menu(&self, button: Button, word: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
        button
            .accessibility_label(format!("{}, {}", t!("Theme"), self.theme.name))
            .tooltip(if word { tooltip.into_owned() } else { format!("{}\n{tooltip}", self.theme.name) })
            .dropdown_menu(move |menu, _, _| {
                let item = |menu: PopupMenu, label: SharedString, id: Option<i64>| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).checked(current == id).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_theme(id, window, cx));
                    }))
                };
                let menu = match song_choice {
                    Some(_) => item(menu, t!("Song default: %{theme}", theme = default_name).into(), None).separator(),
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

    /// Not asked of a passage: the operator doesn't write it, and the list would measure all of a long psalm as it loads.
    fn too_small(&self, ix: usize, window: &Window, cx: &App) -> bool {
        self.slide_live(ix).is_some_and(|slide| self.is_small(slide, window, cx))
    }

    fn is_small(&self, slide: Live, window: &Window, cx: &App) -> bool {
        if slide.prose {
            return false;
        }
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
        self.look_ahead_in(self.longest_transition(live, cx) + BEAT, cx);
    }

    fn look_ahead_in(&mut self, length: Duration, cx: &mut Context<Self>) {
        self.coming_in = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(length).await;
            _ = this.update(cx, |this, cx| this.look_ahead(cx));
        }));
    }

    /// Once the slide just shown is up: the outputs lay out what Go shows next (`output::cue`), and the preview draws
    /// `ahead`. Not sooner: a frame of either within a transition makes the transition's own frames late, and one in the
    /// key's own draw makes the key slower.
    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        self.coming_in = None;
        let next = self.next_slide(cx).map(|(next, _)| next);
        self.cue_outputs(next.as_ref(), cx);
        self.looks_ahead = !self.ahead(cx).is_empty();
        if self.looks_ahead {
            self.panes.preview.update(cx, |_, cx| cx.notify());
        }
    }

    /// The slides to come that the preview has yet to draw: the one after NEXT, and the first two of the item that loads
    /// after this one.
    fn ahead(&self, cx: &App) -> Vec<Live> {
        let after = match self.next_target() {
            Next::Slide(ix) => self.slide_live(ix + 1),
            Next::Item(_) => None,
        };
        let item = self.following_item(cx).into_iter().flat_map(|(first, _, rest)| [Some(first), rest.first().cloned()]);
        after.into_iter().chain(item.flatten()).filter(|slide| !self.preview_has_drawn(slide)).collect()
    }

    /// Not a countdown: its words are others each second.
    fn following_item(&self, cx: &App) -> Option<ItemStart> {
        let ix = self.item_at(1).filter(|&ix| !matches!(self.service[ix].item, Item::Countdown { .. }))?;
        self.next_first_slide(ix, cx)
    }

    fn preview_has_drawn(&self, slide: &Live) -> bool {
        self.preview_drew.iter().any(|(text, theme)| *text == slide.text && *theme == slide.theme)
    }

    fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.output_open(cx);
        let hint: Option<(SharedString, usize)> = match self.waits() {
            // The strip under the title bar says it.
            _ if self.practice.is_some() => None,
            Waits::Others => Some((t!("Not connected: %{names}", names = self.waiting_names(cx)).into(), 1)),
            _ if open => None,
            Waits::Projector => Some((t!("Waiting for the projector. The output comes back black when it reconnects.").into(), 2)),
            Waits::None => Some((t!("Press %{keys} to show it.", keys = key_label("secondary-shift-o")).into(), 1)),
        };
        let live = self.live.read(cx).clone();
        let video_position = self.render_video_position(&live, window, cx);
        let media_times = self.render_media_times(cx);
        let frame = Frame::of(window);
        let lines = hint.as_ref().map_or(0, |hint| hint.1) + media_times.is_some() as usize + if self.went_back() { 2 } else { 0 };
        let preview = self.preview_size(lines, video_position.is_some(), self.timers_shown(window, cx), window, cx);
        let next = self.next_slide(cx);
        let nothing_next = next.is_none();
        let (next, section) = next.unwrap_or_else(|| self.nothing_next());
        // What Go shows next (a cue, a loaded item's first slide, the next item's): its pictures are
        // decoded for the outputs now, so they go up sharp in the first frame.
        self.warm_pictures(&next, cx);
        self.wait_for_transition(&live, cx);
        let settled = self.coming_in.is_none();
        if settled {
            self.cue_outputs((!nothing_next).then_some(&next), cx);
        }
        let round = |slide: &Live, motion: Motion, window: &mut Window, cx: &mut App| {
            let corners = output::plays_video(slide, motion).then(|| crate::look::round_corners(PREVIEW_RADIUS, crate::look::palette(cx).panel, cx));
            render_rounded(slide, preview, motion, PREVIEW_RADIUS, window, cx).children(corners)
        };
        let live_slide = round(&live, Motion::Preview, window, cx);
        let next_slide = round(&next, Motion::Next, window, cx);
        // Laid out unseen once: the key that makes one NEXT, in its own frame, finds its lines shaped and its glyphs drawn.
        let ahead = if std::mem::take(&mut self.looks_ahead) && settled { self.ahead(cx) } else { vec![] };
        if !ahead.is_empty() && let Some((first, _, rest)) = self.following_item(cx) {
            // Kept by `output`, so the slide list has them when that item loads.
            for slide in [&first].into_iter().chain(rest.iter()) {
                self.is_small(slide.clone(), window, cx);
            }
        }
        for slide in [&live, &next].into_iter().chain(&ahead) {
            if !self.preview_has_drawn(slide) {
                self.preview_drew.push_back((slide.text.clone(), slide.theme.clone()));
            }
        }
        while self.preview_drew.len() > PREVIEW_DREW {
            self.preview_drew.pop_front();
        }
        if settled && !self.ahead(cx).is_empty() {
            self.look_ahead_in(BEAT, cx);
        }
        let (live_shield, next_shield) = (self.shield(cx), self.shield(cx));
        let status = self.render_status(frame.small(), cx);
        let outer_w = preview.width + px(2. * PREVIEW_LINE);
        let outlined = |el: Div, highlight: Option<Hsla>| {
            div()
                .w(outer_w)
                .h(preview.height + px(2. * PREVIEW_LINE))
                .rounded(PREVIEW_RADIUS + px(PREVIEW_LINE))
                .border(px(PREVIEW_LINE))
                .border_color(highlight.unwrap_or(transparent_black()))
                .child(el)
        };
        let palette = crate::look::palette(cx);
        let live_border = (self.seen(cx) == Tally::Live && live.shows_something()).then_some(palette.live.into());
        let overlay = if live.black {
            Some(t!("BLACK · . to restore"))
        } else if let Some(text) = self.override_text() {
            Some(text)
        } else {
            match (self.cleared, live.layers.hide_background) {
                (true, true) => Some(t!("TEXT AND BACKGROUND CLEARED")),
                (true, false) => Some(t!("WORDS HIDDEN · Esc to show")),
                (false, true) => Some(t!("BACKGROUND CLEARED")),
                (false, false) => None,
            }
        };
        // Never over words the audience is reading; the status above says it as well.
        let words_up = !live.black && self.over.is_none() && live.shows_something();
        let live_name = preview_name(
            if self.practice.is_some() { t!("PRACTICE") } else { t!("LIVE") },
            overlay.clone(),
            &live,
        );
        let (next_heading, next_tag) = if self.went_back() { (t!("Ready"), t!("READY")) } else { (t!("Next"), t!("NEXT")) };
        let next_name = preview_name(next_tag, nothing_next.then(|| t!("NOTHING NEXT")), &next);
        let small_line = |line: Div| line.pt(px(PREVIEW_GAP));
        let [above_live, above_next, under_next, above_transport] = preview_gaps(frame);
        v_flex()
            .w_full()
            .min_h_full()
            .px(px(frame.pad_x()))
            .py(px(frame.pad_y()))
            .child(div().pb(px(above_live)).child(status))
            .child(
                div()
                    .relative()
                    .w(outer_w)
                    .mx_auto()
                    .child(outlined(live_slide, live_border).id("live-preview").role(Role::Image).aria_label(live_name))
                    .when_some(overlay.filter(|_| !words_up), |d, text| d.child(over_preview(text, cx)))
                    .child(live_shield),
            )
            .children(video_position.map(|position| div().w_full().max_w(outer_w.max(px(260.))).mx_auto().pt(px(VIDEO_GAP)).child(position)))
            .children(media_times.map(|times| small_line(div()).child(times)))
            .children(hint.map(|(words, lines)| {
                small_line(div()).typed(Type::Small).text_color(palette.secondary).when(lines == 1, |d| d.truncate()).child(words)
            }))
            .child(
                h_flex()
                    .pt(px(above_next))
                    .pb(px(under_next))
                    .gap_3()
                    .child(crate::look::parts::heading(next_heading).flex_none())
                    .map(|d| match self.next_note() {
                        Some(note) => d.child(div().flex_1().min_w_0().child(service::note_line("next-note", note, cx))),
                        None => d.child(
                            div().flex_1().min_w_0().typed(Type::Body).text_right().text_color(palette.secondary).truncate()
                                .child(self.next_name(section)),
                        ),
                    }),
            )
            // Dimmed with an overlay: `.opacity()` doesn't fade a video background.
            .child(
                div()
                    .relative()
                    .w(outer_w)
                    .mx_auto()
                    .child(
                        outlined(
                            next_slide.child(div().absolute().inset_0().rounded(PREVIEW_RADIUS).bg(black().opacity(0.15))),
                            self.cue.map(|_| palette.ring.into()),
                        )
                            .id("next-preview")
                            .role(Role::Image)
                            .aria_label(next_name),
                    )
                    .children(ahead.iter().map(|a| outlined(render_text(a, preview, window), None).absolute().top_0().opacity(0.)))
                    // A bare background would read as a blank slide coming.
                    .when(nothing_next, |d| {
                        d.child(over_preview(t!("NOTHING NEXT"), cx))
                    })
                    .child(next_shield),
            )
            .when(self.went_back(), |d| {
                d.child(
                    small_line(div())
                        .typed(Type::Small)
                        .text_color(palette.secondary)
                        .child(t!("Press Previous to show this slide, or Next to go back to what's on screen.")),
                )
            })
            // At the panel's foot: the buttons pressed most stay under the pointer whatever comes and goes above.
            .child(div().flex_1())
            .child(div().pt(px(above_transport)).child(self.render_transport(window, cx)))
    }

    /// Beside *Next*: the section it is, or the item while nothing of that is on the screen.
    fn next_name(&self, section: SharedString) -> SharedString {
        match self.next_target() {
            Next::Item(ix) => self.service[ix].label.clone(),
            Next::Slide(_) if self.live_ix.is_none() => self.item_title.clone(),
            Next::Slide(_) => section,
        }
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
        let (empty, locked) = (self.slides.is_empty(), self.output_locked);
        let height = Frame::of(window).transport();
        let unlock = || {
            Button::new("unlock")
                .flex_1()
                .min_w_0()
                .h(px(height))
                .rounded(parts::FULL)
                .accessibility_label(t!("Unlock"))
                .child(Icon::new(IconName::Lock).size_5())
                .child(div().typed(Type::Heading).truncate().child(t!("Unlock")))
                .tooltip(t!("Unlock the output (%{keys})", keys = key_label("secondary-l")))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.unlocked = Some(Instant::now());
                    this.toggle_lock(window, cx);
                }))
        };
        h_flex()
            .gap_2()
            .child(
                Button::new("prev-slide")
                    .w(px(height))
                    .h(px(height))
                    .rounded(parts::FULL)
                    .border_0()
                    .icon(Icon::new(IconName::ArrowLeft).size_5())
                    .accessibility_label(t!("Previous"))
                    .disabled(locked || empty && self.places.on_air.is_none())
                    .tooltip(t!("Previous slide, or the previous item if this is the first slide (← or ↑)"))
                    .on_click(cx.listener(|this, _, window, cx| this.prev(&PrevSlide, window, cx))),
            )
            .child(if locked { unlock() } else {
                Button::new("next-slide")
                    .primary()
                    .flex_1()
                    .h(px(height))
                    .rounded(parts::FULL)
                    .accessibility_label(t!("Next"))
                    .child(div().typed(Type::Heading).child(t!("Next")))
                    .child(Icon::new(IconName::ArrowRight).size_5())
                    .disabled(!self.next_does())
                    .tooltip(t!("Next slide, or the next item if this is the last slide (→ or Space)"))
                    .on_click(cx.listener(|this, click: &ClickEvent, window, cx| {
                        // The second press of a double click that unlocked, in the same place.
                        let unlocked = this.unlocked.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
                        if !(unlocked && crate::look::double_click::repeated(click)) {
                            this.next(&NextSlide, window, cx);
                        }
                    }))
            })
    }

    /// A preview's slide, inside its outline: as wide as the panel, but never so high that Next would leave the
    /// window. `lines` of small text come between the two, with room for one always, but under a video: the output's hint
    /// comes and goes; `video`: so do a video's controls; `timers`: the clock and the timers are under them.
    fn preview_size(&self, lines: usize, video: bool, timers: bool, window: &Window, cx: &App) -> Size<Pixels> {
        let (frame, k) = (Frame::of(window), f32::from(scaled_px(1., cx)));
        let line = |what: Type| (what.line() * k).ceil();
        let practice = if self.practice.is_some() { practice::STRIP_H * k + frame.margin } else { 0. };
        let (above, below, readouts) = frame::timers_space(frame);
        let timers = if timers { above + 1. + readouts * k + below } else { 0. };
        let panel = f32::from(window.viewport_size().height) - frame.bar - frame.margin - 2. - practice - timers;
        let rest = 2. * frame.pad_y() + 2. * line(Type::Heading) + preview_gaps(frame).iter().sum::<f32>() + frame.transport()
            + lines.max(!video as usize) as f32 * (line(Type::Small) + PREVIEW_GAP);
        // 2: the layout rounds what it places to whole points.
        let controls = (SLIDER_H + parts::NORMAL) * k + VIDEO_GAP + 2.;
        let rest = rest + if video { controls } else { 0. };
        let aspect = self.output_aspect(cx);
        let h = (panel - rest) / 2. - 2. * PREVIEW_LINE;
        let w = frame.preview_w().min(h * aspect).max(120.).floor();
        size(px(w), px(w / aspect))
    }
}

/// Words over a preview, readable on any slide.
fn over_preview(words: Cow<'static, str>, cx: &App) -> Div {
    let words = crate::look::parts::tag(words, crate::look::parts::Tag::Strong, cx).max_w(relative(0.96)).text_center();
    div().absolute().inset_0().flex().items_center().justify_center().child(words)
}

impl Render for Operator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render("operator", cx);
        let frame = Frame::of(window);
        let Frame { margin, right_w, .. } = frame;
        let library_w = self.fit_library(window, cx);
        if self.window_buttons != frame.window_buttons() {
            self.window_buttons = frame.window_buttons();
            crate::platform::place_window_buttons(window, self.window_buttons);
        }
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(if self.pressing(window) { "Operator Button" } else { "Operator" })
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.tabbed = None))
            // A click beside everything leaves the keys with the editor: here the slides would get them.
            .when(self.editing(), |d| d.on_any_mouse_down(|_, window, _| window.prevent_default()))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(|this, clear: &ToggleClear, window, cx| {
                if this.esc_spent.take().is_none_or(|at| at.elapsed() > ESC_SPENT) {
                    this.toggle_clear(clear, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleBlack, _, cx| this.toggle_black(cx)))
            .on_action(cx.listener(Self::toggle_output))
            .on_action(cx.listener(|this, _: &practice::TogglePractice, window, cx| this.toggle_practice(window, cx)))
            .on_action(cx.listener(Self::resume))
            .on_action(cx.listener(|this, _: &ToggleStage, window, cx| this.toggle_stage(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSermonTimer, _, cx| this.toggle_timer(true, cx)))
            .on_action(cx.listener(|this, _: &ToggleVideo, window, cx| this.toggle_video(window, cx)))
            .on_action(cx.listener(|_, _: &OpenSettings, _, cx| settings::open(Section::General, cx)))
            .on_action(cx.listener(|this, _: &NewSong, window, cx| this.edit_song(Song::default(), window, cx)))
            .on_action(cx.listener(|this, _: &PutBackItem, window, cx| this.put_back_last(window, cx)))
            .on_action(cx.listener(|this, _: &EditSlide, window, cx| {
                if let Some(ix) = this.live_ix.or(this.cue) {
                    this.edit_slide(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SaveSong, window, cx| this.save_editor(window, cx, |_, _, _| {})))
            .on_action(cx.listener(|this, _: &ShowSongs, window, cx| this.set_tab(0, window, cx)))
            .on_action(cx.listener(|this, _: &ShowBible, window, cx| this.set_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &ShowService, window, cx| this.set_tab(2, window, cx)))
            .on_action(cx.listener(|this, _: &ShowMedia, window, cx| this.set_tab(media::TAB, window, cx)))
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
                                        .size(library_w)
                                        .size_range(library_min_w(cx)..px(480.))
                                        .fixed()
                                        .child(div().size_full().pr(px(PANES_GAP)).child(
                                            panel(cx).size_full().child(cached_pane(&self.panes.library, window)),
                                        )),
                                )
                                .child(resizable_panel().child(
                                    div().size_full().pl(px(PANES_GAP)).pr(px(center_right(frame))).child(cached_pane(&self.panes.center, window))
                                        .child(self.slides_in_place()),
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
                            .when(self.timers_shown(window, cx), |d| {
                                let (above, below, readouts) = frame::timers_space(frame);
                                d.child(
                                    div()
                                        .flex_none()
                                        .mx(px(frame.pad_x()))
                                        .pt(px(above))
                                        .pb(px(below))
                                        .border_t_1()
                                        .border_color(cx.theme().border)
                                        .child(div().h(scaled(readouts)).child(cached_pane(&self.panes.timers, window))),
                                )
                            }),
                    ),
            )
            .child(div().absolute().inset_0().drag_over::<ExternalPaths>(|style, _, _, cx| {
                style.bg(cx.theme().primary.opacity(0.12)).border_4().border_color(cx.theme().primary)
            }))
            .child(self.panes.palette.clone())
    }
}

#[derive(Clone, Copy)]
enum PaneKind {
    Toolbar,
    Library,
    Center,
    Slides,
    Preview,
    Timers,
    /// ⌘K, over the others: nothing while it is closed.
    Palette,
}

/// Past a transition's length before anything is laid out ahead (`Operator::look_ahead`): an output starts its
/// transition a frame or two after the key, and draws a last frame when it is over.
const BEAT: Duration = Duration::from_millis(100);
/// How many slides `preview_drew` keeps: GPUI holds the last 16,384 glyphs it shaped, a hundred slides or so.
const PREVIEW_DREW: usize = 64;
/// How many slides after its first are measured before an item loads: about as many as the list shows.
const MEASURED: usize = 12;

struct Panes {
    toolbar: Entity<Pane>,
    library: Entity<Pane>,
    center: Entity<Pane>,
    slides: Entity<Pane>,
    preview: Entity<Pane>,
    timers: Entity<Pane>,
    palette: Entity<Pane>,
}

/// A part of the operator window in a view of its own, drawn by the operator's render function for
/// it. A playing video or a ticker redraws the view that drew it: the preview, not the operator.
/// Every pane but the palette is drawn `cached_pane`, reused until the operator or the prefs notify, the live slide
/// changes what it shows (`shown_of_live`), `Operator::redraw` names it, the window refreshes or its bounds change,
/// so a state a pane shows must reach it through one of those when it changes.
struct Pane {
    kind: PaneKind,
    operator: WeakEntity<Operator>,
    live: Option<LiveShown>,
    _watch: [Subscription; 3],
}

/// What the toolbar (Black, Clear menu, message pill, Listen), the library (a service row's LIVE tag) and the slides
/// (theirs, and the frame's red) show of `Live`: a slide change within an item or a caption word changes none of it.
#[derive(Default, PartialEq)]
struct LiveShown {
    black: bool,
    blank: bool,
    hide_background: bool,
    message: Option<SharedString>,
    overlay: bool,
    captions: bool,
}

fn shown_of_live(kind: PaneKind, live: &Live) -> Option<LiveShown> {
    match kind {
        PaneKind::Toolbar | PaneKind::Library => Some(LiveShown {
            black: live.black,
            blank: live.text.is_empty() && live.media.is_none(),
            hide_background: live.layers.hide_background,
            message: live.layers.message.as_ref().map(|m| m.text.clone()),
            overlay: live.layers.overlay.is_some(),
            captions: live.layers.captions.is_some(),
        }),
        PaneKind::Slides => Some(LiveShown { black: live.black, ..LiveShown::default() }),
        PaneKind::Center | PaneKind::Preview | PaneKind::Timers | PaneKind::Palette => None,
    }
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
        crate::qa::render(["toolbar", "library", "center", "slides", "preview", "timers", "palette"][kind as usize], cx);
        let Some(operator) = self.operator.upgrade() else { return div().into_any_element() };
        // Each pane sits in a box laid out like the one it filled before it had a view: the title
        // bar's row, a resizable panel.
        operator.update(cx, |this, cx| match kind {
            PaneKind::Toolbar => h_flex().size_full().child(this.render_toolbar(window, cx)).into_any_element(),
            PaneKind::Library => div().flex().size_full().child(this.render_library(window, cx)).into_any_element(),
            PaneKind::Center => div().flex().size_full().child(this.render_center(window, cx)).into_any_element(),
            PaneKind::Slides => this.render_slides(window, cx).into_any_element(),
            // The audio panel is past the end of a small window.
            PaneKind::Preview => {
                let pane = div().id("preview-pane").size_full().overflow_y_scroll().track_scroll(&this.preview_scroll);
                pane.child(this.render_preview(window, cx)).into_any_element()
            }
            PaneKind::Timers => this.render_timers(window, cx),
            PaneKind::Palette => match this.render_palette(window, cx) {
                Some(palette) => palette.into_any_element(),
                None => div().absolute().into_any_element(),
            },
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
    /// Loads the service item beside the loaded one: the following one, or the one before at its last slide.
    Item(usize),
    /// Loads the item on air again: the loaded one hasn't shown anything.
    Back,
    Show(usize),
}

/// Where Next (`delta` 1) or Previous (-1) goes, from the cue, else the live slide. `beside`: the service item that way,
/// at the loaded one's edge; `way_back`: the `delta` that returns to another item on air. A slide past the last one
/// means the last.
fn step_target(
    delta: isize,
    cue: Option<usize>,
    live: Option<usize>,
    cleared: bool,
    beside: Option<usize>,
    way_back: Option<isize>,
) -> Step {
    match (beside, cue, live) {
        (Some(item), ..) => Step::Item(item),
        (_, _, None) if way_back == Some(delta) => Step::Back,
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

fn slide_name(slide: &SlideItem, small: bool, tally: Option<Tally>) -> SharedString {
    let name = match (slide.label.is_empty(), slide.text.is_empty()) {
        (_, true) => t!("Background only").into(),
        (true, false) => plain_text(&slide.text),
        (false, false) => format!("{}: {}", slide.label, plain_text(&slide.text)),
    };
    let name = tally.map_or(name.clone(), |tally| format!("{name}, {}", tally.spoken()));
    if small { format!("{name}. {}", t!("Text will look small on screen. Add a blank line to split this slide.")).into() } else { name.into() }
}

fn small_text_icon(ix: usize, cx: &App) -> impl IntoElement {
    let tip = |window: &mut Window, cx: &mut App| {
        Tooltip::new(SharedString::from(t!("Text will look small on screen. Add a blank line to split this slide."))).build(window, cx)
    };
    div()
        .id(("small-text", ix))
        .flex_none()
        .child(Icon::new(IconName::TriangleAlert).small().text_color(cx.theme().warning))
        .tooltip(tip)
}

const PANES_GAP: f32 = 8.;
/// The width a dragged library pane leaves the slides in a small window.
const CENTER_LEAST: f32 = 400.;
const PREVIEW_GAP: f32 = 10.;
/// Between a video's preview and its position bar, which has room of its own above it.
const VIDEO_GAP: f32 = 2.;
/// The kit's `Slider`.
const SLIDER_H: f32 = 24.;
const PREVIEW_LINE: f32 = 3.;
const PREVIEW_RADIUS: Pixels = parts::PICTURE;

/// Under the status, over and under *Next*, and over the buttons.
fn preview_gaps(frame: Frame) -> [f32; 4] {
    if frame.small() { [8., 12., 8., 10.] } else { [10., 22., 10., 20.] }
}

/// Between the middle part and the right panel.
fn center_right(frame: Frame) -> f32 {
    if frame.small() { 2. } else { 2. * PANES_GAP }
}

const HEADER_GAP: f32 = 8.;

/// Of the header over the slides: on its own, or in the one pill of a small window.
fn header_button(id: &'static str, icon: IconName, word: Option<SharedString>, small: bool) -> Button {
    let button = Button::new(id).icon(icon);
    match word {
        _ if small => button.ghost().w(scaled(parts::SMALL)).h(scaled(parts::SMALL)).p_0().rounded(parts::FULL),
        Some(word) => parts::pill(button.label(word), false),
        None => parts::round(button, false),
    }
}

/// The library panel's smallest width, with the space beside it.
fn library_min_w(cx: &App) -> Pixels {
    px(PANES_GAP) + scaled_px(frame::LIBRARY_LEAST, cx)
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

/// Of the slide that went up last: `Live` while the audience sees its words, else what keeps them away.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tally {
    Live,
    #[default]
    Hidden,
    Black,
    Logo,
    /// By a quick text or the test pattern.
    Covered,
    Cleared,
    Practice,
    Cued,
    /// The slide an item was gone back to at: Previous shows it, not Next.
    Ready,
}

impl Tally {
    /// `shown`: an output is open, or the words go to people's phones.
    fn seen(practice: bool, shown: bool, black: bool, over: Option<&controls::Override>, cleared: bool) -> Self {
        match over {
            _ if practice => Tally::Practice,
            _ if !shown => Tally::Hidden,
            _ if black => Tally::Black,
            Some(controls::Override::Logo { .. }) => Tally::Logo,
            Some(_) => Tally::Covered,
            None if cleared => Tally::Cleared,
            None => Tally::Live,
        }
    }

    /// `seen` wins over the cue. `went_back`: as `Operator::went_back`.
    fn of(is_live: bool, is_cue: bool, seen: Tally, went_back: bool) -> Option<Self> {
        match (is_live, is_cue) {
            (true, _) => Some(seen),
            (false, true) => Some(if went_back { Tally::Ready } else { Tally::Cued }),
            _ => None,
        }
    }

    /// Its tag's text, an English key.
    fn name(self) -> &'static str {
        match self {
            Tally::Live => tk!("LIVE"),
            Tally::Hidden => tk!("HIDDEN"),
            Tally::Black => tk!("BLACK"),
            Tally::Logo => tk!("LOGO"),
            Tally::Covered => tk!("NOT SHOWN"),
            Tally::Cleared => tk!("WORDS HIDDEN"),
            Tally::Practice => tk!("PRACTICE"),
            Tally::Cued => tk!("NEXT"),
            Tally::Ready => tk!("READY"),
        }
    }

    /// A screen reader may spell out a word in capitals.
    fn spoken(self) -> String {
        t!(self.name()).to_lowercase()
    }

    fn kind(self) -> parts::Tag {
        match self {
            Tally::Live => parts::Tag::Live,
            Tally::Cued | Tally::Ready => parts::Tag::Strong,
            _ => parts::Tag::Quiet,
        }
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

fn typed_width(text: &str, what: Type, window: &Window, cx: &App) -> f32 {
    text_width(text, what.size() / 16., what.weight(), window, cx)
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
        .child(Icon::new(icon).size_8().text_color(crate::look::secondary(false, cx)))
        .child(div().typed(Type::Heading).child(title.into()))
        .child(div().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(body.into()))
}

/// None also when its theme was deleted.
fn own_theme(theme_id: Option<i64>, themes: &[Arc<Theme>]) -> Option<i64> {
    theme_id.filter(|id| themes.iter().any(|t| t.id == *id))
}

#[cfg(test)]
mod tests {
    use super::{
        Live, Next, PaneKind, SlideItem, Step, Tally, next_target, preview_name, section_parts, shown_of_live, slide_name,
        step_target,
    };
    use super::controls::Override;
    use crate::layers::{Captions, Layers};
    use std::sync::Arc;

    #[test]
    fn a_slide_says_live_only_while_its_words_are_up() {
        let seen = |shown, black, over, cleared| Tally::seen(false, shown, black, over, cleared).name();
        let logo = Override::Logo { under: Live::default(), was: None };
        assert_eq!(seen(true, false, None, false), "LIVE");
        assert_eq!(seen(true, false, None, true), "WORDS HIDDEN");
        assert_eq!(seen(true, false, Some(&Override::QuickText), false), "NOT SHOWN");
        assert_eq!(seen(true, false, Some(&Override::TestPattern), true), "NOT SHOWN");
        assert_eq!(seen(true, false, Some(&logo), true), "LOGO");
        assert_eq!(seen(true, true, Some(&logo), true), "BLACK");
        assert_eq!(seen(false, true, None, true), "HIDDEN");
        assert_eq!(Tally::seen(true, true, true, None, true).name(), "PRACTICE");

        let name = |live, cue, seen| Tally::of(live, cue, seen, false).map(Tally::name);
        assert_eq!(name(true, true, Tally::Hidden), Some("HIDDEN"));
        // What covers the live slide says nothing of the cue, or of another slide.
        assert_eq!(name(false, true, Tally::Cleared), Some("NEXT"));
        assert_eq!(name(false, false, Tally::Live), None);
        assert_eq!(Tally::of(false, true, Tally::Live, true).map(Tally::name), Some("READY"));
        assert_eq!(Tally::of(true, false, Tally::Live, true).map(Tally::name), Some("LIVE"));
    }

    #[test]
    fn a_slide_says_in_words_whether_it_is_live() {
        let slide = |text: &'static str| SlideItem {
            label: "Verse 1".into(), text: text.into(), caption: "".into(), verses: None, chords: "".into(),
        };
        assert_eq!(slide_name(&slide("Amazing"), false, Some(Tally::Live)), "Verse 1: Amazing, live");
        assert_eq!(slide_name(&slide("Amazing"), false, Some(Tally::Cued)), "Verse 1: Amazing, next");
        assert_eq!(slide_name(&slide("Amazing"), false, None), "Verse 1: Amazing");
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
        // The slides' tags follow Black only; the preview shows all of it, so it redraws for every change.
        let center = |live: &Live| shown_of_live(PaneKind::Slides, live);
        assert!(center(&slide) != center(&Live { black: true, ..slide.clone() }));
        assert!(center(&slide) == center(&words("a")));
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
        assert_eq!(step_target(previous, Some(0), None, false, None, Some(-1)), Step::Back);
        assert_eq!(step_target(previous, None, None, true, None, Some(-1)), Step::Back);
        assert_eq!(step_target(next, Some(0), None, false, None, Some(-1)), Step::Show(0));
        // Nothing is on air, or the loaded item is.
        assert_eq!(step_target(previous, Some(3), None, false, None, None), Step::Show(3));
        assert_eq!(step_target(previous, None, Some(2), false, None, None), Step::Show(1));
        assert_eq!(step_target(previous, None, Some(0), false, None, None), Step::Show(0));
        // Cleared text comes back first, both ways.
        assert_eq!(step_target(previous, None, Some(2), true, None, None), Step::Show(2));
        assert_eq!(step_target(next, None, Some(2), true, None, None), Step::Show(2));
        assert_eq!(step_target(next, None, Some(2), false, Some(4), None), Step::Item(4));
        assert_eq!(step_target(next, None, Some(2), false, None, None), Step::Show(3));
    }

    #[test]
    fn previous_at_an_items_start_goes_to_the_item_before_and_next_returns() {
        let (next, previous) = (1, -1);
        assert_eq!(step_target(previous, None, Some(0), false, Some(1), None), Step::Item(1));
        // Gone back: Previous shows the slide that is ready, Next returns to the item on air.
        assert_eq!(step_target(previous, Some(2), None, false, None, Some(1)), Step::Show(2));
        assert_eq!(step_target(next, Some(2), None, false, None, Some(1)), Step::Back);
        // An item with nothing to show is passed over.
        assert_eq!(step_target(previous, None, None, false, Some(0), Some(1)), Step::Item(0));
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


}
