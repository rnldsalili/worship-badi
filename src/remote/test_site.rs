//! A web site on this computer for the download's tests, here because all code that listens is.
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub(crate) enum Answer {
    File(Vec<u8>),
    Redirect(String),
    Status(u16),
    /// The start of a file this long, then nothing more.
    Stuck(Vec<u8>, usize),
}

pub(crate) struct Site {
    pub url: String,
    asked: Arc<Mutex<Vec<String>>>,
    closed: Arc<AtomicBool>,
}

impl Site {
    /// Every request so far, its first line and headers.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub(crate) fn start(answer: Answer) -> Site {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/bible.gz", listener.local_addr().unwrap());
    let (asked, closed) = (Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(false)));
    let site = Site { url, asked: asked.clone(), closed: closed.clone() };
    std::thread::spawn(move || {
        while !closed.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let (answer, asked, closed) = (answer.clone(), asked.clone(), closed.clone());
                    std::thread::spawn(move || give(stream, &answer, &asked, &closed));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    site
}

fn give(mut stream: TcpStream, answer: &Answer, asked: &Mutex<Vec<String>>, closed: &AtomicBool) {
    // Windows and macOS give an accepted socket its listener's mode.
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let (mut head, mut byte) = (vec![], [0]);
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    asked.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
    let (line, extra, body): (&str, String, &[u8]) = match answer {
        Answer::File(body) => ("200 OK", String::new(), body),
        Answer::Redirect(to) => ("302 Found", format!("Location: {to}\r\n"), b"<html>Sign in</html>"),
        Answer::Status(404) => ("404 Not Found", String::new(), b"<html>Not here</html>"),
        Answer::Status(code) => (&format!("{code} Other"), String::new(), b""),
        Answer::Stuck(start, _) => ("200 OK", String::new(), start),
    };
    let length = if let Answer::Stuck(_, length) = answer { *length } else { body.len() };
    let head = format!("HTTP/1.1 {line}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n");
    // A client that has seen enough hangs up.
    _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
    while matches!(answer, Answer::Stuck(..)) && !closed.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
}
