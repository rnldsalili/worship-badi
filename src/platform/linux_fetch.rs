//! curl, else wget (Ubuntu's desktop has only that), run as a child process: neither a TLS library nor a new package to
//! need. Their own settings files are not read: one could add a header, a cookie or a login.
use super::fetch::{Event, FetchError, LONGEST, PATIENCE, USER_AGENT, collect, status};
use std::io::{ErrorKind, Read as _};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    Curl,
    Wget,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Curl => "curl",
            Tool::Wget => "wget",
        }
    }

    /// The file goes to standard output; on standard error, in English, what went wrong, and curl's `HTTP 200`.
    fn arguments(self, url: &str, size: usize) -> Vec<String> {
        let only = format!("={}", url.split(':').next().unwrap_or_default());
        let (size, patience, longest) = (size.to_string(), PATIENCE.to_string(), LONGEST.to_string());
        let list: Vec<&str> = match self {
            // `--disable` first, or the user's settings are read. No `--option=value`, which only newer ones take.
            // `--no-buffer`: else what has come waits for a full buffer.
            Tool::Curl => vec![
                "--disable", "--silent", "--show-error", "--fail", "--no-buffer",
                "--proto", &only,
                "--connect-timeout", &patience,
                "--max-time", &longest,
                "--max-filesize", &size,
                "--user-agent", USER_AGENT,
                "--write-out", "%{stderr}HTTP %{http_code}",
                "--url", url,
            ],
            Tool::Wget => vec![
                "--no-config", "--no-verbose", "--no-cookies", "--no-hsts", "--no-netrc", "--max-redirect=0", "--tries=1",
                "--timeout", &patience,
                "--user-agent", USER_AGENT,
                "--output-document", "-",
                url,
            ],
        };
        list.into_iter().map(String::from).collect()
    }

    fn outcome(self, code: Option<i32>, said: &str) -> Result<(), FetchError> {
        let said = said.trim();
        let what = || format!("{} ended with {code:?}: {said}", self.name());
        match (self, code) {
            (Tool::Curl, Some(0)) => {
                let answer = said.rsplit("HTTP ").next().and_then(|code| code.parse().ok());
                status(answer.unwrap_or_default())
            }
            (Tool::Wget, Some(0)) => Ok(()),
            // The host's name wasn't found.
            (Tool::Curl, Some(6)) => Err(FetchError::Offline),
            // The TLS handshake, the certificate, its file.
            (Tool::Curl, Some(35 | 51 | 60 | 77 | 83)) | (Tool::Wget, Some(5)) => Err(FetchError::Insecure(what())),
            // More than `--max-filesize`.
            (Tool::Curl, Some(63)) => Err(FetchError::Unexpected(what())),
            (Tool::Wget, Some(4)) if said.contains("resolve") => Err(FetchError::Offline),
            // Its answer was no TLS at all.
            (Tool::Wget, Some(4)) if said.contains("establish SSL") => Err(FetchError::Insecure(what())),
            (Tool::Wget, Some(8)) if said.contains("redirections exceeded") => Err(FetchError::Unexpected(what())),
            _ => Err(FetchError::Unreachable(what())),
        }
    }
}

/// The desktop's proxy for `url`, which only its portal knows: a program started from the app menu has no `https_proxy`.
/// None: none, or one is set the usual way, which the tools read themselves.
fn proxy(url: &str) -> Option<String> {
    let set = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"];
    if set.iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty())) {
        return None;
    }
    let ask = async {
        let portal = ashpd::desktop::proxy_resolver::ProxyResolver::new().await?;
        portal.lookup(&ashpd::Uri::parse(url).map_err(|_| ashpd::Error::NoResponse)?).await
    };
    let give_up = async {
        smol::Timer::after(Duration::from_secs(3)).await;
        Err(ashpd::Error::NoResponse)
    };
    let found = smol::block_on(smol::future::or(ask, give_up)).inspect_err(|e| log::info!("no proxy portal: {e}")).ok()?;
    usable(found.first()?.as_str())
}

fn usable(proxy: &str) -> Option<String> {
    let proxy = proxy.trim_end_matches('/');
    match proxy.split_once("://")? {
        ("direct", _) | (_, "") => None,
        // curl takes a bare `socks` for version 4, which can't look names up.
        ("socks" | "socks5", at) => Some(format!("socks5h://{at}")),
        _ => Some(proxy.to_string()),
    }
}

/// Blocks. At most `size` bytes.
pub fn fetch(url: &str, size: usize, progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, FetchError> {
    let proxy = proxy(url);
    for tool in [Tool::Curl, Tool::Wget] {
        if let Some(got) = run(tool, url, size, proxy.as_deref(), progress) {
            return got;
        }
    }
    Err(FetchError::NoDownloader)
}

/// None: this system hasn't got it.
fn run(
    tool: Tool,
    url: &str,
    size: usize,
    proxy: Option<&str>,
    progress: &mut dyn FnMut(usize) -> bool,
) -> Option<Result<Vec<u8>, FetchError>> {
    let mut command = Command::new(tool.name());
    command.args(tool.arguments(url, size)).env("LC_ALL", "C");
    // wget knows no SOCKS proxies: given one, it ends without trying.
    if let Some(proxy) = proxy.filter(|proxy| tool == Tool::Curl || !proxy.starts_with("socks")) {
        command.env("https_proxy", proxy);
    }
    let mut child = match command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => return None,
        Err(e) => return Some(Err(FetchError::Unreachable(format!("can't run {}: {e}", tool.name())))),
    };
    let (tell, events) = channel();
    let (mut file, said) = (child.stdout.take()?, child.stderr.take()?);
    // Ends when the program does, which every way out of here sees to.
    let reader = std::thread::spawn(move || {
        let mut buffer = vec![0; 64 << 10];
        while let Ok(n @ 1..) = file.read(&mut buffer) {
            if tell.send(Event::Data(buffer[..n].to_vec())).is_err() {
                return;
            }
        }
        _ = tell.send(Event::End(Ok(())));
    });
    let got = collect(&events, size, progress);
    if got.is_err() {
        _ = child.kill();
    }
    drop(events);
    // A line or two, which the pipe holds until here.
    let mut words = vec![];
    _ = said.take(4 << 10).read_to_end(&mut words);
    let ended = child.wait();
    _ = reader.join();
    Some(got.and_then(|bytes| {
        let code = ended.map_err(|e| FetchError::Unreachable(e.to_string()))?.code();
        tool.outcome(code, &String::from_utf8_lossy(&words)).map(|()| bytes)
    }))
}

#[cfg(test)]
mod tests {
    use super::{FetchError, Tool, run, usable};

    #[test]
    fn both_tools_are_asked_for_the_file_and_nothing_else() {
        let url = "https://example.org/bible.gz";
        let curl = Tool::Curl.arguments(url, 1000);
        assert_eq!(curl[0], "--disable");
        assert_eq!(curl.last().unwrap(), url);
        let wget = Tool::Wget.arguments(url, 1000);
        assert_eq!((wget[0].as_str(), wget.last().unwrap().as_str()), ("--no-config", url));
        for (list, wanted) in [
            (&curl, &[["--proto", "=https"], ["--max-filesize", "1000"], ["--user-agent", "Worship-Badi"]][..]),
            (&wget, &[["--user-agent", "Worship-Badi"], ["--max-redirect=0", "--tries=1"]][..]),
        ] {
            assert!(wanted.iter().all(|pair| list.windows(2).any(|at| at == pair)), "{list:?}");
            let never = ["--location", "-L", "--cookie", "--retry", "--insecure", "--no-check-certificate", "--header"];
            assert!(!list.iter().any(|a| never.iter().any(|n| a.starts_with(n))), "{list:?}");
        }
    }

    #[test]
    fn what_they_end_with_is_told_apart() {
        let curl = |code, said| Tool::Curl.outcome(Some(code), said);
        assert_eq!(curl(0, "HTTP 200"), Ok(()));
        assert!(matches!(curl(0, "HTTP 302"), Err(FetchError::Unexpected(_))));
        assert_eq!(curl(6, "curl: (6) Could not resolve host: example.org\nHTTP 000"), Err(FetchError::Offline));
        assert!(matches!(curl(22, "curl: (22) The requested URL returned error: 404\nHTTP 404"), Err(FetchError::Unreachable(_))));
        assert!(matches!(curl(28, "HTTP 000"), Err(FetchError::Unreachable(_))));
        assert!(matches!(curl(60, "HTTP 000"), Err(FetchError::Insecure(_))));
        assert!(matches!(curl(63, "HTTP 200"), Err(FetchError::Unexpected(_))));
        let wget = |code, said| Tool::Wget.outcome(Some(code), said);
        assert_eq!(wget(0, ""), Ok(()));
        assert_eq!(wget(4, "wget: unable to resolve host address 'example.org'"), Err(FetchError::Offline));
        assert!(matches!(wget(4, "failed: Connection refused."), Err(FetchError::Unreachable(_))));
        assert!(matches!(wget(4, "Unable to establish SSL connection."), Err(FetchError::Insecure(_))));
        assert!(matches!(wget(4, "OpenSSL: error:0A000126:SSL routines::unexpected eof"), Err(FetchError::Unreachable(_))));
        assert!(matches!(wget(5, ""), Err(FetchError::Insecure(_))));
        assert!(matches!(wget(8, "0 redirections exceeded."), Err(FetchError::Unexpected(_))));
        assert!(matches!(wget(8, "ERROR 404: Not Found."), Err(FetchError::Unreachable(_))));
        assert!(matches!(Tool::Wget.outcome(None, ""), Err(FetchError::Unreachable(_))));
    }

    #[test]
    fn the_desktops_proxy_is_said_the_tools_way() {
        assert_eq!(usable("direct://"), None);
        assert_eq!(usable("http://10.0.0.1:3128/"), Some("http://10.0.0.1:3128".into()));
        assert_eq!(usable("socks://10.0.0.1:1080"), Some("socks5h://10.0.0.1:1080".into()));
        assert_eq!(usable("nonsense"), None);
    }

    #[test]
    fn the_tools_here_behave() {
        for tool in [Tool::Curl, Tool::Wget] {
            if std::process::Command::new(tool.name()).arg("--version").output().is_err() {
                println!("{} isn't installed here", tool.name());
                continue;
            }
            println!("{}", tool.name());
            match tool {
                Tool::Curl => super::super::fetch::tests::behaves(|url, size, progress| run(Tool::Curl, url, size, None, progress).unwrap()),
                Tool::Wget => super::super::fetch::tests::behaves(|url, size, progress| run(Tool::Wget, url, size, None, progress).unwrap()),
            }
        }
    }
}
