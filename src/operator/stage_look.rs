//! How large and in which colour the stage sets the words, and how much of the next slide it shows.
use crate::chords::{Kind, Line};
use crate::output::SECONDARY;
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};

/// The `stage_look` setting, as JSON.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageLook {
    pub text: StageText,
    pub next: StageNext,
    pub color: StageColor,
}

impl StageLook {
    pub fn parse(json: Option<&str>) -> Self {
        json.and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageText {
    #[default]
    Normal,
    /// Long lines break rather than shrink.
    Large,
}

impl StageText {
    pub const ALL: [(StageText, &str, &str); 2] = [(Self::Normal, "normal", tk!("Normal")), (Self::Large, "large", tk!("Large"))];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageNext {
    #[default]
    Whole,
    First,
}

impl StageNext {
    pub const ALL: [(StageNext, &str, &str); 2] = [(Self::Whole, "whole", tk!("Whole slide")), (Self::First, "first", tk!("First line"))];
}

/// Of the words now alone: 21:1, 16.9:1 and 19.7:1 on black. None of them is a timer's amber or red. As in stage.css.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageColor {
    #[default]
    White,
    Warm,
    Yellow,
}

impl StageColor {
    pub const ALL: [(StageColor, &str, &str); 3] =
        [(Self::White, "white", tk!("White")), (Self::Warm, "warm", tk!("Warm")), (Self::Yellow, "yellow", tk!("Yellow"))];

    pub fn rgb(self) -> u32 {
        match self {
            Self::White => 0xffffff,
            Self::Warm => 0xffe3b3,
            Self::Yellow => 0xffff66,
        }
    }
}

/// The most letters of a first line: all of them fit the next slide's strip at about 4% of the screen's height.
const LETTERS: f32 = 120.;
/// The same where it shares the strip with its translation or its chords.
const LETTERS_SHARED: f32 = 75.;

/// A slide's first line, with its translation; a Bible verse's first words.
pub(super) fn opening(text: &str) -> SharedString {
    let mut lines = text.lines().skip_while(|line| line.trim().is_empty());
    let first = lines.next().unwrap_or_default();
    let second = lines.next().filter(|line| line.starts_with(SECONDARY) && !first.starts_with(SECONDARY));
    let most = if second.is_some() { LETTERS_SHARED } else { LETTERS };
    let cut = |line: &str| shorten(crate::layers::pieces(line), most, letters);
    match second {
        Some(second) => format!("{}\n{}", cut(first), cut(second)).into(),
        None => cut(first).into(),
    }
}

/// `opening` of a slide with chords: up to its first line with words.
pub(super) fn opening_chart(text: &str) -> SharedString {
    let mut shown = vec![];
    for line in text.lines().skip_while(|line| line.trim().is_empty()).take(2) {
        shown.push(shorten(line.split_inclusive(' ').collect(), LETTERS_SHARED, |word| {
            let line = Line::parse(word.trim_end());
            match line.kind {
                Kind::Chords => letters(word) - 2.,
                _ => line.words.iter().flatten().map(|(_, text)| letters(text)).sum::<f32>() + 1.,
            }
        }));
        if Line::parse(line).kind != Kind::Chords {
            break;
        }
    }
    shown.join("\n").into()
}

fn letters(text: &str) -> f32 {
    text.chars().map(super::stage::letter_width).sum()
}

fn shorten(pieces: Vec<&str>, most: f32, letters: impl Fn(&str) -> f32) -> String {
    let mut room = most;
    let fit = pieces.iter().take_while(|piece| {
        room -= letters(piece);
        room >= 0.
    });
    match fit.count().max(1) {
        n if n >= pieces.len() => pieces.concat(),
        n => format!("{}…", pieces[..n].concat().trim_end_matches([' ', ',', ';', ':', '.', '、', '，', '。'])),
    }
}

/// How tall the next slide's first line stands, of the window's hundredths: with its chords or translation on a line of
/// their own, taller.
pub(super) fn strip(text: &str) -> f32 {
    if text.lines().count() > 1 { 14. } else { 10. }
}

#[cfg(test)]
mod tests {
    use super::{StageColor, StageLook, StageNext, StageText, letters, opening, opening_chart};
    use crate::output::SECONDARY;

    #[test]
    fn the_look_is_todays_until_one_is_chosen() {
        let today = StageLook { text: StageText::Normal, next: StageNext::Whole, color: StageColor::White };
        assert_eq!([None, Some(""), Some("{}"), Some(r#"{"text":"huge"}"#)].map(StageLook::parse), [today; 4]);
        for (text, text_key, _) in StageText::ALL {
            for (next, next_key, _) in StageNext::ALL {
                for (color, color_key, _) in StageColor::ALL {
                    let look = StageLook { text, next, color };
                    let json = serde_json::to_string(&look).unwrap();
                    assert_eq!(json, format!(r#"{{"text":"{text_key}","next":"{next_key}","color":"{color_key}"}}"#));
                    assert_eq!(StageLook::parse(Some(&json)), look);
                }
            }
        }
        // As saved before there were colours, and by a later version with more.
        assert_eq!(StageLook::parse(Some(r#"{"text":"large","next":"first"}"#)), StageLook { text: StageText::Large, next: StageNext::First, ..today });
        assert_eq!(StageLook::parse(Some(r#"{"next":"first","font":"serif"}"#)).next, StageNext::First);
    }

    #[test]
    fn the_words_are_easy_to_read_on_black() {
        for (color, key, _) in StageColor::ALL {
            let part = |shift: u32| {
                let part = f64::from(color.rgb() >> shift & 255) / 255.;
                if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
            };
            let contrast = (0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05) / 0.05;
            assert!(contrast > 15., "{key}: {contrast}");
            let css = include_str!("../remote/web/stage.css");
            assert!(key == "white" || css.contains(&format!("#page.in-{key} #now, .in-{key} .verse.on {{ color: #{:06x}; }}", color.rgb())), "{key}");
        }
    }

    #[test]
    fn a_slide_opens_with_its_first_line_and_its_translation() {
        assert_eq!(opening("Holy holy\nLord God").as_ref(), "Holy holy");
        assert_eq!(opening("\nHoly holy\nLord God").as_ref(), "Holy holy");
        let both = format!("Holy\n{SECONDARY}Santo\nLord\n{SECONDARY}Señor");
        assert_eq!(opening(&both).as_ref(), format!("Holy\n{SECONDARY}Santo"));
        assert_eq!(opening(&format!("{SECONDARY}Santo\n{SECONDARY}Señor")).as_ref(), format!("{SECONDARY}Santo"));
        assert_eq!(opening("").as_ref(), "");
    }

    #[test]
    fn a_long_verse_opens_with_its_first_words() {
        let verse = "For God so loved the world, that he gave his only begotten Son, ".repeat(5);
        let first = opening(&verse);
        assert!(first.ends_with('…') && letters(&first) <= 121. && letters(&first) > 100., "{first}");
        assert!(verse.starts_with(first.trim_end_matches('…')));
        let pair = opening(&format!("{verse}\n{SECONDARY}{verse}"));
        assert!(pair.lines().count() == 2 && pair.lines().all(|l| l.ends_with('…') && letters(l) <= 77.), "{pair}");
        let chinese = opening(&"神爱世人，甚至将他的独生子赐给他们。".repeat(6));
        assert!(chinese.ends_with('…') && (100. ..=122.).contains(&letters(&chinese)), "{chinese}");
    }

    #[test]
    fn a_chart_opens_with_its_first_line_of_words() {
        assert_eq!(opening_chart("[G]Holy [C]holy\n[D]Lord").as_ref(), "[G]Holy [C]holy");
        assert_eq!(opening_chart("[G] [C]\n[G]Holy\n[D]Lord").as_ref(), "[G] [C]\n[G]Holy");
        assert_eq!(opening_chart("Holy\n[D]Lord").as_ref(), "Holy");
        let long = opening_chart(&"[G]Holy [C/E]holy ".repeat(20));
        assert!(long.ends_with("[G]Holy…") && long.matches("oly").count() == 15, "{long}");
    }
}
