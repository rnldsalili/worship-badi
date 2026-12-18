//! `worshipbadi://` command URLs (Stream Deck, Shortcuts, `open` in Terminal). macOS hands them
//! to the bundled app; `main` passes each one to the operator. Parsing only: no network.
//! A double-clicked service package comes the same way, as a path or a `file:` URL (`package_path`).
use std::path::{Path, PathBuf};

/// What a command URL asks the operator to do.
#[derive(Clone, Debug, PartialEq)]
pub enum UrlCommand {
    Next,
    Previous,
    First,
    Last,
    Clear,
    Black,
    /// Show or hide the output window.
    Output,
    /// Turn the stage display on or off.
    Stage,
    /// Show or leave the logo screen, like L.
    Logo,
    /// Lock or unlock the output, like ⌘L.
    Lock,
    NextItem,
    PreviousItem,
    /// Service item n, counted from 1.
    Item(usize),
    /// A song by id or title.
    Song(String),
    /// A Bible reference, read in the Bible tab's translation.
    Bible(String),
    /// Hide the audience message.
    HideMessage,
    /// Show or hide the corner overlay.
    Overlay,
    /// Clear text, background, message, overlay and captions at once, like ⇧Esc.
    ClearAll,
    /// Turn live captions of the sermon on or off, like ⌘⇧C.
    Captions,
}

/// The command URLs and service packages among a launch's arguments: Windows and Linux start the app with a
/// clicked link or file as one. A package's path is made absolute, since a copy already running has another
/// working folder. Anything else (another file, a flag, a path that isn't UTF-8) is ignored.
pub fn urls_in_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<String> {
    let ours = |a: String| match package_path(&a) {
        Some(path) => std::path::absolute(path).ok()?.into_os_string().into_string().ok(),
        None => is_command(&a).then_some(a),
    };
    args.into_iter().filter_map(|a| a.into_string().ok()).filter_map(ours).collect()
}

fn is_command(arg: &str) -> bool {
    arg.split_once(':').is_some_and(|(scheme, _)| scheme.trim().eq_ignore_ascii_case("worshipbadi"))
}

/// The service package `arg` names, as a path or as a `file:` URL (macOS hands a file over as one, and a Linux
/// desktop may). Never from a `worshipbadi:` link: any web page can open those, and none may name a file.
pub fn package_path(arg: &str) -> Option<PathBuf> {
    let path = match arg.strip_prefix("file://") {
        Some(path) => decode(path)?,
        None => arg.to_string(),
    };
    (!is_command(arg) && crate::package::is_package(Path::new(&path))).then(|| path.into())
}

/// Reads `worshipbadi://<command>[/<argument>]`. The scheme and command ignore case, extra
/// slashes, a query and a fragment; the argument is percent-decoded. None for anything else.
pub fn parse_command_url(url: &str) -> Option<UrlCommand> {
    let url = url.trim();
    let (scheme, rest) = url.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("worshipbadi") {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or_default().trim_matches('/');
    let (command, arg) = rest.split_once('/').unwrap_or((rest, ""));
    let arg = arg.trim_matches('/');
    let text = || Some(decode(arg)?.trim().to_string()).filter(|s| !s.is_empty());
    use UrlCommand::*;
    let bare = |cmd: UrlCommand| arg.is_empty().then_some(cmd);
    match command.to_ascii_lowercase().as_str() {
        "next" => bare(Next),
        "previous" => bare(Previous),
        "first" => bare(First),
        "last" => bare(Last),
        "clear" => bare(Clear),
        "black" => bare(Black),
        "output" => bare(Output),
        "stage" => bare(Stage),
        "logo" => bare(Logo),
        "lock" => bare(Lock),
        "item" => match arg.to_ascii_lowercase().as_str() {
            "next" => Some(NextItem),
            "previous" => Some(PreviousItem),
            n => n.parse().ok().filter(|&n| n > 0).map(Item),
        },
        "song" => text().map(Song),
        "bible" => text().map(Bible),
        "message" => arg.eq_ignore_ascii_case("hide").then_some(HideMessage),
        "overlay" => bare(Overlay),
        "clearall" => bare(ClearAll),
        "captions" => bare(Captions),
        _ => None,
    }
}

/// Percent-decoding; None for a broken escape or bytes that aren't UTF-8.
fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::{UrlCommand::*, package_path, parse_command_url as parse, urls_in_args};
    use std::path::Path;

    #[test]
    fn only_command_urls_and_packages_are_taken_from_arguments() {
        let args = ["worshipbadi://next", "--flag", "Sunday.wbservice", "song.txt", "WorshipBadi://song/1", "http://x", "worshipbadi:"];
        // Absolute, for a running copy with another working folder.
        let package = std::env::current_dir().unwrap().join("Sunday.wbservice");
        let taken = ["worshipbadi://next", package.to_str().unwrap(), "WorshipBadi://song/1", "worshipbadi:"];
        assert_eq!(urls_in_args(args.map(Into::into)), taken);
        assert!(urls_in_args([]).is_empty());
    }

    #[test]
    fn packages_come_as_paths_or_file_urls() {
        let is = |arg, path: &str| assert_eq!(package_path(arg).as_deref(), Some(Path::new(path)), "{arg}");
        is("/home/ana/Sunday 50%25.wbservice", "/home/ana/Sunday 50%25.wbservice");
        is(r"C:\Services\Sunday.WBSERVICE", r"C:\Services\Sunday.WBSERVICE");
        is("file:///home/ana/Culto%20de%20a%C3%B1o.wbservice", "/home/ana/Culto de año.wbservice");
        for arg in ["", "file:///home/ana/song.txt", "file:///home/%zz.wbservice", "/home/ana/Sunday.zip", "worshipbadi://next"] {
            assert_eq!(package_path(arg), None, "{arg}");
        }
        // A link a web page opened never reaches a file.
        for link in ["worshipbadi://song/x.wbservice", "WorshipBadi:/tmp/x.wbservice", " worshipbadi:x.wbservice"] {
            assert_eq!(package_path(link), None, "{link}");
            assert_eq!(urls_in_args([link.into()]), [link]);
        }
    }

    #[test]
    fn slide_and_output_commands() {
        assert_eq!(parse("worshipbadi://next"), Some(Next));
        assert_eq!(parse("worshipbadi://previous"), Some(Previous));
        assert_eq!(parse("worshipbadi://first"), Some(First));
        assert_eq!(parse("worshipbadi://last"), Some(Last));
        assert_eq!(parse("worshipbadi://clear"), Some(Clear));
        assert_eq!(parse("worshipbadi://black"), Some(Black));
        assert_eq!(parse("worshipbadi://output"), Some(Output));
        assert_eq!(parse("worshipbadi://stage"), Some(Stage));
        assert_eq!(parse("worshipbadi://Logo/"), Some(Logo));
        assert_eq!(parse("worshipbadi://lock"), Some(Lock));
        assert_eq!(parse("worshipbadi://lock/now"), None);
    }

    #[test]
    fn layer_commands() {
        assert_eq!(parse("worshipbadi://message/hide"), Some(HideMessage));
        assert_eq!(parse("worshipbadi://Message/HIDE/"), Some(HideMessage));
        assert_eq!(parse("worshipbadi://message"), None);
        assert_eq!(parse("worshipbadi://message/show"), None);
        assert_eq!(parse("worshipbadi://overlay"), Some(Overlay));
        assert_eq!(parse("worshipbadi://overlay/on"), None);
        assert_eq!(parse("worshipbadi://clearall"), Some(ClearAll));
        assert_eq!(parse("worshipbadi://ClearAll?x=1"), Some(ClearAll));
        assert_eq!(parse("worshipbadi://clear/all"), None);
        assert_eq!(parse("worshipbadi://captions"), Some(Captions));
        assert_eq!(parse("worshipbadi://Captions/?from=deck"), Some(Captions));
        assert_eq!(parse("worshipbadi://captions/on"), None);
        assert_eq!(parse("worshipbadi://caption"), None);
    }

    #[test]
    fn case_slashes_query_and_fragment_are_ignored() {
        assert_eq!(parse("WorshipBadi://NEXT"), Some(Next));
        assert_eq!(parse("worshipbadi://next/"), Some(Next));
        assert_eq!(parse("worshipbadi:///next//"), Some(Next));
        assert_eq!(parse("worshipbadi:next"), Some(Next));
        assert_eq!(parse("  worshipbadi://next?from=deck#x "), Some(Next));
        assert_eq!(parse("worshipbadi://Item/Next/"), Some(NextItem));
    }

    #[test]
    fn service_items() {
        assert_eq!(parse("worshipbadi://item/next"), Some(NextItem));
        assert_eq!(parse("worshipbadi://item/previous"), Some(PreviousItem));
        assert_eq!(parse("worshipbadi://item/3"), Some(Item(3)));
        assert_eq!(parse("worshipbadi://item/0"), None);
        assert_eq!(parse("worshipbadi://item/-1"), None);
        assert_eq!(parse("worshipbadi://item/two"), None);
        assert_eq!(parse("worshipbadi://item"), None);
    }

    #[test]
    fn songs_and_passages_are_decoded() {
        assert_eq!(parse("worshipbadi://song/Amazing%20Grace"), Some(Song("Amazing Grace".into())));
        assert_eq!(parse("worshipbadi://song/42"), Some(Song("42".into())));
        // An encoded slash stays in the title; a raw one does too.
        assert_eq!(parse("worshipbadi://song/AC%2FDC"), Some(Song("AC/DC".into())));
        assert_eq!(parse("worshipbadi://song/Here/I am/"), Some(Song("Here/I am".into())));
        assert_eq!(parse("worshipbadi://song/Caf%C3%A9"), Some(Song("Café".into())));
        assert_eq!(parse("worshipbadi://bible/John%203%3A16-18"), Some(Bible("John 3:16-18".into())));
        assert_eq!(parse("worshipbadi://BIBLE/jn 3:16"), Some(Bible("jn 3:16".into())));
    }

    #[test]
    fn bad_urls_are_refused() {
        for url in [
            "",
            "worshipbadi://",
            "worshipbadi://jump",
            "worshipbadi://next/extra",
            "worshipbadi://song",
            "worshipbadi://song/%20",
            "worshipbadi://song/%",
            "worshipbadi://song/%4",
            "worshipbadi://song/%zz",
            "worshipbadi://song/%FF",
            "worshipbadi://bible/",
            "http://next",
            "worshipbadix://next",
            "next",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
    }
}
