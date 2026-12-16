//! Plain text out of RTF, the way EasyWorship and ProPresenter store slide text.

/// Windows-1252 for bytes 0x80–0x9F; the other bytes are Latin-1.
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“',
    '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// Groups with no slide text in them: tables, styles, document info, pictures, field codes.
const SKIPPED: [&str; 17] = [
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "header", "footer", "footnote", "listtable", "listoverridetable",
    "rsidtbl", "generator", "xmlnstbl", "themedata", "latentstyles", "datastore", "fldinst",
];

/// The text of an RTF document. `\par`, `\line` and a backslash before a line break end lines,
/// `\tab` is a space, `\uN` (minus its fallback characters) and `\'hh` become characters, and the
/// groups in `SKIPPED` or marked `\*` are dropped. A paragraph EasyWorship marks as a section label
/// (`\sdparawysiwghidden`: on the operator's screen only) becomes `[label]`.
pub fn text(rtf: &str) -> String {
    #[derive(Clone, Copy)]
    struct Group {
        skip: bool,
        /// Fallback characters after each `\uN`.
        uc: usize,
    }
    let s: Vec<char> = rtf.chars().collect();
    let (mut stack, mut group) = (Vec::new(), Group { skip: false, uc: 1 });
    let (mut out, mut fallback, mut i, mut label) = (String::new(), 0, 0, false);
    while let Some(&c) = s.get(i) {
        i += 1;
        let ch = match c {
            '{' => {
                stack.push(group);
                continue;
            }
            '}' => {
                group = stack.pop().unwrap_or(group);
                continue;
            }
            // Line breaks in the source are only formatting.
            '\r' | '\n' => continue,
            '\\' => {
                let Some(&next) = s.get(i) else { break };
                if next.is_ascii_alphabetic() {
                    let start = i;
                    while s.get(i).is_some_and(char::is_ascii_alphabetic) {
                        i += 1;
                    }
                    let word: String = s[start..i].iter().collect();
                    let digits = i;
                    if s.get(i) == Some(&'-') {
                        i += 1;
                    }
                    while s.get(i).is_some_and(char::is_ascii_digit) {
                        i += 1;
                    }
                    let param: Option<i32> = s[digits..i].iter().collect::<String>().parse().ok();
                    // One space ends a control word and is part of it.
                    if s.get(i) == Some(&' ') {
                        i += 1;
                    }
                    match word.as_str() {
                        "par" | "line" | "sect" | "page" | "row" => '\n',
                        "tab" => ' ',
                        "lquote" => '‘',
                        "rquote" => '’',
                        "ldblquote" => '“',
                        "rdblquote" => '”',
                        "endash" => '–',
                        "emdash" => '—',
                        "bullet" => '•',
                        "uc" => {
                            group.uc = param.unwrap_or(1).max(0) as usize;
                            continue;
                        }
                        "u" => {
                            fallback = group.uc;
                            // Negative numbers are UTF-16 units above 32767.
                            let unit = param.unwrap_or(0).rem_euclid(0x10000) as u32;
                            // shortcut: a surrogate pair (an emoji) comes out as two U+FFFD; join the pair if songs need them.
                            char::from_u32(unit).unwrap_or('\u{fffd}')
                        }
                        "sdparawysiwghidden" => {
                            label = true;
                            continue;
                        }
                        w if SKIPPED.contains(&w) => {
                            group.skip = true;
                            continue;
                        }
                        _ => continue,
                    }
                } else {
                    i += 1;
                    match next {
                        '\'' => {
                            let hex: String = s[i..(i + 2).min(s.len())].iter().collect();
                            i = (i + 2).min(s.len());
                            let Ok(byte) = u8::from_str_radix(&hex, 16) else { continue };
                            if fallback > 0 {
                                fallback -= 1;
                                continue;
                            }
                            // shortcut: every \'hh is read as Windows-1252 whatever \ansicpg says; honour the code page if non-Western songs come out wrong.
                            match byte {
                                0x80..=0x9F => CP1252[usize::from(byte - 0x80)],
                                b => char::from(b),
                            }
                        }
                        '*' => {
                            group.skip = true;
                            continue;
                        }
                        // Cocoa (ProPresenter) writes paragraph ends this way.
                        '\n' | '\r' => '\n',
                        '~' => ' ',
                        '_' => '-',
                        '{' | '}' | '\\' => {
                            if fallback > 0 {
                                fallback -= 1;
                                continue;
                            }
                            next
                        }
                        _ => continue,
                    }
                }
            }
            c => {
                if fallback > 0 {
                    fallback -= 1;
                    continue;
                }
                c
            }
        };
        if !group.skip {
            if ch == '\n' && std::mem::take(&mut label) {
                let text = out.split_off(out.rfind('\n').map_or(0, |i| i + 1));
                let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '[' | ']'));
                if !text.is_empty() {
                    out += &format!("[{text}]");
                }
            }
            // ProPresenter's soft line breaks.
            out.push(if matches!(ch, '\u{2028}' | '\u{2029}') { '\n' } else { ch });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_rtf() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0 Tahoma;}}{\\colortbl ;\\red0\\green0\\blue0;}\
                   {\\*\\generator Foo;}\r\n\\pard\\f0\\fs24 Verse 1\\par\r\nCaf\\'e9 \\u8220?hi\\u8221?\\line two\\tab x\\par\
                   {\\*\\sdfsreal 42.5}\\uc2\\u20320??\\u22909\\'3f\\'3fend\\par\
                   \\{braces\\} back\\\\slash\\par\\'93quoted\\'94 \\u-3913?\\par}";
        assert_eq!(text(rtf), "Verse 1\nCafé “hi”\ntwo x\n你好end\n{braces} back\\slash\n“quoted” \u{f0b7}\n");
    }

    #[test]
    fn easyworship_labels() {
        let rtf = "{\\rtf1\\ansi\\sdeasyworship2\r\n{\\pard\\sdparawysiwghidden\\sdlistlevel-1\\qc{\\*\\sdfsreal 42.5}\\sdfsauto Refrein 2\\par}\r\n\
                   {\\pard\\qc\\sdfsauto sung\\par}\r\n{\\pard\\sdslidemarker\\par}\r\n{\\pard\\sdparawysiwghidden [Slot]\\par}\r\n\
                   {\\pard\\sdparawysiwghidden\\par}\r\n{\\pard end\\par}}";
        assert_eq!(text(rtf), "[Refrein 2]\nsung\n\n[Slot]\n\nend\n");
    }

    #[test]
    fn cocoa_rtf() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252\\cocoartf2580\n\\cocoatextscaling0\\cocoaplatform0\
                   {\\fonttbl\\f0\\fswiss\\fcharset0 Helvetica;}\n{\\colortbl;\\red255\\green255\\blue255;}\n\
                   {\\*\\expandedcolortbl;;}\n\\pard\\pardirnatural\\qc\\partightenfactor0\n\n\\f0\\fs120 \\cf1 \
                   Amazing grace\\\nhow sweet\\uc0\\u8232 the sound}";
        assert_eq!(text(rtf), "Amazing grace\nhow sweet\nthe sound");
    }
}
