// No console window behind a released Windows app; debug builds keep it for the logs.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#[macro_use]
extern crate rust_i18n;

rust_i18n::i18n!("locales", fallback = "en");

// First, so its `tk!` macro is in scope in every module below.
#[macro_use]
mod i18n;
mod backup;
mod bible;
mod chords;
mod command_url;
mod db;
mod deck;
mod diag;
mod duplicates;
mod find;
mod inbox;
mod layers;
mod library;
mod listener;
mod look;
mod media;
mod operator;
mod output;
mod outputs;
mod package;
#[cfg(test)]
mod listener_eval;
#[cfg(test)]
mod perf;
mod platform;
mod qa;
mod remote;
mod restore;
mod settings;
mod song;
mod songfile;
mod songimport;
mod theme;
#[cfg_attr(target_os = "windows", path = "video_windows.rs")]
#[cfg_attr(target_os = "linux", path = "video_linux.rs")]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), path = "video_none.rs")]
mod video;
// The video backends' shared arithmetic, tested on every system (inside the backend where there is one).
#[cfg(all(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
mod video_frame;

use gpui_kit::*;

actions!(app, [Quit]);

// The icons gpui-kit's default set lacks. A missing icon draws nothing and logs nothing; the test below catches it.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        CircleStop, Clock, Ear, FileUp, Heading, Image, ImageOff, Images, Languages, LayoutGrid, List, ListOrdered,
        ListPlus, Lock, LockOpen, Megaphone, MessageSquareText, Monitor, MonitorOff, MonitorPlay, MonitorSmartphone,
        MonitorSpeaker, Music, Pencil, Presentation, Save, Sparkles, StickyNote, Timer, TimerReset, Trash, Volume2,
        VolumeX, X,
    ]
);

/// In place of gpui-kit's whole catalog (1,830 icons, ~60 used).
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
    let qa = qa::from_env();
    let front = qa.as_ref().is_none_or(|qa| qa.front);
    let path = match std::env::var_os("WORSHIP_BADI_DB") {
        Some(p) => p.into(),
        // Application Support on macOS; on Windows the local AppData, not the roaming profile; on Linux
        // $XDG_DATA_HOME, else ~/.local/share.
        None => dirs::data_local_dir()
            .ok_or_else(|| anyhow::anyhow!("no data directory"))?
            .join("worship-badi/library.db"),
    };
    platform::wait_for_the_one_before();
    // Before anything that can fail, so even a library that won't open leaves its reason in errors.log.
    diag::init(path.parent().unwrap_or(std::path::Path::new(".")));
    // worshipbadi:// URLs and opened service packages can arrive before the operator window exists: they wait in
    // the channel.
    let (url_tx, mut url_rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    // One running copy per library, claimed before anything opens it.
    let urls = command_url::urls_in_args(std::env::args_os().skip(1));
    if !platform::claim_instance(&path, &urls, url_tx.clone()) {
        return Ok(());
    }
    if !urls.is_empty() {
        _ = url_tx.unbounded_send(urls);
    }
    platform::warm_up();
    // A restore chosen in Settings goes in now, while nothing has the library open: an earlier open could
    // leave a -wal file that corrupts the restored database.
    let (library, restore_failed) = match backup::apply_staged(&path) {
        Ok(aside) => (backup::open_library(&path, aside.is_some()), false),
        Err(e) if e.is::<backup::HalfRestored>() => (Err(e), false),
        Err(e) => {
            log::error!("can't restore the backup, keeping the current library: {e:#}");
            (backup::open_library(&path, false), true)
        }
    };
    let opened = library
        .and_then(|db| Ok((library::Prefs::load(&db)?, look::FirstPicture::read(&db), db)));
    let app = platform::application().with_assets(AppAssets);
    let (prefs, picture, db) = match opened {
        Ok((prefs, picture, db)) => {
            if let Err(e) = db.purge_deleted_songs() {
                log::error!("can't forget old deleted songs: {e:#}");
            }
            (prefs, picture, std::rc::Rc::new(db))
        }
        Err(e) => {
            log::error!("can't open the library {}: {e:#}", path.display());
            app.run(move |cx| {
                take_launches(url_tx, cx);
                show_startup_error(&e, restore_failed, &path, url_rx, qa, cx)
            });
            return Ok(());
        }
    };
    let links = url_tx.clone();
    app.on_open_urls(move |urls| _ = url_tx.unbounded_send(urls));
    app.run(move |cx| {
        take_launches(links, cx);
        look::init_kit(cx);
        let prefs = cx.new(|_| prefs);
        cx.set_global(library::Library { db: db.clone(), prefs });
        settings::init_look(picture, cx);
        settings::apply_text_size(cx);
        look::double_click::init(cx);
        operator::bind_keys(cx);
        settings::init(cx);
        bind_quit(cx);
        // Runs after GPUI clears its windows and before the Wayland display drops. `finish_quit` may block past GPUI's
        // 200 ms SHUTDOWN_TIMEOUT (Linux) or end the process (Windows), so other `on_app_quit` handlers must do their
        // work before they return their future.
        cx.on_app_quit(|_| async { platform::finish_quit() }).detach();
        i18n::apply(cx);
        // Where the player is loaded at run time (Linux's GStreamer, which may first scan its plugins for
        // seconds after a system upgrade), load it now, off the main thread, not when the first video draws.
        cx.background_spawn(async { _ = platform::video_plays() }).detach();

        use gpui_kit::component::TitleBar;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
            titlebar: Some(TitlebarOptions {
                title: Some("Worship Badi".into()),
                traffic_light_position: Some(operator::WINDOW_BUTTONS),
                ..TitleBar::title_bar_options()
            }),
            window_min_size: Some(size(px(980.), px(600.))),
            app_id: Some(APP_ID.into()),
            // A driven app kept behind must not ask for the keyboard: Windows gives it to a new window that does.
            focus: front,
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            settings::follow_system_appearance(window);
            platform::mend_window_menu(window);
            cx.set_global(library::OperatorWindow(window.window_handle()));
            let operator = cx.new(|cx| operator::Operator::new(db, window, cx));
            look::first_picture(cx);
            inbox::start(window.window_handle(), operator.downgrade(), cx);
            settings::set_operator(operator.downgrade(), cx);
            operator.update(cx, |_, cx| settings::follow_system_settings(window, cx));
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
            if restore_failed {
                _ = window.update(cx, |_, window, cx| look::notice::Notice::error(restore_failed_text()).stays().show(window, cx));
            }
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
    platform::end_process();
    Ok(())
}

/// What later launches ask for (`platform::claim_instance`), taken only while the channel is open.
struct Launches(futures::channel::mpsc::UnboundedSender<Vec<String>>);

impl Global for Launches {}

fn take_launches(links: futures::channel::mpsc::UnboundedSender<Vec<String>>, cx: &mut App) {
    cx.set_global(Launches(links));
    // Where the system ends the app.
    cx.on_app_quit(|cx| {
        refuse_launches(cx);
        async {}
    })
    .detach();
}

/// Opened again while it still quits, the app must open: that launch then waits for this process to end.
fn refuse_launches(cx: &App) {
    if let Some(launches) = cx.try_global::<Launches>() {
        launches.0.close_channel();
    }
}

/// Not `cx.quit()` alone: Windows may get to it, and to the `on_app_quit` handlers, much later.
fn quit(cx: &mut App) {
    refuse_launches(cx);
    cx.quit();
}

/// The Quit action, and ⌘Q on the Mac only: elsewhere the window's close button and Alt+F4 quit, and Ctrl+Q
/// sits too near Ctrl+W and Ctrl+A to risk dropping the projector mid-service.
fn bind_quit(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit(cx));
    if platform::MAC_CONVENTIONS {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    }
}

/// Without it the app would end with the reason only in the log.
fn show_startup_error(
    e: &anyhow::Error,
    restore_failed: bool,
    path: &std::path::Path,
    mut urls: futures::channel::mpsc::UnboundedReceiver<Vec<String>>,
    qa: Option<qa::Qa>,
    cx: &mut App,
) {
    use gpui_kit::component::ActiveTheme as _;
    rust_i18n::set_locale(i18n::system_language());
    let backups = backup::own_backups(path);
    let dir = path.parent().unwrap_or(std::path::Path::new("")).to_path_buf();
    let restore = backup::restore_helps(e).then(|| restore::Restore { dir, start: backups.clone(), running: false });
    let (summary, technical) = if e.downcast_ref::<db::NewerLibrary>().is_some() {
        (
            t!("It was saved by a newer version of Worship Badi. Install that version or a later one to open it. Your library hasn't been changed.").into_owned(),
            None,
        )
    } else if let Some(half) = e.downcast_ref::<backup::HalfRestored>() {
        (
            t!("A restore stopped halfway, but nothing was deleted. Restart the computer, then open Worship Badi again to finish it. Until then your library's files are in %{folder} and %{aside}.",
                folder = path.parent().unwrap_or(path).display(), aside = half.aside.display()).into_owned(),
            Some(format!("{e:#}")),
        )
    } else {
        let folder = path.parent().unwrap_or(path).display();
        (
            match restore {
                Some(_) => t!("Restart the computer and try again. If it still doesn't open, restore a backup, or share the details below with whoever helps you."),
                None => t!("Restart the computer and try again. If it still doesn't open, share the details below with whoever helps you."),
            }
            .into_owned(),
            Some(t!("Library folder: %{folder}\nDetails: %{error}", folder = folder, error = format!("{e:#}")).into_owned()),
        )
    };
    let summary = if restore_failed { format!("{}\n\n{summary}", restore_failed_text()) } else { summary };
    let summary = match backups {
        Some(backups) => format!("{summary}\n\n{}", t!("Backups of your library are in %{folder}.", folder = backups.display())),
        None => summary,
    };
    gpui_kit::init(cx);
    gpui_kit::component::Theme::change(cx.window_appearance(), None, cx);
    look::notice::place(cx.theme().font_size, cx);
    // Clear of the buttons.
    gpui_kit::component::Theme::global_mut(cx).notification.margins.bottom = px(72.);
    look::double_click::init(cx);
    look::dialog::bind_keys(cx);
    cx.on_window_closed(|cx, _| quit(cx)).detach();
    bind_quit(cx);
    cx.set_menus(vec![Menu::new("Worship Badi").items([MenuItem::action(t!("Quit"), Quit)])]);
    let front = !qa::behind();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(560.), px(460.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Worship Badi".into()), ..Default::default() }),
        window_min_size: Some(size(px(560.), px(320.))),
        app_id: Some(APP_ID.into()),
        focus: front,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        if let Some(qa) = qa {
            qa.start_without_library(restore.clone(), window);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.new(|_| StartupError { summary: summary.into(), technical: technical.map(Into::into), copied: false, restore, focus })
    });
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        let window = match opened.await {
            Ok((window, _)) => window,
            Err(e) => {
                log::error!("can't show the startup error: {e:#}");
                return cx.update(quit);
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

fn restore_failed_text() -> String {
    t!("The restore didn't work, so your library is as it was before. The backup file is still there: you can try again.").into_owned()
}

struct StartupError {
    summary: SharedString,
    technical: Option<SharedString>,
    copied: bool,
    /// None where a backup wouldn't help.
    restore: Option<restore::Restore>,
    /// With nothing focused no key is heard let go, and a question's next Enter would count as held down.
    focus: FocusHandle,
}

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use crate::look::parts::{Type, Typed};
        use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
        let copy = self.technical.clone().map(|details| {
            let label = if self.copied { t!("Copied") } else { t!("Copy details") };
            crate::look::parts::pill(Button::new("copy-details"), true).label(label).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(details.to_string()));
                    this.copied = true;
                    cx.notify();
                },
            ))
        });
        let restore = self.restore.clone().map(|restore| {
            crate::look::parts::pill(Button::new("restore"), true)
                .label(t!("Restore from backup…"))
                .on_click(move |_, window, cx| restore.clone().choose(window, cx))
        });
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .p_6()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().typed(Type::Title).child(t!("Worship Badi can't open your library")))
            // Scrolls, so a long error never pushes Quit out of the window.
            .child(
                v_flex()
                    .id("detail")
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .overflow_y_scroll()
                    .child(div().typed(Type::Body).child(self.summary.clone()))
                    .children(self.technical.clone().map(|text| {
                        div().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(text)
                    })),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .children(copy)
                    .children(restore)
                    .child(crate::look::parts::pill(Button::new("quit"), true).primary().label(t!("Quit")).on_click(|_, _, cx| quit(cx))),
            )
    }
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
