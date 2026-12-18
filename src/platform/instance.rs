//! The OS-free half of "one running copy per library" (`claim_instance`): the name a running copy
//! is reached by and what a later launch sends it. Windows uses them for its named pipe, Linux for
//! its Unix socket (docs/agents/platform.md).
use std::path::Path;

/// The most a later launch may send: its command URLs and service package paths, which are short.
pub const MESSAGE_MAX: usize = 64 * 1024;

/// One name per user and library, so two accounts, or a scratch library (`WORSHIP_BADI_DB`) beside
/// the real one, never meet. The caller makes `library` absolute (and lowercase where case doesn't
/// matter) first.
pub fn instance_name(user: &str, library: &Path) -> String {
    // FNV-1a: the same in every build, unlike std's hasher, so an old and a new copy agree.
    let key = format!("{user}\0{}", library.to_string_lossy());
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("worship-badi-{hash:016x}")
}

/// A launch's command URLs and service package paths, one per line; none just asks the running copy to come to the front.
pub fn encode_message(urls: &[String]) -> Vec<u8> {
    urls.join("\n").into_bytes()
}

/// The lines another launch sent: untrusted text that only `command_url` reads later. None when
/// it is over `MESSAGE_MAX` or not UTF-8.
pub fn decode_message(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MESSAGE_MAX {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    Some(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_differ_by_user_and_library_and_stay_put() {
        let real = instance_name("ana", Path::new(r"c:\users\ana\appdata\local\worship-badi\library.db"));
        assert_eq!(real, instance_name("ana", Path::new(r"c:\users\ana\appdata\local\worship-badi\library.db")));
        assert_ne!(real, instance_name("ben", Path::new(r"c:\users\ana\appdata\local\worship-badi\library.db")));
        assert_ne!(real, instance_name("ana", Path::new(r"c:\temp\wb\library.db")));
        // Fixed, so a new version still finds an old running copy.
        assert_eq!(instance_name("", Path::new("")), "worship-badi-af63bd4c8601b7df");
        assert!(real.starts_with("worship-badi-") && real.len() == 29, "{real}");
    }

    #[test]
    fn messages_round_trip_and_refuse_junk() {
        let urls = vec!["worshipbadi://next".to_string(), "worshipbadi://song/Amazing%20Grace".to_string()];
        assert_eq!(decode_message(&encode_message(&urls)), Some(urls));
        assert_eq!(decode_message(&encode_message(&[])), Some(vec![]));
        assert_eq!(decode_message(b" worshipbadi://next \r\n\r\n"), Some(vec!["worshipbadi://next".to_string()]));
        assert_eq!(decode_message(&[0xff, 0xfe]), None);
        assert_eq!(decode_message(&vec![b'a'; MESSAGE_MAX + 1]), None);
        assert!(decode_message(&vec![b'a'; MESSAGE_MAX]).is_some());
    }
}
