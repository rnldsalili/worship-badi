//! The language of the app's own text. Every string a user reads goes through rust-i18n's `t!`,
//! keyed by its English text, with its translations in `locales/*.yml` (rules and glossary:
//! docs/agents/i18n.md). Which language shows: the `ui_language` setting, else the system's.
use crate::library::Library;
use gpui_kit::*;

/// Marks a literal as a translation key that a later `t!(value)` looks up, so the drift test
/// below finds it: `const TABS: [&str; 2] = [tk!("Text"), tk!("Layout")];`.
macro_rules! tk {
    ($key:literal) => {
        $key
    };
}

/// The setting holding the chosen language's code; empty or missing = the system's language.
pub const SETTING: &str = "ui_language";

/// Every language the app speaks, each with its name in itself. English is the source.
pub const LANGUAGES: [(&str, &str); 6] = [
    ("en", "English"),
    ("fil", "Filipino"),
    ("es", "Español"),
    ("pt-BR", "Português (Brasil)"),
    ("ko", "한국어"),
    ("id", "Bahasa Indonesia"),
];

/// Set again whenever the language changes. A view that keeps text it made earlier (an input's
/// placeholder, a list's items, a window title) observes it to make that text again.
pub struct Language;

impl Global for Language {}

/// Shows the app in the language the `ui_language` setting picks: our strings, the kit's, the
/// menus and every window, at once. Needs the `Library` global.
pub fn apply(cx: &mut App) {
    let chosen = cx.global::<Library>().db.setting(SETTING).ok().flatten().unwrap_or_default();
    let code = resolve(&chosen, &system_languages());
    rust_i18n::set_locale(code);
    // The kit reads the same global today; set through its API too in case its rust-i18n ever differs.
    gpui_kit::component::set_locale(code);
    cx.set_global(Language);
    cx.set_menus(crate::menus());
    cx.refresh_windows();
}

/// The language the system's preferences pick, which an empty `ui_language` follows.
pub fn system_language() -> &'static str {
    resolve("", &system_languages())
}

/// The language `code` in itself ("Español"); the code when it isn't one of `LANGUAGES`.
pub fn name(code: &str) -> &str {
    LANGUAGES.iter().find(|(c, _)| *c == code).map_or(code, |(_, name)| name)
}

/// The supported language for a BCP 47 tag ("pt-PT", "en_US", "tl"), by its language subtag.
fn supported(tag: &str) -> Option<&'static str> {
    let lang = tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    Some(match lang.as_str() {
        "en" => "en",
        "fil" | "tl" => "fil",
        "es" => "es",
        "pt" => "pt-BR",
        "ko" => "ko",
        "id" | "in" => "id",
        _ => return None,
    })
}

/// `chosen` when it is supported, else the first supported of the `preferred` tags, else English.
fn resolve(chosen: &str, preferred: &[String]) -> &'static str {
    supported(chosen).or_else(|| preferred.iter().find_map(|tag| supported(tag))).unwrap_or("en")
}

/// The system's preferred languages, most preferred first (`platform::preferred_languages`).
fn system_languages() -> Vec<String> {
    crate::platform::preferred_languages()
}

/// The locale for dates and times, for `platform`'s date functions: the app's language with the
/// system's region and preferences ("es" + en_PH → es_PH), so a date reads in the interface
/// language but keeps local conventions. None: the system's own locale, its preferences included.
pub fn formatter_locale() -> Option<String> {
    locale_id(&rust_i18n::locale(), &crate::platform::locale_id())
}

/// The system's locale identifier with its language swapped for `app`'s; None when it already
/// speaks it, so its own settings (a 24-hour clock…) stay as they are.
fn locale_id(app: &str, system: &str) -> Option<String> {
    if supported(system) == Some(app) {
        return None;
    }
    let lang = app.split('-').next().unwrap_or(app);
    // The region and any @keywords stay: "en_PH@rg=phzzzz" → "es_PH@rg=phzzzz"; Windows names
    // join with '-': "en-PH" → "es-PH". A Mac script subtag stays out: "zh-Hans_CN" → "es_CN".
    let rest = system.find(['_', '@']).or_else(|| system.find('-')).map_or("", |at| &system[at..]);
    Some(format!("{lang}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::{LANGUAGES, locale_id, resolve};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    #[test]
    fn language_follows_the_setting_then_the_mac() {
        let mac = |tags: &[&str]| tags.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve("ko", &mac(&["es-ES"])), "ko");
        assert_eq!(resolve("", &mac(&["de-DE", "pt-PT", "en-US"])), "pt-BR", "the first supported one");
        assert_eq!(resolve("", &mac(&["tl-PH"])), "fil");
        assert_eq!(resolve("", &mac(&["in"])), "id");
        assert_eq!(resolve("", &mac(&["es_419"])), "es");
        assert_eq!(resolve("", &mac(&["de", "ja"])), "en");
        assert_eq!(resolve("xx", &mac(&[])), "en", "an unknown setting follows the Mac");
        for (code, _) in LANGUAGES {
            assert_eq!(resolve(code, &[]), code);
        }
    }

    #[test]
    fn dates_take_the_app_language_and_the_mac_region() {
        assert_eq!(locale_id("es", "en_PH"), Some("es_PH".into()));
        assert_eq!(locale_id("pt-BR", "en_US@rg=gbzzzz"), Some("pt_US@rg=gbzzzz".into()));
        assert_eq!(locale_id("ko", "en"), Some("ko".into()));
        assert_eq!(locale_id("en", "en_GB"), None, "the Mac's own locale, preferences included");
        assert_eq!(locale_id("fil", "tl_PH"), None);
        assert_eq!(locale_id("es", "en-PH"), Some("es-PH".into()), "a Windows locale name");
        assert_eq!(locale_id("es", "zh-Hans_CN"), Some("es_CN".into()));
    }

    /// Tests run in English: rust-i18n's locale is one global for the process and tests run in
    /// parallel, so no test may change it. Name the locale in `t!` instead.
    #[test]
    fn missing_translations_fall_back_to_english() {
        assert_eq!(t!("Save", locale = "es"), "Guardar");
        assert_eq!(t!("Save", locale = "pt-BR"), "Salvar");
        assert_eq!(t!("Save"), "Save");
        // A language with no translations at all gets the `en` value, not the key.
        let context_key = "Slide|transition style";
        assert_eq!(t!(context_key, locale = "de"), "Slide");
        // A key in no file shows as written, placeholders filled.
        let unknown = "Not in any file: %{n}";
        assert_eq!(t!(unknown, locale = "ko", n = 3), "Not in any file: 3");
    }

    /// Keys looked up only from data that no `t!("…")` or `tk!("…")` literal names.
    const DYNAMIC: &[&str] = &[];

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

    /// A Rust string literal's value, from just after its opening quote.
    fn literal(rest: &str) -> String {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => return out,
                '\\' => match chars.next().unwrap() {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex: String = chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                    }
                    // A line continuation skips the newline and the next line's indent.
                    '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        panic!("unterminated string literal: {rest:.40}")
    }

    /// Every literal key in a `t!("…")` or `tk!("…")` in `src/`, and the remote page's, with the first file using it.
    fn source_keys() -> BTreeMap<String, String> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        rust_files(&src, &mut files);
        // Split so this file's own needles aren't found.
        let needles = [["t", "!("].concat(), ["tk", "!("].concat()];
        let mut found = BTreeMap::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let name = file.strip_prefix(&src).unwrap().display().to_string();
            for needle in &needles {
                for (at, _) in text.match_indices(needle.as_str()) {
                    let before = text[..at].chars().next_back();
                    let line = text[..at].rsplit('\n').next().unwrap_or_default();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') || line.trim_start().starts_with("//") {
                        continue;
                    }
                    // `t!(label)` looks up a key held in a variable: a `tk!` marks where it comes from.
                    if let Some(rest) = text[at + needle.len()..].trim_start().strip_prefix('"') {
                        found.entry(literal(rest)).or_insert_with(|| name.clone());
                    }
                }
            }
        }
        // Some pages' scripts look their words up by `t('…')`.
        for word in ["/remote.js", "/words.js"].into_iter().flat_map(crate::remote::http::words_of) {
            found.entry(word).or_insert_with(|| "remote/web".to_string());
        }
        found
    }

    /// One key of a locale file: where it is and its text in each of `LANGUAGES`, in order.
    struct Entry {
        file: String,
        values: Vec<String>,
    }

    /// Reads `locales/`: v2 files in the strict form below, so this test needn't parse all of
    /// YAML (and the cross-check against rust-i18n catches any reading that differs).
    ///
    /// ```yaml
    /// _version: 2
    /// "Show or hide outputs":
    ///   en: "Show or hide outputs"
    ///   fil: "…"   # then es, pt-BR, ko, id: every language, in `LANGUAGES` order
    /// ```
    fn locale_files(errors: &mut Vec<String>) -> BTreeMap<String, Entry> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        paths.sort();
        let mut keys: BTreeMap<String, Entry> = BTreeMap::new();
        for path in paths {
            let file = format!("locales/{}", path.file_name().unwrap().to_string_lossy());
            if path.extension().is_none_or(|e| e != "yml") {
                errors.push(format!("{file}: only .yml files go in locales/ (rust-i18n reads every file there)"));
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let mut version = false;
            let mut key: Option<String> = None;
            // Inside a duplicate key: its lines were reported with it.
            let mut duplicate = false;
            for (n, line) in text.lines().enumerate() {
                let at = format!("{file}:{}", n + 1);
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if !version {
                    version = line == "_version: 2";
                    if !version {
                        errors.push(format!("{at}: the first line must be `_version: 2`"));
                        break;
                    }
                } else if let Some(quoted) = line.strip_suffix(':').filter(|l| l.starts_with('"')) {
                    let Ok(k) = serde_json::from_str::<String>(quoted) else {
                        errors.push(format!("{at}: a key is one double-quoted string followed by `:`"));
                        continue;
                    };
                    if let Some(old) = keys.get(&k) {
                        errors.push(format!("{at}: \"{k}\" is already defined in {}: keep one", old.file));
                        (key, duplicate) = (None, true);
                        continue;
                    }
                    duplicate = false;
                    keys.insert(k.clone(), Entry { file: file.clone(), values: vec![] });
                    key = Some(k);
                } else if let (Some(k), Some((code, value))) = (&key, line.strip_prefix("  ").and_then(|l| l.split_once(": "))) {
                    let entry = keys.get_mut(k).unwrap();
                    let expected = LANGUAGES.get(entry.values.len()).map_or("nothing", |l| l.0);
                    match serde_json::from_str::<String>(value) {
                        Ok(value) if code == expected => entry.values.push(value),
                        Ok(_) => errors.push(format!("{at}: \"{k}\" expects `{expected}` here (languages in LANGUAGES order)")),
                        Err(_) => errors.push(format!("{at}: a translation is one double-quoted string")),
                    }
                } else if !(duplicate && line.starts_with("  ")) {
                    errors.push(format!("{at}: expected `\"key\":` or `  code: \"text\"`"));
                }
            }
        }
        keys
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split("%{").skip(1).filter_map(|s| s.split_once('}')).map(|(name, _)| name).collect()
    }

    #[test]
    fn every_key_is_translated_and_used() {
        let mut errors = vec![];
        let used = source_keys();
        assert!(used.len() > 100, "found only {} keys in src/: is the scanner broken?", used.len());
        let keys = locale_files(&mut errors);
        for (key, file) in &used {
            if !keys.contains_key(key) {
                errors.push(format!("src/{file}: \"{key}\" is in no locales/*.yml file"));
            }
        }
        for (key, entry) in &keys {
            let file = &entry.file;
            if !used.contains_key(key) && !DYNAMIC.contains(&key.as_str()) {
                errors.push(format!("{file}: \"{key}\" is used nowhere in src/ (looked up from data? add it to DYNAMIC)"));
            }
            if entry.values.len() != LANGUAGES.len() {
                errors.push(format!("{file}: \"{key}\" needs all of en, fil, es, pt-BR, ko, id"));
                continue;
            }
            // English text is the key; a `|` adds a context for a word that translates two ways.
            let english = key.split('|').next().unwrap_or_default();
            if entry.values[0] != english {
                errors.push(format!("{file}: \"{key}\" must have en: \"{english}\""));
            }
            let wanted = placeholders(&entry.values[0]);
            for ((code, _), value) in LANGUAGES.iter().zip(&entry.values) {
                if value.trim().is_empty() {
                    errors.push(format!("{file}: \"{key}\" has no {code} text"));
                } else if placeholders(value) != wanted {
                    errors.push(format!("{file}: \"{key}\" in {code} has placeholders {:?}, en has {wanted:?}", placeholders(value)));
                }
                // What rust-i18n loaded must be what this test read.
                let loaded = crate::_rust_i18n_try_translate(code, key);
                if loaded.as_deref() != Some(value.as_str()) {
                    errors.push(format!("{file}: \"{key}\" in {code} loads as {loaded:?}, not {value:?}"));
                }
            }
        }
        let mut codes: Vec<String> = crate::_rust_i18n_available_locales().into_iter().map(|c| c.into_owned()).collect();
        let mut expected: Vec<String> = LANGUAGES.iter().map(|l| l.0.to_string()).collect();
        codes.sort();
        expected.sort();
        if codes != expected {
            errors.push(format!("locales/ defines languages {codes:?}, not {expected:?}"));
        }
        assert!(errors.is_empty(), "{} problems with translations (docs/agents/i18n.md):\n{}", errors.len(), errors.join("\n"));
    }
}
