//! Changes are saved to the library first, then shared through `Prefs` for the operator to redraw.
mod about;
mod background;
mod captions;
mod duplicates;
mod library;
mod outputs;
mod overlay;
mod remote;
mod stage;
mod themes;
mod tiles;
mod usage;

use crate::look::notice::Notice;
use crate::db::Db;
use crate::i18n;
use crate::library::{Library, Prefs};
use crate::listener::{DEFAULT_LOCALE, INPUT_SETTING, LOCALE_SETTING};
use crate::look;
use crate::look::parts::{self, OpensMenu, Type, Typed, as_heading, field, heading, number, panel, picker, segmented, words};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Theme as UiTheme, TitleBar, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use themes::ThemesPage;

pub use library::{ask_other_words, backup_folder_chosen, check_auto_backup, import_song_files, import_songs, restore_here, restore_song, start_auto_backups, wrote_songs};
pub use remote::open_connect_dialog;
pub use themes::give_theme;
pub use usage::export as export_song_usage;

actions!(settings, [ShowSettings, CloseSettings]);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Outputs,
    Stage,
    Listener,
    Library,
    Remote,
    /// The theme to select; None = keep the selection.
    Themes(Option<i64>),
}

impl Section {
    fn title(self) -> Cow<'static, str> {
        match self {
            Section::General => t!("General"),
            Section::Outputs => t!("Outputs"),
            Section::Stage => t!("Stage display"),
            Section::Listener => t!("Listener and captions"),
            Section::Library => t!("Library"),
            Section::Remote => t!("Phones and screens"),
            Section::Themes(_) => t!("Themes"),
        }
    }
}

const NAV: [(IconName, Section); 7] = [
    (IconName::Settings, Section::General),
    (IconName::Palette, Section::Themes(None)),
    (IconName::Monitor, Section::Outputs),
    (IconName::MonitorSpeaker, Section::Stage),
    (IconName::Folder, Section::Library),
    (IconName::MonitorSmartphone, Section::Remote),
    (IconName::Mic, Section::Listener),
];

fn shown(section: Section) -> bool {
    section != Section::Listener || crate::platform::SPEECH
}

const MAX_LINES: usize = 20;

const MARGIN: f32 = 14.;
/// The most a picker beside its row's words takes, at the Normal text size.
const PICKER_W: f32 = 260.;
const SWATCH_H: f32 = 38.;
const TITLE_H: f32 = 56.;

/// Of the window, for the list of pages and the space around it.
fn sidebar_w(cx: &App) -> Pixels {
    nav_w(cx) + px(2. * MARGIN)
}

fn nav_w(cx: &App) -> Pixels {
    px(56.) + scaled_px(166., cx)
}

enum Open {
    Opening(Section),
    Shown(AnyWindowHandle, WeakEntity<SettingsView>),
}

struct SettingsWindow(Option<Open>);

impl Global for SettingsWindow {}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        crate::operator::binding("secondary-,", ShowSettings, None, cx),
        crate::operator::binding("secondary-w", CloseSettings, Some("Settings"), cx),
    ]);
    // Deferred: pressed in Settings itself, its window is being updated and could not be brought forward.
    cx.on_action(|_: &ShowSettings, cx| cx.defer(|cx| open(Section::General, cx)));
    cx.on_app_quit(|cx| {
        if let Err(e) = write_held(cx) {
            log::error!("{e:#}");
        }
        async {}
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq)]
enum Unsaved {
    Theme(i64),
    Overlay,
    Captions,
    Look,
}

/// Held back so a drag is one commit, not one per mouse move. Written when the drag ends, pauses for `HOLD_PAUSE`,
/// Settings closes or the app quits.
#[derive(Default)]
struct Held {
    unsaved: Vec<Unsaved>,
    pause: Option<Task<()>>,
}

impl Global for Held {}

/// A colour picker has no release event: its drag is written after this pause.
const HOLD_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);

fn hold(what: Unsaved, window: &mut Window, cx: &mut App) {
    let pause = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(HOLD_PAUSE).await;
        _ = cx.update(|window, cx| report(write_held(cx), window, cx));
    });
    let held = cx.default_global::<Held>();
    if !held.unsaved.contains(&what) {
        held.unsaved.push(what);
    }
    held.pause = Some(pause);
}

/// What fails to write stays held, so the next release, pause or close tries it again.
fn write_held(cx: &mut App) -> anyhow::Result<()> {
    if cx.try_global::<Held>().is_none_or(|h| h.unsaved.is_empty()) {
        return Ok(());
    }
    let unsaved = std::mem::take(&mut cx.global_mut::<Held>().unsaved);
    let (db, prefs) = library(cx);
    let (failed, result) = write_unsaved(&db, prefs.read(cx), look::look(cx), unsaved);
    let held = cx.global_mut::<Held>();
    for what in failed {
        if !held.unsaved.contains(&what) {
            held.unsaved.push(what);
        }
    }
    result
}

fn write_unsaved(db: &Db, p: &Prefs, look: look::Look, unsaved: Vec<Unsaved>) -> (Vec<Unsaved>, anyhow::Result<()>) {
    let mut result = Ok(());
    let mut failed = Vec::new();
    for what in unsaved {
        let written = match what {
            // A theme deleted since has nothing to write.
            Unsaved::Theme(id) => p.themes.iter().find(|t| t.id == id).map_or(Ok(()), |t| db.save_theme(t).map(drop)),
            Unsaved::Overlay => db.set_setting("overlay", &p.overlay.to_setting()),
            Unsaved::Captions => db.set_setting("captions", &serde_json::to_string(&p.captions).unwrap_or_default()),
            Unsaved::Look => look.save(db),
        };
        if let Err(e) = written {
            failed.push(what);
            result = result.and(Err(e));
        }
    }
    (failed, result)
}

pub fn window(cx: &App) -> Option<AnyWindowHandle> {
    match cx.try_global::<SettingsWindow>()?.0 {
        Some(Open::Shown(handle, _)) => Some(handle),
        _ => None,
    }
}

fn view(cx: &App) -> Option<Entity<SettingsView>> {
    match &cx.try_global::<SettingsWindow>()?.0 {
        Some(Open::Shown(_, view)) => view.upgrade(),
        _ => None,
    }
}

/// The page open, the theme editor's tab, and by how many points the longest name in the list of pages is cut off.
pub fn qa_pages(window: &Window, cx: &App) -> Option<(&'static str, Option<usize>, f32)> {
    let view = view(cx)?.read(cx);
    let tab = view.themes.as_ref().filter(|_| matches!(view.page, Section::Themes(_))).map(|themes| themes.read(cx)).filter(|themes| themes.editing()).map(|themes| themes.tab);
    let page = match view.page {
        Section::General => "general",
        Section::Outputs => "outputs",
        Section::Stage => "stage",
        Section::Listener => "listener",
        Section::Library => "library",
        Section::Remote => "remote",
        Section::Themes(_) => "themes",
    };
    let font = Font { weight: FontWeight::SEMIBOLD, ..font(cx.theme().font_family.clone()) };
    let widest = NAV.iter().filter(|(_, section)| shown(*section)).map(|(_, section)| {
        let name = section.title().into_owned();
        let run = TextRun { len: name.len(), font: font.clone(), color: black(), background_color: None, underline: None, strikethrough: None };
        window.text_system().shape_line(name.into(), cx.theme().font_size * 0.875, &[run], None).width
    });
    let over = widest.fold(px(0.), Pixels::max) - (nav_w(cx) - px(2. * (10. + 13.) + 16. + 12. + 2.));
    Some((page, tab, f32::from(over).max(0.)))
}

/// The pictures the theme editor offers, by name, and the one chosen.
pub fn qa_theme_pictures(cx: &App) -> Option<(Vec<String>, Option<String>)> {
    let view = view(cx)?.read(cx);
    view.themes.as_ref().filter(|_| matches!(view.page, Section::Themes(_)))?.read(cx).qa_pictures(cx)
}

pub fn qa_theme_background(value: &str, cx: &mut App) -> bool {
    let Some(themes) = view(cx).and_then(|view| view.read(cx).themes.clone()) else { return false };
    let set = window(cx).and_then(|w| w.update(cx, |_, window, cx| themes.update(cx, |page, cx| page.qa_background(value, window, cx))).ok());
    set.flatten().is_some()
}

pub fn qa_theme_long_lines(long: crate::theme::LongLines, cx: &mut App) -> bool {
    let Some(themes) = view(cx).and_then(|view| view.read(cx).themes.clone()) else { return false };
    let set = window(cx).and_then(|w| w.update(cx, |_, window, cx| themes.update(cx, |page, cx| page.qa_long_lines(long, window, cx))).ok());
    set.flatten().is_some()
}

pub fn qa_general(row: &str, value: &str, cx: &mut App) -> bool {
    let Some(Open::Shown(handle, view)) = cx.try_global::<SettingsWindow>().and_then(|w| w.0.as_ref()) else { return false };
    let view = view.clone();
    let set = handle.update(cx, |_, window, cx| view.update(cx, |view, cx| view.qa_general(row, value, window, cx)));
    matches!(set, Ok(Ok(Some(()))))
}

pub fn open(section: Section, cx: &mut App) {
    match cx.try_global::<SettingsWindow>().and_then(|w| w.0.as_ref()) {
        Some(Open::Opening(_)) => return cx.set_global(SettingsWindow(Some(Open::Opening(section)))),
        Some(Open::Shown(handle, view)) => {
            let view = view.clone();
            let shown = handle.update(cx, |_, window, cx| {
                if !crate::qa::behind() {
                    window.activate_window();
                }
                view.update(cx, |view, cx| view.show(section, window, cx))
            });
            if matches!(shown, Ok(Ok(()))) {
                return;
            }
        }
        None => {}
    }
    cx.set_global(SettingsWindow(Some(Open::Opening(section))));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(680.)), cx))),
        titlebar: Some(TitlebarOptions {
            title: Some(t!("Settings").into()),
            traffic_light_position: Some(point(px(20.), px(21.))),
            ..TitleBar::title_bar_options()
        }),
        window_min_size: Some(size(px(820.), px(560.))),
        app_id: Some(crate::APP_ID.into()),
        // Not for a driven app kept behind its user's windows: Windows gives the keyboard to a new window that asks.
        focus: !crate::qa::behind(),
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        crate::platform::mend_window_menu(window);
        // A second `open` while this one was pending only changes the section.
        let section = match cx.global::<SettingsWindow>().0 {
            Some(Open::Opening(section)) => section,
            _ => Section::General,
        };
        let view = cx.new(|cx| SettingsView::new(section, window, cx));
        cx.set_global(SettingsWindow(Some(Open::Shown(window.window_handle(), view.downgrade()))));
        view
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            log::error!("can't open the Settings window: {e:#}");
            cx.update(|cx| cx.set_global(SettingsWindow(None)));
        }
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Appearance {
    Dark,
    Light,
    System,
}

impl Appearance {
    const ALL: [Appearance; 3] = [Appearance::Dark, Appearance::Light, Appearance::System];

    fn parse(value: Option<&str>) -> Appearance {
        match value {
            Some("light") => Appearance::Light,
            Some("system") => Appearance::System,
            _ => Appearance::Dark,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Appearance::Dark => "dark",
            Appearance::Light => "light",
            Appearance::System => "system",
        }
    }

    fn label(self) -> Cow<'static, str> {
        match self {
            Appearance::Dark => t!("Dark"),
            Appearance::Light => t!("Light"),
            Appearance::System => t!("Match system"),
        }
    }

    fn load(cx: &App) -> Appearance {
        Appearance::parse(library(cx).0.setting("appearance").ok().flatten().as_deref())
    }
}

fn is_dark(appearance: Appearance, cx: &App) -> bool {
    match appearance {
        Appearance::Dark => true,
        Appearance::Light => false,
        // The app's appearance, not a window's: a window takes a moment to drop a cleared override.
        Appearance::System => matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    }
}

/// The native chrome (title bars, traffic lights) follows the app, not the kit theme; None follows the system.
fn set_chrome(appearance: Appearance, cx: &mut App) {
    cx.set_window_appearance(match appearance {
        Appearance::Dark => Some(WindowAppearance::Dark),
        Appearance::Light => Some(WindowAppearance::Light),
        Appearance::System => None,
    });
}

pub fn init_look(picture: look::FirstPicture, cx: &mut App) {
    let appearance = Appearance::load(cx);
    set_chrome(appearance, cx);
    look::init(is_dark(appearance, cx), picture, cx);
}

fn apply_appearance(cx: &mut App) {
    let appearance = Appearance::load(cx);
    set_chrome(appearance, cx);
    look::change(is_dark(appearance, cx), look::look(cx), cx);
}

/// Attach it to a window that lives as long as the app.
pub fn follow_system_appearance(window: &Window) {
    window
        .observe_window_appearance(|_, cx| {
            if Appearance::load(cx) == Appearance::System {
                look::change(is_dark(Appearance::System, cx), look::look(cx), cx);
            }
        })
        .detach();
}

/// What a person can change in the system's settings and come back from: movement, contrast and the size of text. Not
/// every system says when it changes. Attach it to each of the app's own windows.
pub fn follow_system_settings<V: 'static>(window: &mut Window, cx: &mut Context<V>) {
    cx.observe_window_activation(window, |_, window, cx| {
        if !window.is_window_active() || crate::qa::on() {
            return;
        }
        gpui_kit::base::apply_system_reduce_motion(cx);
        look::follow_system(cx);
        if cx.theme().font_size != TextSize::load(cx).rem() {
            apply_text_size(cx);
        }
    })
    .detach();
}

/// Only the app's own windows: outputs, the stage display, phones and print don't use the kit's root, which reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextSize {
    Small,
    Normal,
    Large,
}

impl TextSize {
    const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Normal, TextSize::Large];

    /// `system`: how much larger than usual the system draws text, which counts until a size is chosen here.
    fn parse(value: Option<&str>, system: f32) -> TextSize {
        match value {
            Some("small") => TextSize::Small,
            Some("large") => TextSize::Large,
            None if system >= 1.15 => TextSize::Large,
            None if system <= 0.9 => TextSize::Small,
            _ => TextSize::Normal,
        }
    }

    fn key(self) -> &'static str {
        match self {
            TextSize::Small => "small",
            TextSize::Normal => "normal",
            TextSize::Large => "large",
        }
    }

    fn label(self) -> Cow<'static, str> {
        match self {
            TextSize::Small => t!("Small"),
            TextSize::Normal => t!("Normal"),
            TextSize::Large => t!("Large"),
        }
    }

    fn rem(self) -> Pixels {
        match self {
            TextSize::Small => px(14.),
            TextSize::Normal => px(NORMAL_REM),
            TextSize::Large => px(20.),
        }
    }

    fn load(cx: &App) -> TextSize {
        let system = if crate::qa::on() { 1. } else { crate::platform::text_scale(cx) };
        TextSize::parse(library(cx).0.setting("text_size").ok().flatten().as_deref(), system)
    }
}

/// The kit's own rem.
const NORMAL_REM: f32 = 16.;

/// After `apply_appearance`, which makes the kit's theme.
pub fn apply_text_size(cx: &mut App) {
    let rem = TextSize::load(cx).rem();
    UiTheme::update(cx, |theme| theme.font_size = rem);
    look::notice::place(rem, cx);
}

/// `pt` at the Normal text size: for a fixed size that has to hold text. Never in an output, the stage display, print,
/// phones or a slide preview, which draw slides at their own size.
pub(crate) fn scaled(pt: f32) -> Rems {
    rems(pt / NORMAL_REM)
}

pub(crate) fn scaled_px(pt: f32, cx: &App) -> Pixels {
    cx.theme().font_size * (pt / NORMAL_REM)
}

pub(crate) fn large_text(cx: &App) -> bool {
    cx.theme().font_size > px(NORMAL_REM)
}

/// Asked what the outputs show.
struct TheOperator(WeakEntity<crate::operator::Operator>);

impl Global for TheOperator {}

/// Whose slides the audience sees.
pub fn set_operator(operator: WeakEntity<crate::operator::Operator>, cx: &mut App) {
    cx.set_global(TheOperator(operator));
}

fn operator(cx: &App) -> Option<Entity<crate::operator::Operator>> {
    cx.try_global::<TheOperator>()?.0.upgrade()
}

fn library(cx: &App) -> (Rc<Db>, Entity<Prefs>) {
    let library = cx.global::<Library>();
    (library.db.clone(), library.prefs.clone())
}

fn report<T>(result: anyhow::Result<T>, window: &mut Window, cx: &mut App) -> Option<T> {
    result
        .map_err(|e| {
            log::error!("{e:#}");
            Notice::error(crate::diag::plain_error(&e, None)).show(window, cx)
        })
        .ok()
}

fn parse_lines(text: &str) -> Option<usize> {
    text.trim().parse::<usize>().ok().map(|n| n.min(MAX_LINES))
}

pub struct SettingsView {
    focus: FocusHandle,
    /// The page showing; `Themes` always with None.
    page: Section,
    lines: Entity<InputState>,
    ccli: Entity<InputState>,
    backup_keep: Entity<InputState>,
    /// Empty = automatic.
    remote_port: Entity<InputState>,
    church: Entity<InputState>,
    stage: Option<Entity<stage::StageGroups>>,
    /// Made when first shown: it reads every font and makes about 45 controls.
    themes: Option<Entity<ThemesPage>>,
    overlay: Option<Entity<overlay::OverlayGroup>>,
    captions: Option<Entity<captions::CaptionsGroup>>,
    background: Option<background::Background>,
    tiles: Entity<tiles::Tiles>,
    /// Read once, not at every render: only this window changes these settings.
    appearance: Appearance,
    text_size: TextSize,
    ui_language: String,
    listener_locale: String,
    /// Empty: the system's default microphone.
    listener_input: String,
    /// Made on first render, when the view's own handle exists.
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    fn new(section: Section, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = library(cx).1.read(cx).clone();
        let lines = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(prefs.max_lines.to_string())
                .validate(|s, _| s.chars().all(|c| c.is_ascii_digit()))
                .step(1.)
                .min(0.)
                .max(MAX_LINES as f64)
        });
        let ccli = cx.new(|cx| InputState::new(window, cx).default_value(prefs.ccli_licence).placeholder(t!("None yet")));
        let backup_keep = library::keep_input(window, cx);
        let port = prefs.remote_port.map_or(String::new(), |p| p.to_string());
        let remote_port = cx.new(|cx| InputState::new(window, cx).default_value(port).placeholder(t!("Automatic")));
        let church = remote::church_input(&prefs.church_name, window, cx);
        let subscriptions = vec![
            cx.subscribe_in(&church, window, |_, input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    report(remote::save_church(&input.read(cx).value(), cx), window, cx);
                }
            }),
            // Saved when done typing, not at each digit: each change restarts the server.
            cx.subscribe_in(&remote_port, window, |_, input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    remote::save_port(&input.read(cx).value(), window, cx);
                }
            }),
            cx.observe_global_in::<crate::remote::Status>(window, |_, _, cx| cx.notify()),
            cx.subscribe_in(&backup_keep, window, |_, input, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    library::save_keep(&input.read(cx).value(), window, cx);
                }
            }),
            cx.subscribe_in(&lines, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.save_lines(window, cx);
                }
            }),
            cx.subscribe_in(&ccli, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.save_ccli(window, cx);
                }
            }),
            // Text made once, made again in the new language; the rest is drawn with `t!` each time.
            cx.observe_global_in::<i18n::Language>(window, |this, window, cx| {
                window.set_window_title(&t!("Settings"));
                this.ccli.update(cx, |s, cx| s.set_placeholder(t!("None yet"), window, cx));
                this.remote_port.update(cx, |s, cx| s.set_placeholder(t!("Automatic"), window, cx));
                this.church.update(cx, |s, cx| s.set_placeholder(t!("None yet"), window, cx));
            }),
        ];
        cx.on_release(|this, cx| {
            cx.set_global(SettingsWindow(None));
            // Typed, and the window closed before the field was left.
            if let Err(e) = remote::save_church(&this.church.read(cx).value(), cx) {
                log::error!("{e:#}");
            }
            if let Err(e) = write_held(cx) {
                log::error!("{e:#}");
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // A dialog or menu that closes can take the focus with it; ⌘W needs a focused window.
        cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)).detach();
        follow_system_settings(window, cx);
        let mut this = Self {
            focus,
            page: Section::General,
            lines,
            ccli,
            backup_keep,
            remote_port,
            church,
            stage: None,
            themes: None,
            overlay: None,
            background: None,
            tiles: cx.new(tiles::Tiles::new),
            captions: None,
            appearance: Appearance::load(cx),
            text_size: TextSize::load(cx),
            ui_language: library(cx).0.setting(i18n::SETTING).ok().flatten().unwrap_or_default(),
            listener_locale: library(cx).0.setting(LOCALE_SETTING).ok().flatten().filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_LOCALE.to_string()),
            listener_input: library(cx).0.setting(INPUT_SETTING).ok().flatten().unwrap_or_default(),
            _subscriptions: subscriptions,
        };
        this.show(section, window, cx);
        this
    }

    fn show(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        // The first page is shown while the window is made, before it can have notices.
        window.defer(cx, |window, cx| window.remove_notification::<remote::AddressCopied>(cx));
        self.page = if matches!(section, Section::Themes(_)) { Section::Themes(None) } else { section };
        match section {
            Section::Themes(id) => {
                let themes = self.themes.get_or_insert_with(|| cx.new(|cx| ThemesPage::new(self.tiles.clone(), window, cx)));
                themes.update(cx, |page, cx| match id {
                    Some(id) => page.open(id, window, cx),
                    None => page.close(window, cx),
                });
            }
            Section::Outputs if self.overlay.is_none() => self.overlay = Some(cx.new(|cx| overlay::OverlayGroup::new(window, cx))),
            Section::Stage if self.stage.is_none() => self.stage = Some(cx.new(stage::StageGroups::new)),
            Section::Listener if self.captions.is_none() => {
                self.captions = Some(cx.new(|cx| captions::CaptionsGroup::new(window, cx)));
            }
            Section::General if self.background.is_none() => self.background = Some(background::Background::new(self.tiles.clone(), window, cx)),
            _ => {}
        }
        cx.notify();
    }

    fn save_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lines) = parse_lines(&self.lines.read(cx).value()) else { return };
        let (db, prefs) = library(cx);
        if prefs.read(cx).max_lines != lines && report(db.set_setting("max_lines", &lines.to_string()), window, cx).is_some() {
            prefs.update(cx, |p, cx| {
                p.max_lines = lines;
                cx.notify();
            });
        }
    }

    fn save_ccli(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let licence = self.ccli.read(cx).value().trim().to_string();
        let (db, prefs) = library(cx);
        if prefs.read(cx).ccli_licence != licence && report(db.set_setting("ccli_licence", &licence), window, cx).is_some() {
            prefs.update(cx, |p, cx| {
                p.ccli_licence = licence;
                cx.notify();
            });
        }
    }

    fn set_appearance(&mut self, appearance: Appearance, window: &mut Window, cx: &mut Context<Self>) {
        if report(library(cx).0.set_setting("appearance", appearance.key()), window, cx).is_some() {
            self.appearance = appearance;
            apply_appearance(cx);
        }
        cx.notify();
    }

    fn set_text_size(&mut self, text_size: TextSize, window: &mut Window, cx: &mut Context<Self>) {
        if report(library(cx).0.set_setting("text_size", text_size.key()), window, cx).is_some() {
            self.text_size = text_size;
            apply_text_size(cx);
        }
        cx.notify();
    }

    fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        if report(library(cx).0.set_setting(i18n::SETTING, code), window, cx).is_some() {
            self.ui_language = code.to_string();
            i18n::apply(cx);
        }
    }

    fn qa_general(&mut self, row: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        match row {
            "appearance" => {
                let appearance = Appearance::ALL.into_iter().find(|a| a.key() == value)?;
                self.set_appearance(appearance, window, cx);
            }
            "text_size" => {
                let text_size = TextSize::ALL.into_iter().find(|s| s.key() == value)?;
                self.set_text_size(text_size, window, cx);
            }
            "language" => {
                let code = i18n::LANGUAGES.iter().map(|l| l.0).find(|code| *code == value)?;
                self.set_language(code, window, cx);
            }
            _ => return self.qa_background(row, value, window, cx),
        }
        Some(())
    }

    /// Each language named in itself, so anyone can find their own.
    fn render_language_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = i18n::LANGUAGES.iter().map(|l| l.0).find(|code| *code == self.ui_language).unwrap_or_default();
        let system: SharedString = t!("System (%{language})", language = i18n::name(i18n::system_language())).into();
        let entity = cx.entity().downgrade();
        let shown = if chosen.is_empty() { system.clone() } else { i18n::name(chosen).into() };
        picker("ui-language", t!("Language"), shown, parts::NORMAL, cx)
            .max_w(scaled(PICKER_W))
            .dropdown_menu(move |menu, _, _| {
                let item = |menu: PopupMenu, label: SharedString, code: &'static str| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).checked(chosen == code).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.set_language(code, window, cx));
                    }))
                };
                let menu = item(menu, system.clone(), "").separator();
                i18n::LANGUAGES.iter().fold(menu, |menu, &(code, name)| item(menu, name.into(), code))
            })
    }

    fn set_logo_theme(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let (db, prefs) = library(cx);
        if report(db.set_setting("logo_theme", &id.map_or(String::new(), |id| id.to_string())), window, cx).is_some() {
            prefs.update(cx, |p, cx| {
                p.logo_theme = id;
                cx.notify();
            });
        }
        cx.notify();
    }

    fn render_logo_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let prefs = library(cx).1.read(cx);
        let logo = prefs.logo();
        let themes: Vec<(i64, SharedString)> = prefs.themes.iter().map(|t| (t.id, t.name.clone().into())).collect();
        let current = logo.as_ref().map(|t| t.id);
        let entity = cx.entity().downgrade();
        let shown = logo.map_or(SharedString::from(t!("None")), |t| t.name.clone().into());
        picker("logo-theme", t!("Logo screen"), shown, parts::NORMAL, cx)
            .max_w(scaled(PICKER_W))
            .dropdown_menu(move |menu, _, _| {
                let item = |menu: PopupMenu, label: SharedString, id: Option<i64>| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).checked(current == id).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.set_logo_theme(id, window, cx));
                    }))
                };
                let menu = item(menu, t!("None").into(), None).separator();
                themes.iter().fold(menu, |menu, (id, name)| item(menu, name.clone(), Some(*id)))
            })
    }

    /// Only languages recognized on the device, so audio never leaves it.
    fn render_listener_language(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let saved = self.listener_locale.clone();
        let entity = cx.entity().downgrade();
        let shown = crate::platform::language_name(&saved);
        picker("listener-language", t!("Sermon Listener language"), shown, parts::NORMAL, cx)
            .max_w(scaled(PICKER_W))
            .dropdown_menu(move |menu, _, _| {
                // Asks the system about every language, so only when the menu opens.
                let locales = gpui_kit::component::speech::SystemRecognizer::supported_locales();
                if locales.is_empty() {
                    return menu.item(PopupMenuItem::new(t!("None on this Mac: add a dictation language")).disabled(true));
                }
                locales.iter().fold(menu, |menu, locale| {
                    let (tag, entity) = (locale.tag().to_string(), entity.clone());
                    let checked = tag.replace('_', "-").eq_ignore_ascii_case(&saved);
                    menu.item(PopupMenuItem::new(locale.name().clone()).checked(checked).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if report(library(cx).0.set_setting(LOCALE_SETTING, &tag), window, cx).is_some() {
                                this.listener_locale = tag.clone();
                            }
                            cx.notify();
                        });
                    }))
                })
            })
    }

    fn render_listener_input(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let saved = self.listener_input.clone();
        let entity = cx.entity().downgrade();
        let label = |name: &str| if name.is_empty() { t!("System default").into_owned() } else { name.to_string() };
        picker("listener-input", t!("Sermon Listener microphone"), label(&saved), parts::NORMAL, cx)
            .max_w(scaled(PICKER_W))
            .dropdown_menu(move |menu, _, _| {
                std::iter::once(String::new()).chain(crate::platform::microphones()).fold(menu, |menu, name| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label(&name)).checked(name == saved).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if report(library(cx).0.set_setting(INPUT_SETTING, &name), window, cx).is_some() {
                                this.listener_input = name.clone();
                            }
                            cx.notify();
                        });
                    }))
                })
            })
    }

    fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let appearance = self.appearance;
        let language = self.render_language_picker(cx);
        let tabs = segmented(
            "appearance",
            t!("Appearance"),
            &Appearance::ALL.map(Appearance::label),
            Appearance::ALL.iter().position(|a| *a == appearance).unwrap_or(0),
            cx.listener(|this, ix: &usize, window, cx| this.set_appearance(Appearance::ALL[*ix], window, cx)),
            cx,
        );
        let text_size = self.text_size;
        let sizes = segmented(
            "text-size",
            t!("Text size"),
            &TextSize::ALL.map(TextSize::label),
            TextSize::ALL.iter().position(|s| *s == text_size).unwrap_or(0),
            cx.listener(|this, ix: &usize, window, cx| this.set_text_size(TextSize::ALL[*ix], window, cx)),
            cx,
        );
        let background = self.background.as_ref().map(|b| b.rows(cx)).into_iter().flatten();
        page(
            "general",
            [
                group(
                    std::iter::once(
                        setting_row(t!("Appearance"), t!("How Worship Badi's own windows look. Slides use their theme."), tabs, cx)
                            .into_any_element(),
                    )
                    .chain(background),
                    cx,
                ).into_any_element(),
                group(
                    [
                        setting_row(
                            t!("Text size"),
                            t!("For Worship Badi's own windows. The output, the stage display and print stay the same."),
                            sizes,
                            cx,
                        )
                        .into_any_element(),
                        setting_row(
                            t!("Language"),
                            if crate::platform::MAC_CONVENTIONS {
                                t!("For menus, buttons and messages. Songs and Bible text are never translated. Open \
                                    and save panels follow the Mac's language.")
                            } else {
                                t!("For menus, buttons and messages. Songs and Bible text are never translated. Open \
                                    and save panels follow the system's language.")
                            },
                            language,
                            cx,
                        )
                        .into_any_element(),
                    ],
                    cx,
                ).into_any_element(),
                section(
                    t!("Song slides"),
                    group(
                        [
                            setting_row(
                                t!("Lines per slide"),
                                t!("Longer song slides are split evenly. 0 = no limit."),
                                number(&self.lines, t!("Lines per slide"), parts::NORMAL),
                                cx,
                            )
                            .into_any_element(),
                            setting_row(
                                t!("CCLI licence number"),
                                t!("Shown in the copyright line on each song's first slide."),
                                field(&self.ccli, t!("CCLI licence number"), parts::NORMAL).w(scaled(200.)),
                                cx,
                            )
                            .into_any_element(),
                        ],
                        cx,
                    ),
                    cx,
                ),
                section(t!("About"), group(about::rows(cx), cx), cx),
            ],
            cx,
        )
    }

    fn render_outputs(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let logo_picker = self.render_logo_picker(cx);
        let logo = group(
            [setting_row(
                t!("Logo screen"),
                t!("Press L, or click Logo in the toolbar, to fill the screen with this theme's background and no text. To show your church's logo, use it as the theme's background."),
                logo_picker,
                cx,
            )
            .into_any_element()],
            cx,
        );
        let under = [
            section(t!("Logo"), logo, cx),
            section(t!("Corner logo"), div().children(self.overlay.clone()), cx),
        ];
        let [list, looks] = outputs::render(window, cx);
        page("outputs", std::iter::once(list).chain(under).chain([looks]), cx)
    }

    fn render_listener(&self, cx: &mut Context<Self>) -> AnyElement {
        let (listener_language, listener_input) = (self.render_listener_language(cx), self.render_listener_input(cx));
        page(
            "listener",
            [
                section(
                    t!("Speech recognition"),
                    group(
                        [
                            setting_row(
                                t!("Language"),
                                t!("Recognized on this Mac only: audio never leaves it and nothing is recorded. The list shows the \
                                    dictation languages installed under System Settings → Keyboard → Dictation that work offline."),
                                listener_language,
                                cx,
                            )
                            .into_any_element(),
                            setting_row(
                                t!("Microphone"),
                                t!("The microphone for the Sermon Listener and captions. A change takes effect the next time you start listening."),
                                listener_input,
                                cx,
                            )
                            .into_any_element(),
                        ],
                        cx,
                    ),
                    cx,
                ),
                v_flex()
                    .gap_3()
                    .child(over_group(
                        Some(t!("Captions").into()),
                        Some(t!("Shows what the preacher says on the output as they speak. Turn captions on with ⇧⌘C or in the Listen tab. This Mac writes them automatically, so expect mistakes; nothing is recorded.").into()),
                        None,
                        cx,
                    ))
                    .children(self.captions.clone())
                    .into_any_element(),
            ],
            cx,
        )
    }
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsView {
    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = NAV.into_iter().filter(|(_, section)| shown(*section)).map(|(icon, section)| {
            let open = self.page == section;
            Button::new(("settings-nav", icon as usize))
                .ghost()
                .w_full()
                .h(scaled(parts::NORMAL))
                .px_3()
                .rounded(px(parts::RADIUS))
                .role(Role::Tab)
                .aria_selected(open)
                .accessibility_label(section.title())
                // Its fill stays while the pointer that picked it is still on it.
                .when(open, |b| b.selected(true).bg(look::palette(cx).selection))
                .child(
                    h_flex().w_full().gap_3().child(Icon::new(icon)).child(div().flex_1().min_w_0().truncate().typed(Type::Name).child(section.title())),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.show(section, window, cx)))
        });
        v_flex()
            .id("settings-nav")
            .role(Role::TabList)
            .aria_label(t!("Settings"))
            .gap_1()
            .children(items.collect::<Vec<_>>())
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::settings_fit(|fit| *fit = Default::default());
        let page = match self.page {
            Section::General => self.render_general(cx),
            Section::Outputs => self.render_outputs(window, cx),
            Section::Stage => page("stage", self.stage.clone().map(IntoElement::into_any_element), cx),
            Section::Listener => self.render_listener(cx),
            Section::Library => library::render(&self.backup_keep, cx),
            Section::Remote => remote::render(&self.remote_port, &self.church, cx),
            Section::Themes(_) => self.themes.clone().map_or_else(|| div().into_any_element(), |t| t.into_any_element()),
        };
        let themes = self.themes.clone().filter(|_| matches!(self.page, Section::Themes(_)));
        let whole = themes.as_ref().is_some_and(|themes| themes.read(cx).editing());
        let in_bar = themes.map(|themes| themes.update(cx, |themes, cx| themes.render_bar(cx)));
        let left = match crate::platform::MAC_CONVENTIONS && !window.is_fullscreen() {
            _ if !whole => sidebar_w(cx) + px(6.),
            true => px(92.),
            false => px(MARGIN + 6.),
        };
        let own_buttons = crate::platform::DRAWS_WINDOW_BUTTONS;
        v_flex()
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, window, _| window.remove_window()))
            .size_full()
            .relative()
            .text_color(cx.theme().foreground)
            .child(look::backdrop(cx))
            .child(
                look::parts::title_bar()
                    .h(px(TITLE_H))
                    .pl(left)
                    .pr(px(if own_buttons { 0. } else { MARGIN }))
                    // Laid over the bar, not in it: the kit's bar grows with a long theme name, past the window's edge.
                    .child(
                        h_flex()
                            .absolute()
                            .inset_0()
                            .when(own_buttons, |d| d.pr(px(look::parts::WINDOW_BUTTONS_W + MARGIN)))
                            .when(!whole, |d| d.child(page_title(self.page.title())))
                            .children(in_bar),
                    )
                    .children(look::parts::window_buttons(window, cx)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .when(!whole, |d| {
                        d.child(
                            div().flex_none().h_full().px(px(MARGIN)).pb(px(MARGIN)).child(
                                panel(cx).w(nav_w(cx)).h_full().p_2().child(self.render_sidebar(cx)),
                            ),
                        )
                    })
                    .child(div().flex_1().min_w_0().h_full().when(whole, |d| d.pb(px(MARGIN))).child(page)),
            )
    }
}

fn page_title(name: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().typed(Type::Title).child(as_heading(name.into(), 1))
}

/// Its `children`, scrolled so that the control Tab reaches is in view.
fn page(id: &'static str, children: impl IntoIterator<Item = AnyElement>, cx: &App) -> AnyElement {
    let list = v_flex().w_full().gap(px(MARGIN)).children(children);
    scrolled(id, list, cx)
}

/// Down to the window's bottom edge, fading out there and at the top while there is more.
fn scrolled(id: &'static str, list: Div, cx: &App) -> AnyElement {
    let whole = Rc::new(Cell::new(Bounds::default()));
    let seen = whole.clone();
    let measure = canvas(move |bounds, _, _| seen.set(bounds), |_, _, _, _| {}).absolute().inset_0();
    let list = div().w_full().flex_none().pr(px(MARGIN + 2.)).pb(px(MARGIN)).child(list.relative().child(measure));
    div()
        .size_full()
        .relative()
        .child(div().size_full().child(list).overflow_y_scrollbar().id(id))
        .children(look::fades(px(24.), whole, cx).map(|fade| fade.right(px(MARGIN))))
        .into_any_element()
}

fn section(title: impl Into<SharedString>, body: impl IntoElement, cx: &App) -> AnyElement {
    let title = title.into();
    v_flex().id(title.clone()).gap_3().child(over_group(Some(title), None, None, cx)).child(body).into_any_element()
}

fn over_group(title: Option<SharedString>, help: Option<SharedString>, add: Option<AnyElement>, cx: &App) -> Div {
    let texts = v_flex()
        .flex_1()
        .min_w(scaled(300.))
        .gap_1()
        .children(title.map(|title| heading(title)))
        .children(help.map(|help| div().typed(Type::Small).text_color(look::secondary(false, cx)).child(words(help))));
    h_flex().pt_1().px_2().gap_x_5().gap_y_2().flex_wrap().items_end().child(texts).children(add)
}

fn about(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div().px_5().py_3().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(words(text)).into_any_element()
}

/// `row`, which tells the QA channel how far one of its children is past its ends.
fn in_card(row: Div) -> Div {
    if !crate::qa::on() {
        return row;
    }
    // The last child, as large as the row.
    let whole = canvas(|_, _, _| {}, |_, _, _, _| {}).absolute().inset_0();
    row.relative().child(whole).on_children_prepainted(|bounds, _, _| {
        let Some((row, children)) = bounds.split_last() else { return };
        let over = children.iter().map(|b| (b.right() - row.right()).max(row.left() - b.left())).fold(px(0.), Pixels::max);
        crate::qa::settings_fit(|fit| fit.card_over = fit.card_over.max(f32::from(over)));
    })
}

/// The least a `parts::slider` needs: a track one can aim at, and its value.
fn slider_least(cx: &App) -> Pixels {
    px(76. + 12.) + scaled_px(54., cx)
}

fn group(rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let border = cx.theme().border;
    v_flex()
        .rounded(parts::GROUP)
        .border_1()
        .border_color(border)
        .bg(look::palette(cx).panel)
        .children(rows.into_iter().enumerate().map(|(i, row)| div().when(i > 0, |d| d.border_t_1().border_color(border)).child(row)))
}

fn setting_row(title: impl Into<SharedString>, help: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    in_card(
        h_flex()
            .flex_wrap()
            .px_5()
            .py_3()
            .gap_x_5()
            .gap_y_2()
            .child(row_title(title, help, cx).flex_1().min_w(scaled(180.)))
            .child(control),
    )
}

/// Fixed pairs of colours to choose from, each shown by letters in it: a name, the background and the letters.
fn swatches<const N: usize>(
    id: &'static str,
    label: impl Into<SharedString>,
    colors: [(SharedString, u32, u32); N],
    chosen: usize,
    on_click: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Stateful<Div> {
    let swatch = |(ix, (name, background, letters)): (usize, (SharedString, u32, u32))| {
        let on_click = on_click.clone();
        let button = tiles::choice((id, ix), name.clone(), ix == chosen, cx)
            .w(scaled(74.))
            .h(scaled(SWATCH_H))
            .border_1()
            .border_color(cx.theme().border)
            .bg(rgb(background))
            .child(div().typed(Type::Heading).text_color(rgb(letters)).child("Aa"))
            .on_click(move |_, window, cx| on_click(ix, window, cx));
        v_flex().items_center().gap_2().child(button).child(div().typed(Type::Label).child(name))
    };
    h_flex().id(id).role(Role::RadioGroup).aria_label(label).flex_none().items_start().gap_3().children(colors.into_iter().enumerate().map(swatch))
}

fn row_title(title: impl Into<SharedString>, help: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .min_w_0()
        .gap_1()
        .child(div().typed(Type::Name).child(words(title)))
        .child(div().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(words(help)))
}

#[cfg(test)]
mod tests {
    use super::{Appearance, TextSize, Type, Unsaved, look, parse_lines, scaled, write_unsaved};
    use crate::db::Db;
    use crate::library::Prefs;
    use gpui_kit::px;

    #[test]
    fn no_text_is_under_ten_points() {
        let small = f32::from(TextSize::Small.rem()) / 16.;
        for what in Type::ALL {
            assert!(what.size() * small >= 10., "{what:?} is {} points at Small", what.size() * small);
        }
    }

    #[test]
    fn a_held_write_skips_a_deleted_theme_and_keeps_what_failed() -> anyhow::Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-held-test-{}.db", std::process::id()));
        let db = Db::open(&path)?;
        let mut p = Prefs::load(&db)?;
        let id = p.themes[0].id;
        std::sync::Arc::make_mut(&mut p.themes[0]).name = "Dragged".into();
        let (failed, result) = write_unsaved(&db, &p, look::Look::default(), vec![Unsaved::Theme(-1), Unsaved::Theme(id), Unsaved::Overlay]);
        assert!(failed.is_empty() && result.is_ok());
        assert_eq!(Prefs::load(&db)?.themes.iter().find(|t| t.id == id).map(|t| t.name.as_str()), Some("Dragged"));

        // A connection that can't write: every item fails and is given back, the deleted theme still skipped.
        let read_only = Db::open_read_only(&path)?;
        let (failed, result) = write_unsaved(&read_only, &p, look::Look::default(), vec![Unsaved::Theme(-1), Unsaved::Theme(id), Unsaved::Captions]);
        assert!(failed == [Unsaved::Theme(id), Unsaved::Captions] && result.is_err());
        drop((read_only, db));
        for end in ["", "-wal", "-shm"] {
            _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn lines_per_slide_input() {
        assert_eq!(parse_lines(" 4 "), Some(4));
        assert_eq!(parse_lines("0"), Some(0));
        assert_eq!(parse_lines("99"), Some(20));
        assert_eq!(parse_lines(""), None);
        assert_eq!(parse_lines("-1"), None);
    }

    #[test]
    fn text_size_setting_round_trips() {
        for s in TextSize::ALL {
            assert_eq!(TextSize::parse(Some(s.key()), 1.), s);
        }
        assert_eq!(TextSize::parse(None, 1.), TextSize::Normal);
        assert_eq!([TextSize::parse(None, 1.5), TextSize::parse(None, 0.85)], [TextSize::Large, TextSize::Small]);
        assert_eq!(TextSize::parse(Some("normal"), 2.), TextSize::Normal);
        assert_eq!(TextSize::parse(Some("huge"), 1.), TextSize::Normal);
    }

    #[test]
    fn fixed_sizes_are_theirs_at_normal_and_follow_small_and_large() {
        for pt in [10., 47.5, 340.] {
            assert_eq!(scaled(pt).to_pixels(TextSize::Small.rem()), px(pt * 0.875));
            assert_eq!(scaled(pt).to_pixels(TextSize::Normal.rem()), px(pt));
            assert_eq!(scaled(pt).to_pixels(TextSize::Large.rem()), px(pt * 1.25));
        }
    }

    #[test]
    fn appearance_setting_round_trips() {
        for a in Appearance::ALL {
            assert_eq!(Appearance::parse(Some(a.key())), a);
        }
        assert_eq!(Appearance::parse(None), Appearance::Dark);
        assert_eq!(Appearance::parse(Some("sepia")), Appearance::Dark);
    }
}
