// No console window behind a released Windows app; debug builds keep it for the logs.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#[macro_use]
extern crate rust_i18n;

// Every file in locales/ (docs/agents/i18n.md); a key missing in one language shows its English.
rust_i18n::i18n!("locales", fallback = "en");

// First, so its `tk!` macro is in scope in every module below.
#[macro_use]
mod i18n;
mod backup;
mod bible;
mod chords;
mod command_url;
mod db;
mod diag;
mod duplicates;
mod find;
mod inbox;
mod layers;
mod library;
mod listener;
mod media;
mod operator;
mod output;
mod outputs;
mod package;
// Benchmarks, ignored by a plain `cargo test` (docs/agents/development.md).
#[cfg(test)]
mod listener_eval;
#[cfg(test)]
mod perf;
mod platform;
mod qa;
mod remote;
mod samples;
mod settings;
mod song;
mod songfile;
mod songimport;
mod theme;
// AVFoundation on macOS, Media Foundation on Windows, GStreamer on Linux; elsewhere videos draw black
// (docs/agents/platform.md).
#[cfg_attr(target_os = "windows", path = "video_windows.rs")]
#[cfg_attr(target_os = "linux", path = "video_linux.rs")]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), path = "video_none.rs")]
mod video;
// The video backends' shared arithmetic, tested on every system (inside the backend where there is one).
#[cfg(all(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
mod video_frame;

use gpui_kit::*;

actions!(app, [Quit]);

// The icons the app names that gpui-kit's default set (`Assets`, all its components use) lacks. A
// missing icon draws nothing and logs nothing; the test below fails for an `IconName` variant named in
// src/ that neither has, so add it here.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        BookMarked, Clock, Ear, FileUp, Film, Heading, Image, ImageOff, Images, Languages, LayoutGrid, List, ListOrdered,
        ListPlus, Lock, LockOpen, Megaphone, MessageSquareText, Monitor, MonitorOff, MonitorPlay, MonitorSmartphone,
        MonitorSpeaker, Music, Pencil, Presentation, Save, StickyNote, Timer, TimerReset, Trash, Volume2, X,
    ]
);

/// gpui-kit's default icons and `ExtraIcons`, in place of its whole catalog (1,830 icons, ~60 used).
struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        Ok(paths)
    }
}

/// The app's id where the desktop asks for one (Wayland's app id, which names its `.desktop` file and lets a
/// later launch bring the window forward); the same as the Mac bundle id.
pub const APP_ID: &str = "org.worshipbadi.WorshipBadi";

fn main() -> anyhow::Result<()> {
    // WORSHIP_BADI_QA names a folder: a test driver runs the app through files in it (`qa`). Unset: nothing.
    let qa = qa::from_env();
    // A driven app stays behind what its user is working in, unless the driver wants it in front.
    let front = qa.as_ref().is_none_or(|qa| qa.front);
    // WORSHIP_BADI_DB points at another library, e.g. for testing.
    let path = match std::env::var_os("WORSHIP_BADI_DB") {
        Some(p) => p.into(),
        // Application Support on macOS; on Windows the local AppData, not the roaming profile; on Linux
        // $XDG_DATA_HOME, else ~/.local/share.
        None => dirs::data_local_dir()
            .ok_or_else(|| anyhow::anyhow!("no data directory"))?
            .join("worship-badi/library.db"),
    };
    diag::init(path.parent().unwrap_or(std::path::Path::new(".")));
    // worshipbadi:// URLs and opened service packages can arrive before the operator window exists: they wait in
    // the channel.
    let (url_tx, mut url_rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    // One running copy per library, claimed before anything opens it. Windows and Linux pass a clicked
    // link or file as an argument; when a copy already runs, it gets it and this process ends.
    let urls = command_url::urls_in_args(std::env::args_os().skip(1));
    if !platform::claim_instance(&path, &urls, url_tx.clone()) {
        return Ok(());
    }
    if !urls.is_empty() {
        _ = url_tx.unbounded_send(urls);
    }
    // A restore chosen in Settings goes in now, while nothing has the library open.
    let restored = backup::apply_staged(&path).unwrap_or_else(|e| {
        log::error!("can't restore the backup, keeping the current library: {e:#}");
        None
    });
    let opened = backup::open_library(&path, restored.is_some()).and_then(|db| Ok((library::Prefs::load(&db)?, db)));
    let app = gpui_kit::application().with_assets(AppAssets);
    let (prefs, db) = match opened {
        Ok((prefs, db)) => {
            if let Err(e) = db.purge_deleted_songs() {
                log::error!("can't forget old deleted songs: {e:#}");
            }
            (prefs, std::rc::Rc::new(db))
        }
        Err(e) => {
            log::error!("can't open the library {}: {e:#}", path.display());
            app.run(move |cx| show_startup_error(&e, &path, url_rx, cx));
            return Ok(());
        }
    };
    app.on_open_urls(move |urls| _ = url_tx.unbounded_send(urls));
    app.run(move |cx| {
        gpui_kit::init(cx);
        let prefs = cx.new(|_| prefs);
        cx.set_global(library::Library { db: db.clone(), prefs });
        settings::apply_appearance(None, cx);
        settings::apply_text_size(cx);
        // Not at the top right, the kit's place for them: the LIVE preview is there.
        gpui_kit::component::Theme::global_mut(cx).notification.placement = gpui_kit::Anchor::BottomCenter;
        operator::bind_keys(cx);
        settings::init(cx);
        bind_quit(cx);
        // Runs after GPUI clears its windows and before the Wayland display drops (`finish_quit` blocks past
        // GPUI's 200 ms SHUTDOWN_TIMEOUT on Linux, so other `on_app_quit` handlers must stay ready on first poll).
        cx.on_app_quit(|_| async { platform::finish_quit() }).detach();
        i18n::apply(cx);
        // Where the player is loaded at run time (Linux's GStreamer, which may first scan its plugins for
        // seconds after a system upgrade), load it now, off the main thread, not when the first video draws.
        cx.background_spawn(async { _ = platform::video_plays() }).detach();

        // The operator's toolbar is its title bar (`TitleBar` in `render_toolbar`), with the traffic lights inset.
        use gpui_kit::component::TitleBar;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Worship Badi".into()), ..TitleBar::title_bar_options() }),
            window_min_size: Some(size(px(980.), px(600.))),
            app_id: Some(APP_ID.into()),
            // A driven app kept behind must not ask for the keyboard: Windows gives it to a new window that does.
            focus: front,
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            settings::follow_system_appearance(window);
            inbox::start(window.window_handle(), cx);
            cx.set_global(library::OperatorWindow(window.window_handle()));
            let operator = cx.new(|cx| operator::Operator::new(db, window, cx));
            // Not for a driven app: its library may be a copy of a real one, still naming that one's backup folder.
            if qa.is_none() {
                settings::start_auto_backups(window.window_handle(), operator.downgrade(), cx);
            }
            if let Some(qa) = qa {
                qa.start(&operator, window);
            }
            operator
        });
        cx.spawn(async move |cx| {
            use futures::StreamExt as _;
            let (window, operator) = match opened.await {
                // Weak: closing the operator window must release it, and its release quits the app.
                Ok((window, operator)) => (window, operator.downgrade()),
                Err(e) => return log::error!("{e:#}"),
            };
            while let Some(urls) = url_rx.next().await {
                _ = window.update(cx, |_, window, cx| {
                    // Another launch asking for the window (Windows and Linux, `platform::claim_instance`).
                    if urls.is_empty() {
                        window.activate_window();
                    }
                    for url in urls {
                        _ = operator.update(cx, |op, cx| op.open_url(&url, window, cx));
                    }
                });
            }
        })
        .detach();
        if front {
            cx.activate(true);
        }
    });
    Ok(())
}

/// The Quit action, and ⌘Q on the Mac only: elsewhere the window's close button and Alt+F4 quit, and Ctrl+Q
/// sits too near Ctrl+W and Ctrl+A to risk dropping the projector mid-service.
fn bind_quit(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    if platform::MAC_CONVENTIONS {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    }
}

/// In place of the operator when the library at `path` can't be opened: why, in the system's language,
/// and Quit. Without it the app would end with the reason only in the log. `urls` are later launches'
/// (`platform::claim_instance`): they bring this window forward.
fn show_startup_error(
    e: &anyhow::Error,
    path: &std::path::Path,
    mut urls: futures::channel::mpsc::UnboundedReceiver<Vec<String>>,
    cx: &mut App,
) {
    rust_i18n::set_locale(i18n::system_language());
    let detail = if e.downcast_ref::<db::NewerLibrary>().is_some() {
        t!("It was saved by a newer version of Worship Badi. Install that version or a later one to open it. Your library hasn't been changed.")
    } else {
        let folder = path.parent().unwrap_or(path).display();
        t!("Your library is in %{folder}. The error was: %{error}", folder = folder, error = format!("{e:#}"))
    };
    let detail = match backup::own_backups(path) {
        Some(backups) => format!("{detail}\n\n{}", t!("Backups of your library are in %{folder}.", folder = backups.display())),
        None => detail.into_owned(),
    };
    gpui_kit::init(cx);
    gpui_kit::component::Theme::change(cx.window_appearance(), None, cx);
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    bind_quit(cx);
    cx.set_menus(vec![Menu::new("Worship Badi").items([MenuItem::action(t!("Quit"), Quit)])]);
    // A driven app kept behind its user's windows shows this without asking for the keyboard, like the operator.
    let front = !qa::behind();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(520.), px(240.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Worship Badi".into()), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        focus: front,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| StartupError(detail.into())));
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        let window = match opened.await {
            Ok((window, _)) => window,
            Err(e) => {
                log::error!("can't show the startup error: {e:#}");
                return cx.update(|cx| cx.quit());
            }
        };
        while urls.next().await.is_some() {
            _ = window.update(cx, |_, window, _| window.activate_window());
        }
    })
    .detach();
    if front {
        cx.activate(true);
    }
}

struct StartupError(SharedString);

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().text_lg().font_semibold().child(t!("Worship Badi can't open your library")))
            // Scrolls, so a long error never pushes Quit out of the window.
            .child(div().id("detail").flex_1().min_h_0().overflow_y_scroll().text_sm().child(self.0.clone()))
            .child(
                h_flex()
                    .justify_end()
                    .child(Button::new("quit").primary().label(t!("Quit")).on_click(|_, _, cx| cx.quit())),
            )
    }
}

/// The menu bar, in the language showing; `i18n::apply` sets it again when the language changes.
fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Worship Badi").items([
            MenuItem::action(t!("Settings…"), settings::ShowSettings),
            // The operator handles it: greyed out while another window is in front (Settings has its own button).
            MenuItem::action(t!("Connect a Phone or Screen…"), operator::ConnectDevices),
            MenuItem::separator(),
            MenuItem::action(t!("Quit"), Quit),
        ]),
        // The operator handles it: greyed out while another window is in front.
        Menu::new(t!("Help")).items([MenuItem::action(t!("Keyboard Shortcuts"), operator::ShowShortcuts)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::{AppAssets, ExtraIcons};
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName;
    use std::collections::HashSet;
    use std::path::Path;

    fn sources(dir: &Path, text: &mut String) {
        for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if path.is_dir() {
                sources(&path, text);
            } else if path.extension().is_some_and(|e| e == "rs") {
                text.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }

    /// Every icon src/ names loads from `AppAssets`, and every one in `ExtraIcons` is named.
    #[test]
    fn every_icon_the_app_names_is_embedded() {
        let mut text = String::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut text);
        fn word(s: &str) -> Option<&str> {
            s.split(|c: char| !c.is_ascii_alphanumeric()).next()
        }
        let named: HashSet<&str> = text.split("IconName::").skip(1).filter_map(word).collect();
        let used: Vec<IconName> = IconName::ALL.iter().copied().filter(|i| named.contains(&*format!("{i:?}"))).collect();
        assert!(used.len() > 40, "the scan found {used:?}");
        for icon in &used {
            let loaded = AppAssets.load(&icon.path());
            assert!(matches!(loaded, Ok(Some(_))), "IconName::{icon:?} isn't embedded: add it to ExtraIcons in main.rs");
        }
        for path in ExtraIcons.list("").unwrap() {
            assert!(used.iter().any(|i| i.path() == path), "{path} is in ExtraIcons but src/ never names it");
        }
    }
}
