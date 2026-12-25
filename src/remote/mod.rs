//! It only accepts connections; nothing here connects anywhere. All of the app's network code is in this folder, except
//! the one download (`crate::download`): the guard test below keeps it so.
pub mod command;
pub mod guard;
pub mod http;
pub mod search;
mod server;
#[cfg(test)]
pub(crate) mod test_site;
pub mod wire;

pub use server::{ANSWER_TIMEOUT, Asked, Counts, Server, screens_only};
#[cfg(test)]
pub(crate) use server::tests as server_tests;
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::time::Instant;

/// 80 first: the address is then only the numbers. Under QA any free port, so copies running side by side never meet.
pub fn ports(chosen: Option<u16>, qa: bool) -> Vec<u16> {
    match (chosen, qa) {
        (_, true) => vec![0],
        (Some(port), false) => vec![port],
        (None, false) => vec![80, 4747, 0],
    }
}

/// `loopback` asks the firewall nothing. The error is for the operator to read.
pub fn bind(ports: &[u16], loopback: bool) -> Result<TcpListener, String> {
    let ip = if loopback { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
    let mut last = None;
    for &port in ports {
        match TcpListener::bind((ip, port)) {
            Ok(listener) => return Ok(listener),
            Err(e) => last = Some((port, e)),
        }
    }
    let (port, e) = last.unwrap_or((0, std::io::ErrorKind::InvalidInput.into()));
    log::error!("can't listen on port {port}: {e}");
    Err(match e.kind() {
        std::io::ErrorKind::AddrInUse => t!("Another program already uses port %{port}. Pick another one under Advanced, or leave it empty.", port = port),
        std::io::ErrorKind::PermissionDenied => t!("This computer only lets administrators use port %{port}. Pick one above 1024 under Advanced, or leave it empty.", port = port),
        _ => t!("Phones and screens can't connect: %{error}", error = e.to_string()),
    }
    .into_owned())
}

/// Asks the system for the route to a reserved address (TEST-NET-1, never anyone's): a UDP connect sends nothing.
pub fn lan_ip() -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip.to_string()),
        _ => None,
    }
}

pub fn typed(host: &str, port: u16) -> String {
    match port {
        80 => host.to_string(),
        port => format!("{host}:{port}"),
    }
}

/// Capitals, which a QR code holds in fewer, bigger squares; the scheme, the host and the server's paths ignore case.
pub fn stage_qr(host: &str, port: u16) -> String {
    format!("HTTP://{}/STAGE", typed(host, port)).to_uppercase()
}

pub fn words_qr(host: &str, port: u16) -> String {
    format!("HTTP://{}/WORDS", typed(host, port)).to_uppercase()
}

/// The PIN goes in the path, not after a `?`, which would cost the code its compact capitals-and-digits mode.
pub fn remote_qr(host: &str, port: u16, pin: &str) -> String {
    format!("HTTP://{}/REMOTE/{pin}", typed(host, port)).to_uppercase()
}

/// "123 456".
pub fn grouped(pin: &str) -> String {
    match pin.split_at_checked(3) {
        Some((a, b)) if pin.len() == 6 => format!("{a} {b}"),
        _ => pin.to_string(),
    }
}

/// The wall clock at the first call, then the steady clock, so times sent stay comparable even if the system's clock
/// is set meanwhile. Pages only compare them with the `now` the stream sent.
pub fn ms(at: Instant) -> i64 {
    static ORIGIN: std::sync::OnceLock<(Instant, i64)> = std::sync::OnceLock::new();
    let &(origin, wall) = ORIGIN.get_or_init(|| (Instant::now(), (crate::platform::now() * 1000.) as i64));
    let nanos = match at.checked_duration_since(origin) {
        Some(after) => after.as_nanos() as i128,
        None => -(origin.duration_since(at).as_nanos() as i128),
    };
    // Rounded down on both sides of the origin, so equal distances stay equal.
    wall + nanos.div_euclid(1_000_000) as i64
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub port: Option<u16>,
    /// In the interface language.
    pub error: Option<String>,
    /// Pages for a video stream count as screens.
    pub screens: usize,
    pub phones: usize,
    /// At most a second old.
    pub readers: usize,
}

impl gpui_kit::Global for Status {}

#[cfg(test)]
mod tests {
    use super::{bind, grouped, ms, ports, remote_qr, stage_qr, typed, words_qr};
    use std::path::Path;
    use std::time::{Duration, Instant};

    #[test]
    fn automatic_tries_80_then_4747_then_any_and_a_typed_port_alone() {
        assert_eq!(ports(None, false), [80, 4747, 0]);
        assert_eq!(ports(Some(8080), false), [8080]);
        assert_eq!(ports(None, true), [0]);
        assert_eq!(ports(Some(8080), true), [0]);
        assert_eq!(typed("192.168.1.20", 80), "192.168.1.20");
        assert_eq!(typed("192.168.1.20", 4747), "192.168.1.20:4747");
        assert_eq!(stage_qr("192.168.1.20", 80), "HTTP://192.168.1.20/STAGE");
        assert_eq!(stage_qr("10.0.0.5", 4747), "HTTP://10.0.0.5:4747/STAGE");
        assert_eq!(words_qr("10.0.0.5", 4747), "HTTP://10.0.0.5:4747/WORDS");
        assert_eq!(remote_qr("192.168.1.20", 80, "042117"), "HTTP://192.168.1.20/REMOTE/042117");
        assert_eq!(remote_qr("10.0.0.5", 4747, "042117"), "HTTP://10.0.0.5:4747/REMOTE/042117");
        assert_eq!((grouped("042117"), grouped("12")), ("042 117".into(), "12".into()));
    }

    #[test]
    fn a_taken_port_moves_on_and_a_typed_one_says_so() {
        let taken = bind(&[0], true).unwrap();
        let port = taken.local_addr().unwrap().port();
        let next = bind(&[port, 0], true).unwrap();
        assert_ne!(next.local_addr().unwrap().port(), port);
        let error = bind(&[port], true).unwrap_err();
        assert!(error.contains(&port.to_string()), "{error}");
    }

    #[test]
    fn times_sent_keep_their_order_and_distance() {
        let now = Instant::now();
        let (a, b) = (ms(now), ms(now + Duration::from_secs(90)));
        assert_eq!(b - a, 90_000);
        assert_eq!(a - ms(now - Duration::from_secs(5)), 5_000);
    }

    /// Ways out, lowercase, and the only file each may be named in. Words of letters are matched whole.
    const WAYS_OUT: [(&str, &str); 26] = [
        ("nsurlsession", "src/platform/macos_fetch.rs"),
        ("nsurlconnection", ""),
        ("nwconnection", ""),
        ("cfnetwork", ""),
        ("cfstream", ""),
        ("nsstream", ""),
        ("contentsofurl", ""),
        ("winhttp", "src/platform/windows_fetch.rs"),
        ("networking::", "src/platform/windows_fetch.rs"),
        ("winsock", ""),
        ("web::http", ""),
        ("wininet", ""),
        ("urldownloadto", ""),
        ("curl", "src/platform/linux_fetch.rs"),
        ("wget", "src/platform/linux_fetch.rs"),
        ("powershell", ""),
        ("platform::fetch", "src/download.rs"),
        ("download::get", "src/operator/download.rs"),
        ("::connect(", ""),
        ("::connect_timeout(", ""),
        (".connect(", ""),
        ("send_to(", ""),
        ("socket(", ""),
        ("http_client", ""),
        ("reqwest", ""),
        ("ureq", ""),
    ];

    /// (module, its way out, the only file that may import it).
    const IMPORTS: [(&str, &str, &str); 2] =
        [("platform", "fetch", "src/download.rs"), ("download", "get", "src/operator/download.rs")];

    /// The lines of `text`, the source file `name`, with network code that isn't allowed there.
    fn network_code(name: &str, text: &str) -> Vec<String> {
        const NETWORK: [&str; 6] = ["std::net", "smol::net", "async_net", "TcpListener", "TcpStream", "UdpSocket"];
        const LINES: [(&str, &str); 5] = [
            // Where there is no downloader, this only says so.
            ("src/platform/other.rs", "pub fn fetch(_url: &str, _size: usize, _progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, super::FetchError> {"),
            // The single-instance socket: a Unix one, not the network.
            ("src/platform/linux.rs", "let mut stream = UnixStream::connect(sock)?;"),
            ("src/platform/linux.rs", "stream.shutdown(std::net::Shutdown::Write)?;"),
            // `lan_ip` sends nothing.
            ("src/remote/mod.rs", "socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;"),
            ("src/download.rs", "Problem::NoDownloader => t!(\"This system has no program to download with. Install curl or wget and try again, or get \\"),
        ];
        let inside = name.starts_with("src/remote/");
        let (mut in_tests, mut above) = (false, "");
        let mut found = vec![];
        for (ix, raw) in text.lines().enumerate() {
            let line = raw.trim();
            in_tests = raw != "}" && (in_tests || above == "#[cfg(test)]" && line.ends_with("mod tests {"));
            above = line;
            let lower = line.to_lowercase();
            let names = |way: &str| {
                lower.match_indices(way).any(|(at, _)| {
                    let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
                    way.len() > 4 || !letter(lower[..at].chars().next_back()) && !letter(lower[at + way.len()..].chars().next())
                })
            };
            let imports = line.starts_with("use ") || line.starts_with("pub") && line.contains(" use ");
            let import = if imports { text.lines().skip(ix).collect::<Vec<_>>().join(" ") } else { String::new() };
            let import = import.split(';').next().unwrap_or_default();
            let words: Vec<&str> = import.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
            // Under another name, or all at once, the way out itself couldn't be seen.
            let hidden = words.contains(&"as") || import.contains('*');
            let imported = IMPORTS.iter().any(|(module, way, file)| {
                *file != name && words.contains(module) && (hidden || words.contains(way))
            });
            // Beside the downloaders, where nothing else says `platform`.
            let mut said = line.split(|c: char| !c.is_alphanumeric() && c != '_');
            let beside = match name.strip_prefix("src/platform/") {
                Some("mod.rs") => line.contains("fetch("),
                Some(file) => !file.ends_with("fetch.rs") && said.any(|word| word == "fetch" || word.ends_with("_fetch")),
                None => false,
            };
            let out = (imported || beside || WAYS_OUT.iter().any(|(way, file)| *file != name && names(way))) && !(inside && in_tests);
            let listens = !inside && NETWORK.iter().any(|n| line.contains(n));
            if (out || listens) && !LINES.contains(&(name, line)) {
                found.push(format!("{name}:{}: {line}", ix + 1));
            }
        }
        found
    }

    #[test]
    fn network_code_stays_in_remote() {
        let mut found = vec![];
        let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    stack.push(path);
                } else if name.ends_with(".rs") {
                    found.extend(network_code(&name, &std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let found = found.join("\n");
        let why = "the app connects to the internet only when someone presses Download, through src/download.rs and its \
            src/platform/*_fetch.rs; all other network code belongs in src/remote/, which only listens for local devices";
        assert!(found.is_empty(), "{why}:\n{found}");
    }

    #[test]
    fn the_guard_sees_every_way_out() {
        let planted = [
            ("src/song.rs", "let session = NSURLSession::sharedSession();"),
            ("src/platform/macos.rs", "let session = NSURLSession::sharedSession();"),
            ("src/platform/windows.rs", "use Win32::Networking::WinHttp::*;"),
            ("src/platform/windows_fetch.rs", "let client = Web::Http::HttpClient::new()?;"),
            ("src/platform/linux.rs", "Command::new(\"curl\")"),
            ("src/platform/linux_media.rs", "Command::new(\"/usr/bin/wget\")"),
            ("src/operator/mod.rs", "let bytes = platform::fetch(url, size, &mut |_| true)?;"),
            ("src/main.rs", "std::thread::spawn(|| download::get(&stop, &mut |_| {}));"),
            ("src/download.rs", "let stream = TcpStream::connect(address)?;"),
            ("src/remote/server.rs", "let stream = TcpStream::connect(address)?;"),
            ("src/remote/server.rs", "Command::new(\"curl\")"),
            ("src/backup.rs", "cx.http_client().get(url, body, true)"),
            ("src/bible.rs", "use std::net::ToSocketAddrs;"),
            ("src/platform/macos.rs", "let data = NSData::dataWithContentsOfURL(&url);"),
            ("src/platform/linux.rs", "let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };"),
            ("src/platform/linux.rs", "let fetched = super::fetch(url, size, &mut |_| true)?;"),
            ("src/platform/linux.rs", "use super::{fetch, instance};"),
            ("src/platform/linux.rs", "let file = fetch(url, size, &mut |_| true)?;"),
            ("src/platform/linux_pdf.rs", "use super::linux_fetch;"),
            ("src/platform/windows.rs", "let file = super::windows_fetch::fetch(url, size, &mut |_| true)?;"),
            ("src/platform/mod.rs", "let file = fetch(url, size, &mut |_| true)?;"),
            ("src/platform/windows.rs", "use Win32::Networking::WinSock::{WSAStartup, connect};"),
            ("src/platform/windows.rs", "use Networking::Sockets::StreamSocket;"),
            ("src/platform/windows.rs", "Command::new(\"PowerShell.exe\")"),
            ("src/remote/server.rs", "socket.send_to(&bytes, address)?;"),
            ("src/remote/mod.rs", "socket.connect(address)?;"),
            ("src/remote/server.rs", "let stream = TcpStream::connect_timeout(&address, PATIENCE)?;"),
            ("src/remote/server.rs", "let stream = Async::<TcpStream>::connect(address).await?;"),
            ("src/song.rs", "use crate::platform::{self, fetch};"),
            ("src/song.rs", "use crate::{db::Db, download::{self, get}};"),
            ("src/song.rs", "use crate::platform as os;"),
            ("src/song.rs", "pub(crate) use crate::download::*;"),
        ];
        for (file, line) in planted {
            assert_eq!(network_code(file, &format!("fn x() {{\n    {line}\n}}")), [format!("{file}:2: {line}")]);
        }
        let wrapped = "use crate::platform::{\n    self,\n    fetch,\n};";
        assert_eq!(network_code("src/song.rs", wrapped), ["src/song.rs:1: use crate::platform::{"]);
        // Only the tests themselves may connect, not what stands around them.
        let around = "#[cfg(test)]\nmod test_site;\na::connect(b);\n#[cfg(test)]\nmod tests {\n    a::connect(b);\n}\na::connect(c);";
        let found = ["src/remote/server.rs:3: a::connect(b);", "src/remote/server.rs:8: a::connect(c);"];
        assert_eq!(network_code("src/remote/server.rs", around), found);
        let fine = [
            ("src/platform/macos_fetch.rs", "let session = NSURLSession::sharedSession();"),
            ("src/platform/mod.rs", "pub use linux_fetch::fetch;"),
            ("src/download.rs", "let fetched = platform::fetch(url, SIZE, &mut |got| {"),
            ("src/remote/server.rs", "use std::net::{TcpListener, TcpStream};"),
            ("src/song.rs", "use crate::{download::{self, Download}, platform};"),
            ("src/operator/output_window.rs", "match send_to_running(&name, urls) {"),
            ("src/output.rs", "let curls = curly(text);"),
        ];
        for (file, text) in fine {
            assert_eq!(network_code(file, text), [""; 0]);
        }
    }
}
