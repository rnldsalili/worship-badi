mod backup;
mod bible;
mod db;
mod diag;
mod library;
mod operator;
mod output;
mod settings;
mod song;
mod songfile;
mod theme;
mod video;

use gpui_kit::*;

actions!(app, [Quit]);

fn main() -> anyhow::Result<()> {
    // WORSHIP_BADI_DB points at another library, e.g. for testing.
    let path = match std::env::var_os("WORSHIP_BADI_DB") {
        Some(p) => p.into(),
        None => dirs::data_dir()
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

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        let prefs = cx.new(|_| prefs);
        cx.set_global(library::Library { db: db.clone(), prefs });
        settings::apply_appearance(None, cx);
        operator::bind_keys(cx);
        settings::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus(vec![Menu::new("Worship Badi").items([
            MenuItem::action("Settings…", settings::ShowSettings),
            MenuItem::separator(),
            MenuItem::action("Quit", Quit),
        ])]);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Worship Badi".into()), ..Default::default() }),
            window_min_size: Some(size(px(980.), px(600.))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            settings::follow_system_appearance(window);
            settings::start_auto_backups(window.window_handle(), cx);
            cx.new(|cx| operator::Operator::new(db, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
