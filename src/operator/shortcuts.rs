//! Help → Keyboard Shortcuts (⌘/): every key the app answers, grouped and searchable, built from
//! `SHORTCUTS`. A test checks that table against every `KeyBinding::new` in `src/`.
use super::*;
use gpui_kit::component::input::InputEvent;
use std::cell::Cell;

actions!(operator, [ShowShortcuts]);

/// One row of the sheet.
pub(super) struct Shortcut {
    pub group: &'static str,
    /// GPUI keystrokes ("cmd-shift-o"); several are alternatives.
    pub keys: &'static [&'static str],
    pub what: &'static str,
    /// The actions these keys are bound to with `KeyBinding::new`; empty = read in `Operator::on_key`.
    /// Only the drift test reads it.
    #[cfg_attr(not(test), expect(dead_code))]
    pub actions: &'static [&'static str],
}

const fn row(
    group: &'static str,
    keys: &'static [&'static str],
    what: &'static str,
    actions: &'static [&'static str],
) -> Shortcut {
    Shortcut { group, keys, what, actions }
}

const LIVE: &str = "Live output";
const MOVING: &str = "Moving through slides and items";
const LIBRARY: &str = "Library and search";
const SERVICES: &str = "Services";
const WINDOWS: &str = "Windows and tools";

/// Every key, in sheet order. Rows with no actions are keys read in `Operator::on_key`.
pub(super) const SHORTCUTS: &[Shortcut] = &[
    row(LIVE, &["escape"], "Clear the text; press again to bring it back", &["ToggleClear"]),
    row(LIVE, &["shift-escape"], "Clear all: text, background, message, overlay and captions", &["ClearAll"]),
    row(LIVE, &["."], "Fade to black; press again to bring it back", &[]), // on_key
    row(LIVE, &["l"], "Show the logo; press again to leave it", &[]),      // on_key
    row(LIVE, &["cmd-t"], "Quick text: show a line typed now", &["QuickText"]),
    row(LIVE, &["cmd-l"], "Lock or unlock the output", &["ToggleLock"]),
    row(LIVE, &["cmd-j"], "Messages for the audience", &["OpenMessages"]),
    row(LIVE, &["cmd-shift-c"], "Captions of the sermon on the output, on or off", &["ToggleCaptions"]),
    row(LIVE, &["cmd-shift-o"], "Show or hide every output that is on", &["ToggleOutput"]),
    row(MOVING, &["right", "down", "space", "pagedown"], "Next slide; at an item's end, the next item", &["NextSlide"]),
    row(MOVING, &["left", "up", "pageup"], "Previous slide", &["PrevSlide"]),
    row(MOVING, &["home"], "First slide", &["FirstSlide"]),
    row(MOVING, &["end"], "Last slide", &["LastSlide"]),
    row(MOVING, &["c", "b", "p", "t", "i", "e"], "Next chorus, bridge, pre-chorus, tag, intro, ending", &[]), // on_key
    row(MOVING, &["1–9"], "Verse n", &[]),                                          // on_key
    row(MOVING, &["+"], "Add the next verse to the passage on screen", &[]), // on_key
    row(LIBRARY, &["cmd-f"], "Jump to the search box", &["FindFocus"]),
    row(LIBRARY, &["cmd-1"], "Songs tab", &["ShowSongs"]),
    row(LIBRARY, &["cmd-2"], "Bible tab", &["ShowBible"]),
    row(LIBRARY, &["cmd-3"], "Service tab", &["ShowService"]),
    row(LIBRARY, &["cmd-n"], "New song", &["NewSong"]),
    row(LIBRARY, &["cmd-s"], "Save the song", &["SaveSong"]),
    row(LIBRARY, &["cmd-k"], "Command palette", &["TogglePalette"]),
    row(SERVICES, &["]"], "Load the next service item, first slide cued", &["NextItem"]),
    row(SERVICES, &["["], "Load the previous service item, first slide cued", &["PrevItem"]),
    row(SERVICES, &["alt-up"], "Move the selected service item up", &["MoveItemUp"]),
    row(SERVICES, &["alt-down"], "Move the selected service item down", &["MoveItemDown"]),
    row(SERVICES, &["enter"], "Load the selected item (Service tab) or reference (Listen tab)", &["LoadItem"]),
    row(SERVICES, &["backspace", "delete"], "Remove the selected service item", &["RemoveItem"]),
    row(SERVICES, &["cmd-p"], "Print a run sheet or lyric sheets, or save a PDF", &["Print"]),
    row(WINDOWS, &["cmd-shift-m"], "Turn the stage display on or off", &["ToggleStage"]),
    row(WINDOWS, &["cmd-shift-t"], "Start or pause the sermon timer", &["ToggleSermonTimer"]),
    row(WINDOWS, &["cmd-shift-l"], "Start or stop the Sermon Listener", &["ToggleListening"]),
    row(WINDOWS, &["cmd-,"], "Settings", &["OpenSettings", "ShowSettings"]),
    row(WINDOWS, &["cmd-w"], "Close Settings", &["CloseSettings"]),
    row(WINDOWS, &["cmd-/"], "Keyboard shortcuts", &["ShowShortcuts"]),
    row(WINDOWS, &["cmd-q"], "Quit", &["Quit"]),
];

/// A GPUI keystroke as shown ("⌘⇧O") and as VoiceOver reads it ("Command Shift O").
fn key_text(key: &str) -> (String, String) {
    let (mods, name) = key.rsplit_once('-').unwrap_or(("", key));
    let (mut shown, mut spoken) = (String::new(), vec![]);
    // ⌘ before ⇧, as the README and the app's tooltips write it.
    for (m, sign, word) in [("ctrl", "⌃", "Control"), ("alt", "⌥", "Option"), ("cmd", "⌘", "Command"), ("shift", "⇧", "Shift")] {
        if mods.split('-').any(|x| x == m) {
            shown.push_str(sign);
            spoken.push(word.to_string());
        }
    }
    let (sign, word) = match name {
        "escape" => ("Esc", "Escape"),
        "enter" => ("Enter", "Enter"),
        "space" => ("Space", "Space"),
        "backspace" => ("Backspace", "Backspace"),
        "delete" => ("Delete", "Delete"),
        "home" => ("Home", "Home"),
        "end" => ("End", "End"),
        "pageup" => ("PgUp", "Page Up"),
        "pagedown" => ("PgDn", "Page Down"),
        "left" => ("←", "Left Arrow"),
        "right" => ("→", "Right Arrow"),
        "up" => ("↑", "Up Arrow"),
        "down" => ("↓", "Down Arrow"),
        "." => (".", "Period"),
        "," => (",", "Comma"),
        "/" => ("/", "Slash"),
        "+" => ("+", "Plus"),
        "[" => ("[", "Left Bracket"),
        "]" => ("]", "Right Bracket"),
        "1–9" => ("1–9", "1 to 9"),
        _ => ("", ""),
    };
    let upper = name.to_uppercase();
    shown.push_str(if sign.is_empty() { &upper } else { sign });
    spoken.push(if word.is_empty() { upper } else { word.to_string() });
    (shown, spoken.join(" "))
}

/// Whether `row` has every word of `query` in its action, group or keys (as shown, spoken or bound).
fn row_matches(query: &str, row: &Shortcut) -> bool {
    let mut text = format!("{} {}", row.what, row.group);
    for k in row.keys {
        let (shown, spoken) = key_text(k);
        text = format!("{text} {k} {shown} {spoken}");
    }
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// The sheet's body: the search field and the filtered table.
struct ShortcutsSheet {
    query: Entity<InputState>,
    _changed: Subscription,
}

impl Render for ShortcutsSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.query.read(cx).value();
        let mut list =
            v_flex().id("shortcuts").role(Role::List).aria_label("Keyboard shortcuts").max_h(px(440.)).overflow_y_scroll();
        let mut last_group = "";
        for (ix, s) in SHORTCUTS.iter().enumerate().filter(|(_, s)| row_matches(&query, s)) {
            if s.group != last_group {
                last_group = s.group;
                let heading = div().pt_3().pb_1().text_xs().font_semibold().text_color(theme.muted_foreground);
                list = list.child(heading.id(("group", ix)).role(Role::Heading).child(s.group));
            }
            let keys: Vec<_> = s.keys.iter().map(|k| key_text(k)).collect();
            let spoken = keys.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join(", or ");
            list = list.child(
                h_flex()
                    .id(("shortcut", ix))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{}: {spoken}", s.what)))
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().min_w_0().text_sm().child(s.what))
                    .children(keys.into_iter().map(|(shown, _)| Kbd::label(shown))),
            );
        }
        if last_group.is_empty() {
            list = list.child(div().py_3().text_sm().text_color(theme.muted_foreground).child("No shortcut matches"));
        }
        v_flex().gap_2().child(Input::new(&self.query).cleanable(true)).child(list)
    }
}

impl Operator {
    /// ⌘/ and Help → Keyboard Shortcuts: the sheet, its search field focused. Esc closes it.
    pub(super) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search actions or keys, e.g. black or ⌘K"));
        let sheet = cx.new(|cx| ShortcutsSheet {
            _changed: cx.subscribe(&query, |_, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    cx.notify();
                }
            }),
            query: query.clone(),
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                query.update(cx, |q, cx| q.focus(window, cx));
            }
            dialog.title("Keyboard Shortcuts").w(px(560.)).child(sheet.clone())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{SHORTCUTS, key_text, row_matches};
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

    /// Every key binding in `src/`, as (file, key, action name).
    fn source_bindings() -> Vec<(String, String, String)> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        rust_files(&src, &mut files);
        // Split so this file's own needle isn't found.
        let needle = ["KeyBinding", "::new("].concat();
        let mut found = vec![];
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for (at, _) in text.match_indices(&needle) {
                let rest = &text[at + needle.len()..];
                let (key, rest) = rest.trim_start().strip_prefix('"').and_then(|r| r.split_once('"')).unwrap();
                let path: String = rest.trim_start_matches([',', ' ']).chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
                let action = path.rsplit("::").next().unwrap().to_string();
                found.push((file.strip_prefix(&src).unwrap().display().to_string(), key.to_string(), action));
            }
        }
        found
    }

    #[test]
    fn every_bound_key_is_in_the_sheet() {
        let bound = source_bindings();
        assert!(bound.len() > 30, "found only {} bindings: is the parser broken?", bound.len());
        for (file, key, action) in &bound {
            assert!(
                SHORTCUTS.iter().any(|s| s.keys.contains(&key.as_str()) && s.actions.contains(&action.as_str())),
                "`{action}` bound to \"{key}\" in src/{file} has no row in SHORTCUTS (src/operator/shortcuts.rs): \
                 add one so Help → Keyboard Shortcuts lists it, and update the README key table and docs/agents/ui.md"
            );
        }
        // And no stale rows: each bound action is still bound to one of its row's keys.
        for s in SHORTCUTS {
            for action in s.actions {
                assert!(
                    bound.iter().any(|(_, k, a)| a == action && s.keys.contains(&k.as_str())),
                    "SHORTCUTS lists `{action}` on {:?}, but no KeyBinding::new binds it there",
                    s.keys
                );
            }
        }
    }

    #[test]
    fn keys_read_aloud_and_shown() {
        assert_eq!(key_text("cmd-shift-o"), ("⌘⇧O".into(), "Command Shift O".into()));
        assert_eq!(key_text("shift-escape"), ("⇧Esc".into(), "Shift Escape".into()));
        assert_eq!(key_text("alt-up"), ("⌥↑".into(), "Option Up Arrow".into()));
        assert_eq!(key_text("cmd-,"), ("⌘,".into(), "Command Comma".into()));
        assert_eq!(key_text("+"), ("+".into(), "Plus".into()));
        assert_eq!(key_text("1–9"), ("1–9".into(), "1 to 9".into()));
        assert_eq!(key_text("c"), ("C".into(), "C".into()));
    }

    #[test]
    fn search_by_action_or_key() {
        let hits = |q: &str| SHORTCUTS.iter().filter(|s| row_matches(q, s)).map(|s| s.what).collect::<Vec<_>>();
        assert_eq!(hits("⌘k"), ["Command palette"]);
        assert_eq!(hits("black"), ["Fade to black; press again to bring it back"]);
        assert!(hits("esc").len() >= 2);
        assert!(hits("services").len() >= 7, "a group name finds its rows");
        assert_eq!(hits("").len(), SHORTCUTS.len());
        assert!(hits("no such thing").is_empty());
    }
}
