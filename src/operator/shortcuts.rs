use super::*;
use crate::platform;
use gpui_kit::component::input::InputEvent;

actions!(operator, [ShowShortcuts]);

/// `group` and `what` are English translation keys; the palette reads `what` too.
pub(super) struct Shortcut {
    pub group: &'static str,
    pub keys: &'static [&'static str],
    pub what: &'static str,
    /// Empty = read by a key handler, not bound.
    #[cfg_attr(not(test), expect(dead_code))]
    pub actions: &'static [&'static str],
    pub shows: bool,
}

const fn row(
    group: &'static str,
    keys: &'static [&'static str],
    what: &'static str,
    actions: &'static [&'static str],
) -> Shortcut {
    row_if(true, group, keys, what, actions)
}

const fn row_if(
    shows: bool,
    group: &'static str,
    keys: &'static [&'static str],
    what: &'static str,
    actions: &'static [&'static str],
) -> Shortcut {
    Shortcut { group, keys, what, actions, shows }
}

/// `KeyBinding::new` can't parse `secondary-` (⌘ on macOS, Ctrl elsewhere): it doesn't know the OS.
pub(crate) fn binding<A: Action>(keys: &str, action: A, context: Option<&str>, cx: &App) -> KeyBinding {
    let context = context.map(|c| KeyBindingContextPredicate::parse(c).unwrap().into());
    KeyBinding::load(keys, Box::new(action), context, false, None, cx).unwrap()
}

const LIVE: &str = tk!("Live output");
const MOVING: &str = tk!("Moving through slides and items");
const LIBRARY: &str = tk!("Library and search");
const SERVICES: &str = tk!("Services");
const WINDOWS: &str = tk!("Windows and tools");

pub(super) const SHORTCUTS: &[Shortcut] = &[
    row(LIVE, &["escape"], tk!("Clear the text; press again to bring it back"), &["ToggleClear"]),
    row(
        LIVE,
        &["shift-escape"],
        if platform::SPEECH {
            tk!("Clear all: text, background, message, overlay and captions")
        } else {
            tk!("Clear all: text, background, message and overlay")
        },
        &["ClearAll"],
    ),
    row(LIVE, &[".", "secondary-shift-b"], tk!("Fade to black; press again to bring it back"), &["ToggleBlack"]),
    row(LIVE, &["l"], tk!("Show the logo; press again to hide it"), &["ToggleLogo"]),
    row(LIVE, &["secondary-t"], tk!("Quick text: show a line typed now"), &["QuickText"]),
    row(LIVE, &["secondary-l"], tk!("Lock or unlock the output"), &["ToggleLock"]),
    row(LIVE, &["secondary-shift-p"], tk!("Pause or play the video on the screen"), &["ToggleVideo"]),
    row(LIVE, &["secondary-j"], tk!("Message for the audience"), &["OpenMessages"]),
    row_if(
        platform::SPEECH,
        LIVE,
        &["secondary-shift-c"],
        tk!("Show or hide captions"),
        &["ToggleCaptions"],
    ),
    row(LIVE, &["secondary-shift-o"], tk!("Show or hide the output"), &["ToggleOutput"]),
    // Read in `output::ByHand`, in the output or stage window itself.
    row_if(
        platform::BY_HAND,
        LIVE,
        &["f11", "escape"],
        tk!("In an output or stage window you place yourself: fill its screen, or back to a window"),
        &[],
    ),
    row(MOVING, &["right", "down", "space", "pagedown"], tk!("Next slide; at an item's end, the next item"), &["NextSlide"]),
    row(MOVING, &["left", "up", "pageup"], tk!("Previous slide"), &["PrevSlide"]),
    row(MOVING, &["home"], tk!("First slide"), &["FirstSlide"]),
    row(MOVING, &["end"], tk!("Last slide"), &["LastSlide"]),
    row(MOVING, &["c", "b", "p", "t", "i", "e"], tk!("Next chorus, bridge, pre-chorus, tag, intro, ending"), &[]),
    row(MOVING, &["1–9"], tk!("The verse with that number"), &[]),
    row(MOVING, &["+"], tk!("Add the next verse to the passage on screen"), &[]),
    row(MOVING, &["-"], tk!("Add the verse before to the passage on screen"), &[]),
    row(MOVING, &["r"], tk!("Back to what was on screen before, with its slide ready"), &[]),
    row(LIBRARY, &["secondary-f"], tk!("Jump to the search box, or search everything on a tab without one"), &["FindFocus"]),
    row(LIBRARY, &["secondary-1"], tk!("Songs tab"), &["ShowSongs"]),
    row(LIBRARY, &["secondary-2"], tk!("Bible tab"), &["ShowBible"]),
    row(LIBRARY, &["secondary-3"], tk!("Service tab"), &["ShowService"]),
    row_if(platform::SPEECH, LIBRARY, &["secondary-4"], tk!("Listen tab"), &["ShowListener"]),
    row_if(platform::SPEECH, LIBRARY, &["secondary-5"], tk!("Media tab"), &["ShowMedia"]),
    row_if(!platform::SPEECH, LIBRARY, &["secondary-4"], tk!("Media tab"), &["ShowMedia"]),
    row(
        LIBRARY,
        &["left", "right", "home", "end"],
        tk!("On the tabs: go to another tab"),
        &["PrevTab", "NextTab", "FirstTab", "LastTab"],
    ),
    row(
        LIBRARY,
        &["down", "up"],
        tk!("In the service list or the slides: select another"),
        &["SelectNext", "SelectPrev"],
    ),
    row(LIBRARY, &["enter"], tk!("In the slides: show the selected one"), &["ShowSelected"]),
    row(LIBRARY, &["secondary-n"], tk!("New song"), &["NewSong"]),
    row(LIBRARY, &["secondary-s"], tk!("Save the song"), &["SaveSong"]),
    row(LIBRARY, &["escape"], tk!("Close an editor; asks first if something changed"), &["Escape"]),
    row(LIBRARY, &["secondary-k"], tk!("Search everything: songs, Bible, service items and actions"), &["TogglePalette"]),
    // Shift+F10 is the kit's own key, for any menu a right click opens; `open_row_menu` finds the selected row's or the
    // slide's.
    row(
        LIBRARY,
        &["shift-f10", "menu"],
        tk!("Open the right-click menu for the selected row or live slide"),
        &["ShowContextMenu"],
    ),
    row(SERVICES, &["]", "secondary-right"], tk!("Next service item, with its first slide ready"), &["NextItem"]),
    row(SERVICES, &["[", "secondary-left"], tk!("Previous service item, with its first slide ready"), &["PrevItem"]),
    row(SERVICES, &["alt-up"], tk!("Move the selected service item up"), &["MoveItemUp"]),
    row(SERVICES, &["alt-down"], tk!("Move the selected service item down"), &["MoveItemDown"]),
    row(
        SERVICES,
        &["enter"],
        if platform::SPEECH {
            tk!("Load the selected item (Service tab) or reference (Listen tab)")
        } else {
            tk!("Load the selected service item")
        },
        &["LoadItem"],
    ),
    row(SERVICES, &["backspace", "delete"], tk!("Remove the selected service item"), &["RemoveItem"]),
    row(SERVICES, &["secondary-z"], tk!("Put back the service item or service removed last"), &["PutBackItem"]),
    row_if(
        platform::PRINT,
        SERVICES,
        &["secondary-p"],
        tk!("Print a run sheet or lyric sheets, or save a PDF"),
        &["Print"],
    ),
    row(WINDOWS, &["secondary-shift-m"], tk!("Show or hide the stage display"), &["ToggleStage"]),
    row(WINDOWS, &["secondary-shift-t"], tk!("Start or pause the sermon timer"), &["ToggleSermonTimer"]),
    row_if(
        platform::SPEECH,
        WINDOWS,
        &["secondary-shift-l"],
        tk!("Start or stop the Sermon Listener"),
        &["ToggleListening"],
    ),
    row(WINDOWS, &["secondary-,"], tk!("Settings"), &["OpenSettings", "ShowSettings"]),
    row(WINDOWS, &["secondary-w"], tk!("Close Settings"), &["CloseSettings"]),
    row(WINDOWS, &["secondary-/"], tk!("Keyboard shortcuts"), &["ShowShortcuts"]),
    row_if(platform::MAC_CONVENTIONS, WINDOWS, &["cmd-m"], tk!("Minimize the window"), &["MinimizeWindow"]),
    row_if(platform::MAC_CONVENTIONS, WINDOWS, &["ctrl-cmd-f"], tk!("Fill the screen with the window, or leave it"), &["ToggleFullScreen"]),
    row_if(
        platform::MAC_CONVENTIONS,
        WINDOWS,
        &["cmd-h"],
        tk!("Hide the app; the output and the stage display stay on their screens"),
        &["HideApp"],
    ),
    row_if(platform::MAC_CONVENTIONS, WINDOWS, &["alt-cmd-h"], tk!("Hide the other apps"), &["HideOthers"]),
    // Mac only: Ctrl+Q is too easy to hit mid-service; elsewhere the window's close button or Alt+F4 quits.
    row_if(platform::MAC_CONVENTIONS, WINDOWS, &["cmd-q"], tk!("Quit"), &["Quit"]),
];

#[cfg(test)]
pub(super) fn keys_of(action: &str) -> Vec<&'static str> {
    SHORTCUTS.iter().filter(|s| s.actions.contains(&action)).flat_map(|s| s.keys.iter().copied()).collect()
}

fn key_text(key: &str) -> (String, String) {
    format_key(key, platform::MAC_CONVENTIONS)
}

pub(crate) fn key_label(key: &str) -> String {
    key_text(key).0
}

pub(crate) fn secondary_label() -> &'static str {
    if platform::MAC_CONVENTIONS { "⌘" } else { "Ctrl" }
}

fn format_key(key: &str, mac: bool) -> (String, String) {
    let (mods, name) = key.rsplit_once('-').unwrap_or(("", key));
    let mods: Vec<_> = mods
        .split('-')
        .map(|m| match m {
            "secondary" if mac => "cmd",
            "secondary" => "ctrl",
            m => m,
        })
        .collect();
    let (mut shown, mut spoken) = (String::new(), vec![]);
    // As the system's own menus and the kit's write them.
    let modifiers = if mac {
        [
            ("ctrl", "⌃", tk!("Control")),
            ("alt", "⌥", tk!("Option")),
            ("shift", "⇧", tk!("Shift")),
            ("cmd", "⌘", tk!("Command")),
        ]
    } else {
        [
            ("ctrl", "Ctrl+", tk!("Control")),
            ("alt", "Alt+", tk!("Alt")),
            ("shift", "Shift+", tk!("Shift")),
            ("cmd", "Win+", tk!("Windows")),
        ]
    };
    for (m, sign, word) in modifiers {
        if mods.contains(&m) {
            shown.push_str(sign);
            spoken.push(t!(word).into_owned());
        }
    }
    let (sign, word) = match name {
        "escape" => ("Esc", tk!("Escape")),
        "enter" => ("Enter", tk!("Enter|key")),
        "space" => ("Space", tk!("Space")),
        "backspace" => ("Backspace", tk!("Backspace")),
        "delete" => ("Delete", tk!("Delete|key")),
        "home" => ("Home", tk!("Home|key")),
        "end" => ("End", tk!("End|key")),
        "pageup" => ("PgUp", tk!("Page Up")),
        "pagedown" => ("PgDn", tk!("Page Down")),
        "left" => ("←", tk!("Left Arrow")),
        "right" => ("→", tk!("Right Arrow")),
        "up" => ("↑", tk!("Up Arrow")),
        "down" => ("↓", tk!("Down Arrow")),
        "." => (".", tk!("Period")),
        "," => (",", tk!("Comma")),
        "/" => ("/", tk!("Slash")),
        "+" => ("+", tk!("Plus")),
        // "-" itself, split at its dash above.
        "" => ("-", tk!("Minus")),
        "[" => ("[", tk!("Left Bracket")),
        "]" => ("]", tk!("Right Bracket")),
        "1–9" => ("1–9", tk!("1 to 9")),
        _ => ("", ""),
    };
    let upper = name.to_uppercase();
    shown.push_str(if sign.is_empty() { &upper } else { sign });
    spoken.push(if word.is_empty() { upper } else { t!(word).into_owned() });
    (shown, spoken.join(" "))
}

fn row_matches(query: &str, row: &Shortcut) -> bool {
    let mut text = format!("{} {} {} {}", t!(row.what), t!(row.group), row.what, row.group);
    for k in row.keys {
        let (shown, spoken) = key_text(k);
        text = format!("{text} {k} {shown} {spoken}");
    }
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

struct ShortcutsSheet {
    query: Entity<InputState>,
    _changed: Subscription,
}

impl Render for ShortcutsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The search stays in sight above it, and the dialog's own scrollbar is never needed.
        let room = px(440.).min(window.viewport_size().height - scaled_px(210., cx));
        let query = self.query.read(cx).value();
        let mut list =
            v_flex().id("shortcuts").role(Role::List).aria_label(t!("Keyboard shortcuts")).max_h(room).overflow_y_scroll();
        let mut last_group = "";
        for (ix, s) in SHORTCUTS.iter().enumerate().filter(|(_, s)| s.shows && row_matches(&query, s)) {
            if s.group != last_group {
                last_group = s.group;
                let heading = div().pt_3().pb_1().typed(Type::Label).text_color(crate::look::secondary(false, cx));
                list = list.child(heading.id(("group", ix)).role(Role::Heading).aria_label(t!(s.group)).child(t!(s.group)));
            }
            let keys: Vec<_> = s.keys.iter().map(|k| key_text(k)).collect();
            let spoken = keys
                .iter()
                .map(|(_, s)| s.clone())
                .reduce(|a, b| t!("%{first}, or %{second}", first = a, second = b).into_owned());
            let what = t!(s.what);
            list = list.child(
                h_flex()
                    .id(("shortcut", ix))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{what}: {}", spoken.unwrap_or_default())))
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().min_w_0().typed(Type::Body).child(what))
                    .children(keys.into_iter().map(|(shown, _)| parts::key_cap(shown, cx))),
            );
        }
        if last_group.is_empty() {
            list = list.child(div().py_3().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(t!("No shortcut matches")));
        }
        v_flex().gap_2().child(parts::search_field(&self.query, t!("Search the shortcuts"), parts::NORMAL).w_full()).child(list)
    }
}

impl Operator {
    pub(super) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t!("Search actions or keys, e.g. black or %{keys}", keys = key_label("secondary-k"));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let sheet = cx.new(|cx| ShortcutsSheet {
            _changed: cx.subscribe(&query, |_, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    cx.notify();
                }
            }),
            query: query.clone(),
        });
        let field = query.focus_handle(cx);
        dialog::open(Some(field), window, cx, move |_, _| Dialog::done(t!("Keyboard shortcuts"), sheet.clone()).width(560.));
    }
}

#[cfg(test)]
mod tests {
    use super::{SHORTCUTS, format_key, key_label, row_matches};
    use std::path::{Path, PathBuf};

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// (file, key, action name, made with `KeyBinding::new`)
    fn source_bindings() -> Vec<(String, String, String, bool)> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        rust_files(&src, &mut files);
        // Split so this file's own needles aren't found.
        let needles = [["KeyBinding", "::new("].concat(), ["bind", "ing("].concat()];
        let mut found = vec![];
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for needle in &needles {
                for (at, _) in text.match_indices(needle) {
                    let rest = &text[at + needle.len()..];
                    let (key, rest) = rest.trim_start().strip_prefix('"').and_then(|r| r.split_once('"')).unwrap();
                    let path: String = rest.trim_start_matches([',', ' ']).chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
                    let action = path.rsplit("::").next().unwrap().to_string();
                    let file = file.strip_prefix(&src).unwrap().display().to_string();
                    found.push((file, key.to_string(), action, needle.starts_with("Key")));
                }
            }
        }
        found
    }

    #[test]
    fn every_bound_key_is_in_the_sheet() {
        let bound = source_bindings();
        assert!(bound.len() > 30, "found only {} bindings: is the parser broken?", bound.len());
        for (file, key, action, new) in &bound {
            // `KeyBinding::new` panics on `secondary-` at launch; ⌘ alone would mean the Windows key elsewhere.
            assert!(!(*new && key.contains("secondary-")), "src/{file}: bind \"{key}\" with `binding`, not KeyBinding::new");
            let mac_only = ["Quit", "HideApp", "HideOthers", "MinimizeWindow", "ToggleFullScreen"].contains(&action.as_str());
            let cmd = key.contains("cmd-") && !mac_only;
            assert!(!cmd, "src/{file}: write \"{key}\" with secondary- (⌘ on the Mac, Ctrl elsewhere)");
            assert!(
                SHORTCUTS.iter().any(|s| s.keys.contains(&key.as_str()) && s.actions.contains(&action.as_str())),
                "`{action}` bound to \"{key}\" in src/{file} has no row in SHORTCUTS (src/operator/shortcuts.rs): \
                 add one so Help → Keyboard Shortcuts lists it, and update the README key table"
            );
        }
        for s in SHORTCUTS {
            for action in s.actions {
                assert!(
                    bound.iter().any(|(_, k, a, _)| a == action && s.keys.contains(&k.as_str())),
                    "SHORTCUTS lists `{action}` on {:?}, but no KeyBinding::new binds it there",
                    s.keys
                );
            }
        }
    }

    #[test]
    fn keys_read_aloud_and_shown() {
        let mac = |key| format_key(key, true);
        assert_eq!(mac("secondary-shift-o"), ("⇧⌘O".into(), "Shift Command O".into()));
        assert_eq!(mac("cmd-shift-o"), ("⇧⌘O".into(), "Shift Command O".into()));
        assert_eq!(mac("shift-escape"), ("⇧Esc".into(), "Shift Escape".into()));
        assert_eq!(mac("alt-up"), ("⌥↑".into(), "Option Up Arrow".into()));
        assert_eq!(mac("secondary-,"), ("⌘,".into(), "Command Comma".into()));
        assert_eq!(mac("+"), ("+".into(), "Plus".into()));
        assert_eq!(mac("-"), ("-".into(), "Minus".into()));
        assert_eq!(mac("1–9"), ("1–9".into(), "1 to 9".into()));
        assert_eq!(mac("c"), ("C".into(), "C".into()));
    }

    #[test]
    fn keys_on_windows_and_linux() {
        let pc = |key| format_key(key, false);
        assert_eq!(pc("secondary-shift-o"), ("Ctrl+Shift+O".into(), "Control Shift O".into()));
        assert_eq!(pc("secondary-k"), ("Ctrl+K".into(), "Control K".into()));
        assert_eq!(pc("secondary-,"), ("Ctrl+,".into(), "Control Comma".into()));
        assert_eq!(pc("shift-escape"), ("Shift+Esc".into(), "Shift Escape".into()));
        assert_eq!(pc("alt-up"), ("Alt+↑".into(), "Alt Up Arrow".into()));
        assert_eq!(pc("escape"), ("Esc".into(), "Escape".into()));
        assert_eq!(pc("1–9"), ("1–9".into(), "1 to 9".into()));
    }

    #[test]
    fn search_by_action_or_key() {
        let hits = |q: &str| SHORTCUTS.iter().filter(|s| row_matches(q, s)).map(|s| s.what).collect::<Vec<_>>();
        assert_eq!(hits(&key_label("secondary-k")), ["Search everything: songs, Bible, service items and actions"]);
        assert_eq!(hits("black"), ["Fade to black; press again to bring it back"]);
        assert!(hits("esc").len() >= 2);
        assert!(hits("services").len() >= 7, "a group name finds its rows");
        assert_eq!(hits("").len(), SHORTCUTS.len());
        assert!(hits("no such thing").is_empty());
    }
}
