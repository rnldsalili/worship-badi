use super::*;
use crate::command_url::UrlCommand;
use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

actions!(menu_bar, [About, HideApp, HideOthers, ShowAll, MinimizeWindow, ZoomWindow, ToggleFullScreen]);

/// For an act whose own key is a plain one: macOS would show that key beside the item and take it from a text field.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = menu_bar, no_json)]
struct Run(UrlCommand);

pub(super) fn bind_keys(cx: &mut App) {
    if !crate::platform::MAC_CONVENTIONS {
        return;
    }
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
    ]);
    cx.on_action(|_: &About, _| crate::platform::show_about());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &MinimizeWindow, cx| on_own_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &ZoomWindow, cx| on_own_window(cx, |window| window.zoom_window()));
    cx.on_action(|_: &ToggleFullScreen, cx| on_own_window(cx, |window| window.toggle_fullscreen()));
}

/// The window in front, unless it is an output or the stage: only the app's own windows have the kit's `Root`.
fn on_own_window(cx: &mut App, f: fn(&Window)) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window().filter(|w| w.downcast::<gpui_kit::component::Root>().is_some()) {
            _ = window.update(cx, |_, window, _| f(window));
        }
    });
}

pub fn menus() -> Vec<Menu> {
    let run = |name, command| MenuItem::action(name, Run(command));
    let view = t!("View");
    // AppKit adds its own Enter Full Screen to a menu with this English name.
    let full_screen = (view != "View")
        .then(|| [MenuItem::separator(), MenuItem::action(t!("Full Screen"), ToggleFullScreen)])
        .into_iter()
        .flatten();
    vec![
        Menu::new("Worship Badi").items([
            MenuItem::action(t!("About Worship Badi"), About),
            MenuItem::separator(),
            MenuItem::action(t!("Settings…"), settings::ShowSettings),
            MenuItem::action(t!("Connect a Phone or Screen…"), ConnectDevices),
            MenuItem::separator(),
            MenuItem::os_submenu(t!("Services|macOS"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(t!("Hide Worship Badi"), HideApp),
            MenuItem::action(t!("Hide Others"), HideOthers),
            MenuItem::action(t!("Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(t!("Quit Worship Badi"), crate::Quit),
        ]),
        Menu::new(t!("File")).items([
            MenuItem::action(t!("New Song"), NewSong),
            MenuItem::action(t!("New Service from a List…"), order::NewServiceFromList),
            MenuItem::separator(),
            MenuItem::action(t!("Save Song"), SaveSong),
            MenuItem::action(t!("Print…"), print::Print),
            MenuItem::separator(),
            MenuItem::action(t!("Close Settings"), settings::CloseSettings),
        ]),
        Menu::new(t!("Edit")).items([
            MenuItem::os_action(t!("Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(t!("Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(t!("Cut|clipboard"), Cut, OsAction::Cut),
            MenuItem::os_action(t!("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(t!("Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(t!("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(t!("Find"), FindFocus),
        ]),
        Menu::new(t!("Live")).items([
            MenuItem::action(t!("Next Slide"), NextSlide),
            MenuItem::action(t!("Previous Slide"), PrevSlide),
            run(t!("Next Service Item"), UrlCommand::NextItem),
            run(t!("Previous Service Item"), UrlCommand::PreviousItem),
            MenuItem::separator(),
            run(t!("Clear Text"), UrlCommand::Clear),
            MenuItem::action(t!("Black"), ToggleBlack),
            run(t!("Logo"), UrlCommand::Logo),
            run(t!("Clear All"), UrlCommand::ClearAll),
            MenuItem::separator(),
            MenuItem::action(t!("Text Instead of the Slide…"), controls::QuickText),
            MenuItem::action(t!("Message Over the Slide…"), output_layers::OpenMessages),
            run(t!("Show or Hide the Corner Logo"), UrlCommand::Overlay),
            MenuItem::action(t!("Pause or Play the Video"), ToggleVideo),
            MenuItem::action(t!("Show or Hide Captions"), listener::ToggleCaptions),
            MenuItem::action(t!("Start or Stop the Sermon Listener"), listener::ToggleListening),
            MenuItem::separator(),
            MenuItem::action(t!("Start or Stop Projecting"), ToggleOutput),
            MenuItem::action(t!("Lock or Unlock the Output"), controls::ToggleLock),
            MenuItem::action(t!("Show Test Pattern"), controls::ShowTestPattern),
            MenuItem::action(t!("Practice"), practice::TogglePractice),
            MenuItem::separator(),
            MenuItem::action(t!("Show or Hide the Stage Display"), ToggleStage),
            MenuItem::action(t!("Start or Pause the Sermon Timer"), ToggleSermonTimer),
        ]),
        Menu::new(view).items([
            MenuItem::action(t!("Songs"), ShowSongs),
            MenuItem::action(t!("Bible"), ShowBible),
            MenuItem::action(t!("Service"), ShowService),
            MenuItem::action(t!("Listen"), listener::ShowListener),
            MenuItem::action(t!("Media"), ShowMedia),
            MenuItem::separator(),
            MenuItem::action(t!("Search Everything"), palette::TogglePalette),
        ].into_iter().chain(full_screen)),
        Menu::new(t!("Window")).items([
            MenuItem::action(t!("Minimize"), MinimizeWindow),
            MenuItem::action(t!("Zoom"), ZoomWindow),
        ]),
        Menu::new(t!("Help")).items([MenuItem::action(t!("Keyboard Shortcuts"), shortcuts::ShowShortcuts)]),
    ]
}

impl Operator {
    /// The menu's `Run` items, whichever window is in front.
    pub(super) fn hear_menu_bar(window: &Window, cx: &mut Context<Self>) {
        let (handle, this) = (window.window_handle(), cx.entity().downgrade());
        App::on_action(cx, move |Run(command), cx| {
            let (this, command) = (this.clone(), command.clone());
            cx.defer(move |cx| {
                _ = handle.update(cx, |_, window, cx| this.update(cx, |this, cx| this.run_command(command, window, cx)));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{MenuItem, menus, shortcuts};

    #[test]
    fn no_item_shows_a_key_that_is_typed() {
        // Each is also bound to a chord or a page key in every context, and that is the one macOS shows.
        let shown_by_chord = ["NextSlide", "PrevSlide", "ToggleBlack"];
        let mut seen = 0;
        for item in menus().into_iter().flat_map(|menu| menu.items) {
            let MenuItem::Action { action, .. } = item else { continue };
            seen += 1;
            let act = action.name().rsplit("::").next().unwrap();
            let keys = shortcuts::keys_of(act);
            let typed = keys.iter().any(|key| !["secondary-", "cmd-"].iter().any(|chord| key.contains(chord)));
            assert!(!typed || shown_by_chord.contains(&act), "{act} is on {keys:?}: use `Run`");
        }
        assert!(seen > 40, "{seen} items");
    }
}
