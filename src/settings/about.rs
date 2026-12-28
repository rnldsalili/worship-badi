use super::{scaled_px, setting_row};
use crate::library::OperatorWindow;
use crate::look::dialog::{self, Dialog};
use crate::look::parts::{Type, Typed, pill, words};
use gpui_kit::component::button::Button;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;

const TEXTS: [&str; 2] = [include_str!("../../NOTICES.md"), include_str!("../../LICENSE")];

pub(super) fn rows(cx: &App) -> [AnyElement; 3] {
    let button = |id: &'static str, label, act: fn(&mut Window, &mut App)| {
        pill(Button::new(id), true).label(label).on_click(move |_, window, cx| act(window, cx))
    };
    [
        setting_row(
            concat!("Worship Badi ", env!("CARGO_PKG_VERSION")),
            t!("Whose work the app and the texts and font in it are, and on what terms."),
            button("licences", t!("Licences…"), show_licences),
            cx,
        ),
        setting_row(
            t!("Keyboard shortcuts"),
            t!("Every key that does something, in the main window."),
            button("shortcuts", t!("Show…"), show_shortcuts),
            cx,
        ),
        setting_row(
            t!("Log folder"),
            t!("What went wrong and when, kept on this computer only. Add the files to a report about a problem."),
            button("logs", t!("Open"), |_, cx| {
                if let Some(dir) = crate::diag::dir() {
                    cx.open_with_system(dir);
                }
            }),
            cx,
        ),
    ]
    .map(IntoElement::into_any_element)
}

fn show_shortcuts(_: &mut Window, cx: &mut App) {
    let Some(operator) = cx.try_global::<OperatorWindow>().map(|w| w.0) else { return };
    // The main window can't change while one of its own events is being handled.
    cx.defer(move |cx| {
        _ = operator.update(cx, |_, window, cx| {
            if !crate::qa::behind() {
                window.activate_window();
            }
            window.dispatch_action(Box::new(crate::operator::ShowShortcuts), cx);
        });
    });
}

fn show_licences(window: &mut Window, cx: &mut App) {
    let paragraphs: Vec<Paragraph> = TEXTS.into_iter().flat_map(plain).collect();
    dialog::open(None, window, cx, move |window, cx| {
        let room = px(440.).min(window.viewport_size().height - scaled_px(170., cx));
        let text = paragraphs.iter().map(|p| {
            div().when(p.heading, |d| d.pt_3().typed(Type::Name)).when(p.item, |d| d.pl_3()).child(words(p.text.clone()))
        });
        let list = v_flex().id("licences-text").max_h(room).overflow_y_scroll().gap_2().typed(Type::Body).children(text);
        Dialog::done(t!("Licences"), list).width(560.)
    });
}

#[derive(Debug, PartialEq)]
struct Paragraph {
    text: SharedString,
    heading: bool,
    item: bool,
}

/// The little Markdown those files use, as text: lines that belong together joined, an address after what linked to it.
fn plain(markdown: &str) -> Vec<Paragraph> {
    let mut found: Vec<Paragraph> = vec![];
    let mut joins = false;
    for line in markdown.lines() {
        let text = line.trim();
        let heading = text.starts_with('#');
        let item = text.strip_prefix("- ");
        let text = without_marks(item.unwrap_or(text).trim_start_matches('#').trim());
        match found.last_mut().filter(|_| joins && !heading && item.is_none() && !text.is_empty()) {
            Some(last) => last.text = format!("{} {text}", last.text).into(),
            None if text.is_empty() => {}
            None => found.push(Paragraph { text: text.clone().into(), heading, item: item.is_some() }),
        }
        joins = !heading && !text.is_empty();
    }
    found
}

fn without_marks(text: &str) -> String {
    let mut rest = text.replace("**", "").replace('`', "");
    let mut out = String::new();
    while let Some((before, link)) = rest.split_once('[') {
        out.push_str(before);
        let parts = link.split_once("](").and_then(|(name, link)| Some((name, link.split_once(')')?)));
        let Some((name, (address, after))) = parts else {
            out.push('[');
            rest = link.to_string();
            continue;
        };
        out.push_str(name);
        if address.starts_with("http") {
            out.push_str(&format!(" ({address})"));
        }
        rest = after.to_string();
    }
    out + &rest
}

#[cfg(test)]
mod tests {
    use super::{TEXTS, plain, without_marks};

    #[test]
    fn licences_read_as_plain_text() {
        let found = plain("# Notices\n\nThe [MIT License](LICENSE) is\nours.\n\n- **Source:** `x` at [eBible](https://ebible.org/a).\n- Two");
        let found: Vec<_> = found.iter().map(|p| (p.text.as_ref(), p.heading, p.item)).collect();
        assert_eq!(
            found,
            [
                ("Notices", true, false),
                ("The MIT License is ours.", false, false),
                ("Source: x at eBible (https://ebible.org/a).", false, true),
                ("Two", false, true),
            ]
        );
        assert_eq!(without_marks("a [b] c"), "a [b] c");
        for text in TEXTS {
            assert!(plain(text).iter().all(|p| !p.text.contains("](") && !p.text.contains("**")));
        }
    }
}
