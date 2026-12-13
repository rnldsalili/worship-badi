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
mod inbox;
mod layers;
mod library;
mod listener;
mod media;
mod operator;
mod output;
mod outputs;
mod package;
mod platform;
mod settings;
mod song;
mod songfile;
mod songimport;
mod theme;
// AVFoundation on macOS, Media Foundation on Windows; elsewhere videos draw black (docs/agents/platform.md).
#[cfg_attr(target_os = "windows", path = "video_windows.rs")]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), path = "video_none.rs")]
mod video;
// The Windows backend's arithmetic, tested on every system (on Windows inside video_windows.rs).
#[cfg(all(test, not(target_os = "windows")))]
mod video_frame;

use gpui_kit::*;

actions!(app, [Quit]);

fn main() -> anyhow::Result<()> {
    // WORSHIP_BADI_DB points at another library, e.g. for testing.
    let path = match std::env::var_os("WORSHIP_BADI_DB") {
        Some(p) => p.into(),
        // Application Support on macOS; on Windows the local AppData, not the roaming profile.
        None => dirs::data_local_dir()
            .ok_or_else(|| anyhow::anyhow!("no data directory"))?
            .join("worship-badi/library.db"),
    };
    diag::init(path.parent().unwrap_or(std::path::Path::new(".")));
    // A restore chosen in Settings goes in now, while nothing has the library open.
    if let Err(e) = backup::apply_staged(&path) {
        log::error!("can't restore the backup, keeping the current library: {e:#}");
    }
    let db = db::Db::open(&path).inspect_err(|e| log::error!("can't open the library {}: {e:#}", path.display()))?;
    let db = std::rc::Rc::new(db);
    let prefs = library::Prefs::load(&db)?;

    // worshipbadi:// URLs can arrive before the operator window exists: they wait in the channel.
    let (url_tx, mut url_rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    app.on_open_urls(move |urls| _ = url_tx.unbounded_send(urls));
    app.run(move |cx| {
        gpui_kit::init(cx);
        let prefs = cx.new(|_| prefs);
        cx.set_global(library::Library { db: db.clone(), prefs });
        settings::apply_appearance(None, cx);
        operator::bind_keys(cx);
        settings::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        i18n::apply(cx);

        // The operator's toolbar is its title bar (`TitleBar` in `render_toolbar`), with the traffic lights inset.
        use gpui_kit::component::TitleBar;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Worship Badi".into()), ..TitleBar::title_bar_options() }),
            window_min_size: Some(size(px(980.), px(600.))),
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            settings::follow_system_appearance(window);
            settings::start_auto_backups(window.window_handle(), cx);
            inbox::start(window.window_handle(), cx);
            cx.new(|cx| operator::Operator::new(db, window, cx))
        });
        cx.spawn(async move |cx| {
            use futures::StreamExt as _;
            let (window, operator) = match opened.await {
                Ok(opened) => opened,
                Err(e) => return log::error!("{e:#}"),
            };
            while let Some(urls) = url_rx.next().await {
                for url in urls {
                    _ = window.update(cx, |_, window, cx| operator.update(cx, |op, cx| op.open_url(&url, window, cx)));
                }
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}

/// The menu bar, in the language showing; `i18n::apply` sets it again when the language changes.
fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Worship Badi").items([
            MenuItem::action(t!("Settings…"), settings::ShowSettings),
            MenuItem::separator(),
            MenuItem::action(t!("Quit"), Quit),
        ]),
        // The operator handles it: greyed out while another window is in front.
        Menu::new(t!("Help")).items([MenuItem::action(t!("Keyboard Shortcuts"), operator::ShowShortcuts)]),
    ]
}
