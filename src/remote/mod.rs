//! The optional local-network server ([remote](../../docs/features/remote.md)): off unless Settings → Remote turns it
//! on, it answers browsers on the same network (a TV, a tablet, a phone) with the wireless stage display. It only
//! accepts connections; nothing here connects anywhere. All of the app's network code is in this folder: the guard
//! test below keeps it there.
pub mod command;
pub mod guard;
pub mod http;
pub mod search;
mod server;
pub mod wire;

pub use server::{ANSWER_TIMEOUT, Asked, Counts, Server, screens_only};
#[cfg(test)]
pub(crate) use server::tests as server_tests;
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::time::Instant;

/// Ports tried in turn: the one typed in Settings, else 80 (the address is then only the numbers), 4747, then any
/// free one. A driven app (the QA channel) takes any free one, so copies running side by side never meet.
pub fn ports(chosen: Option<u16>, qa: bool) -> Vec<u16> {
    match (chosen, qa) {
        (_, true) => vec![0],
        (Some(port), false) => vec![port],
        (None, false) => vec![80, 4747, 0],
    }
}

/// Listens on the first of `ports` that is free, on every network the computer is on (only on this computer itself
/// for `loopback`, which asks the firewall nothing). The error, when all are taken, is for the operator to read.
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

/// This computer's address on its network: the one its traffic would leave by. Asks the system for the route to a
/// reserved address (TEST-NET-1, never anyone's) without sending anything; None when there is no network.
pub fn lan_ip() -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip.to_string()),
        _ => None,
    }
}

/// What a person types into a browser: the host alone on port 80, else with its port ("192.168.1.20:4747").
pub fn typed(host: &str, port: u16) -> String {
    match port {
        80 => host.to_string(),
        port => format!("{host}:{port}"),
    }
}

/// The stage page's address for a QR code: capitals, which a QR code holds in fewer, bigger squares (the scheme and
/// host ignore case, and so do the server's paths).
pub fn stage_qr(host: &str, port: u16) -> String {
    format!("HTTP://{}/STAGE", typed(host, port)).to_uppercase()
}

/// The address of the words on people's phones, for a QR code.
pub fn words_qr(host: &str, port: u16) -> String {
    format!("HTTP://{}/WORDS", typed(host, port)).to_uppercase()
}

/// The phone remote's address for a QR code, with the PIN in it: one scan signs the phone in. In the path, not after
/// a `?`, which would cost the code its compact capitals-and-digits mode.
pub fn remote_qr(host: &str, port: u16, pin: &str) -> String {
    format!("HTTP://{}/REMOTE/{pin}", typed(host, port)).to_uppercase()
}

/// "123 456": a PIN as Settings and the connect dialog show it, easy to read out and type.
pub fn grouped(pin: &str) -> String {
    match pin.split_at_checked(3) {
        Some((a, b)) if pin.len() == 6 => format!("{a} {b}"),
        _ => pin.to_string(),
    }
}

/// `at` in ms on one clock for the whole run: the wall clock at the first call, then the steady clock, so times sent
/// stay comparable with each other even if the system's clock is set meanwhile. Pages only compare them with each
/// message's `now`.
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

/// The server as Settings and the connect dialog show it; the operator, which runs the server, keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The port it listens on, while it runs.
    pub port: Option<u16>,
    /// Why it doesn't run although it is on, in the interface language.
    pub error: Option<String>,
    /// Screens showing the stage display, and pages for a video stream, now.
    pub screens: usize,
    /// Phones signed in to the remote now.
    pub phones: usize,
    /// People's phones following the words, at most a second ago.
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
        // Driven copies never fight over a port.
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

    /// All network code stays in src/remote/, which only listens: a hit elsewhere, or a connect here outside tests,
    /// means network use went around it. Linux's single-instance socket (a Unix socket, not the network) may shut down.
    #[test]
    fn network_code_stays_in_remote() {
        const NEEDLES: [&str; 6] = ["std::net", "smol::net", "async_net", "TcpListener", "TcpStream", "UdpSocket"];
        const LINES: [(&str, &str); 1] = [("src/platform/linux.rs", "stream.shutdown(std::net::Shutdown::Write)?;")];
        let mut found = vec![];
        let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !name.ends_with(".rs") {
                    continue;
                }
                let inside = name.starts_with("src/remote/");
                let text = std::fs::read_to_string(&path).unwrap();
                let mut in_tests = false;
                for (ix, line) in text.lines().map(str::trim).enumerate() {
                    in_tests |= line == "#[cfg(test)]";
                    let allowed = LINES.contains(&(name.as_str(), line));
                    let named = !inside && !allowed && NEEDLES.iter().any(|n| line.contains(n));
                    // Spelled in two pieces, or this line would be a hit.
                    let connects = inside && !in_tests && line.contains(&format!("{}::connect", "TcpStream"));
                    if named || connects {
                        found.push(format!("{name}:{}: {line}", ix + 1));
                    }
                }
            }
        }
        let found = found.join("\n");
        let why = "network code outside src/remote/, or a connect in it (docs/features/remote.md)";
        assert!(found.is_empty(), "{why}:\n{found}");
    }
}
