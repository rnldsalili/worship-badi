//! The server's thread, "remote": one smol executor that owns every socket. The main thread hands it events to send
//! (`publish`, never blocking) and hears how many screens and phones are connected; a phone's command goes the
//! other way, to the main thread and back with its answer. The main thread waits for this thread only when stopping
//! it, which takes a moment since nothing here blocks.
use super::command::{self, Answer, Command, Refusal};
use super::search;
use super::guard::{Denied, Guard};
use super::http::{self, EVENTS_HEAD, PING, Parse, Reply};
use futures::channel::mpsc::UnboundedSender;
use futures::channel::oneshot;
use smol::channel::{Receiver, Sender};
use smol::future::FutureExt as _;
use smol::io::{AsyncReadExt as _, AsyncWriteExt as _};
use smol::net::{TcpListener, TcpStream};
use smol::{LocalExecutor, Timer};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Connections open at once, all kinds (file handles are few). Each limit below is checked as a connection comes, and
/// one over a limit is answered 503 (`refuse`) or, past `MAX_REFUSING`, closed (`Admission`).
const MAX_CONNECTIONS: usize = 64;
/// Kept for addresses signed in with the PIN (lately, or with a phone's stream open): PIN-less screens, page loads and
/// anybody's half-sent requests together never have more than `MAX_CONNECTIONS - RESERVED`.
const RESERVED: usize = 16;
/// One address's connections at once: a page load's parallel requests (a browser opens 6) and a couple of streams.
const PER_ADDRESS: usize = 10;
/// The same for an address signed in, which may be several phones behind one router. Chromium holds 2 per phone (its
/// stream, its taps' connection, kept `IDLE_TRUSTED`) and 3 while its page loads: 9 phones and one loading fit, as
/// before connections were kept.
const PER_TRUSTED: usize = 24;
const _: () = assert!(PER_TRUSTED >= 9 * 2 + 3);
/// Connections from addresses not signed in that are still sending their request's head.
const MAX_READING: usize = 16;
/// Connections being answered 503 at once; past it one is closed with nothing said.
const MAX_REFUSING: usize = 8;
/// A request's head, and a command's body, must arrive within this.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// A connection kept open after an answer waits this long for the next request's head: long enough for a page's files
/// one after another, not to hold a connection for a device that isn't signed in.
const IDLE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };
/// The same for a connection that carried a command from an address signed in (`Hub::trusted`): a phone's taps a
/// minute apart each find the connection open. Its page loads' connections keep `IDLE`, so they don't fill
/// `PER_ADDRESS` for a minute.
const IDLE_TRUSTED: Duration = Duration::from_secs(60);
/// Requests on one connection; the last answer closes it.
const MAX_REQUESTS: usize = 100;
/// A screen that takes longer than this to take what was sent is dropped (its page reconnects).
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// A ping this often keeps a quiet stream open and the page's watchdog fed: one timer for every stream (`ping`).
const KEEPALIVE: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(10) };
/// A phone's command the main thread hasn't answered by then is answered `busy`, and not run later.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

/// Event streams open: stage screens, and phones signed in (which get the stage too).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub screens: usize,
    pub phones: usize,
}

/// A phone's command on its way to the main thread: when it arrived, and where its answer goes.
pub struct Asked {
    pub command: Command,
    pub at: Instant,
    pub answer: oneshot::Sender<Answer>,
}

enum Control {
    Publish(&'static str, String),
    Pin(String),
    Stop,
}

/// The running server; dropping it stops it and closes every connection.
pub struct Server {
    control: Sender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    port: u16,
    /// Screens, phones.
    streams: Arc<[AtomicUsize; 2]>,
}

impl Server {
    /// Serves on `listener` from a thread of its own. Phones sign in with `pin`; their commands go to `asks`, and
    /// every change of the number of event streams open is sent on `counts`. Their searches read `library` on a
    /// connection of the thread's own; without one (a library in memory) they go to `asks` too.
    pub fn start(
        listener: std::net::TcpListener,
        library: Option<PathBuf>,
        pin: String,
        counts: UnboundedSender<Counts>,
        asks: UnboundedSender<Asked>,
    ) -> std::io::Result<Server> {
        let port = listener.local_addr()?.port();
        let (control, commands) = smol::channel::unbounded();
        let streams = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let shared = streams.clone();
        let thread = std::thread::Builder::new().name("remote".into()).spawn(move || {
            let guard = Guard::new(pin);
            let reader = library.and_then(|file| {
                let db = crate::db::Db::open_read_only(&file);
                db.inspect_err(|e| log::error!("the remote can't read the library itself: {e:#}")).ok()
            });
            let reader = reader.map(|db| Arc::new(Mutex::new(db)));
            let admission = Admission::default();
            let (first, firsts) = smol::channel::bounded(1);
            let hub = Hub { latest: vec![], clients: vec![], first, admission, refusing: 0, streams: shared, counts, guard, asks, reader };
            let hub = Rc::new(RefCell::new(hub));
            let executor = LocalExecutor::new();
            executor.spawn(ping(hub.clone(), firsts)).detach();
            smol::block_on(executor.run(run(&executor, listener, commands, hub)));
        })?;
        Ok(Server { control, thread: Some(thread), port, streams })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Screens with an event stream open.
    pub fn screens(&self) -> usize {
        self.streams[0].load(Ordering::Relaxed)
    }

    /// Phones signed in with an event stream open.
    pub fn phones(&self) -> usize {
        self.streams[1].load(Ordering::Relaxed)
    }

    /// Sends `data` (one line of JSON) as event `name` to every stream it is for (`public`), and to each one that
    /// connects later. A stream still busy with an older one of the same name gets only the newest.
    pub fn publish(&self, name: &'static str, data: String) {
        _ = self.control.try_send(Control::Publish(name, data));
    }

    /// A new PIN: every phone is signed out at once.
    pub fn set_pin(&self, pin: String) {
        _ = self.control.try_send(Control::Pin(pin));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.control.try_send(Control::Stop);
        // Quick: the thread only waits on sockets and timers. Joined so the port is free again at once.
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

/// Events every stream gets, the stage display's included. Every other event is for signed-in phones only, so a
/// new kind of event is private unless it is named here.
pub fn public(name: &str) -> bool {
    matches!(name, "stage" | "clock" | "captions")
}

/// Whether event `name` goes to a phone's stream (`phone`) or a screen's: a screen gets the public ones, a phone
/// every one but what only the stage page draws (no caption at speech rate wakes a phone's radio).
fn wants(phone: bool, name: &str) -> bool {
    match phone {
        true => !matches!(name, "clock" | "captions"),
        false => public(name),
    }
}

/// Each event's newest bytes, by name.
type Slots = Vec<(&'static str, Rc<[u8]>)>;

fn put(slots: &mut Slots, name: &'static str, bytes: &Rc<[u8]>) {
    match slots.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = bytes.clone(),
        None => slots.push((name, bytes.clone())),
    }
}

/// An event stream: what it hasn't sent yet, one per event name, and the bell that wakes it.
struct Client {
    from: IpAddr,
    pending: RefCell<Slots>,
    bell: Sender<()>,
    /// A signed-in phone's.
    phone: bool,
    /// Its phone was signed out (a new PIN): the stream ends.
    ended: Cell<bool>,
}

struct Hub {
    /// Sent to a stream as it connects, so it draws at once; cleared when the last one of its audience leaves,
    /// since the operator then stops sending and it would go stale.
    latest: Slots,
    clients: Vec<Rc<Client>>,
    /// Rung when a stream opens, so the pings start again (`ping`).
    first: Sender<()>,
    /// Connections open, streams or not.
    admission: Admission,
    /// Connections being answered 503.
    refusing: usize,
    streams: Arc<[AtomicUsize; 2]>,
    counts: UnboundedSender<Counts>,
    guard: Guard,
    asks: UnboundedSender<Asked>,
    /// The library, read-only, for the phones' searches; behind a lock since each runs on a blocking thread.
    reader: Option<Arc<Mutex<crate::db::Db>>>,
}

impl Hub {
    fn publish(&mut self, name: &'static str, data: &str) {
        let bytes: Rc<[u8]> = http::event(name, data).into();
        put(&mut self.latest, name, &bytes);
        for client in self.clients.iter().filter(|c| wants(c.phone, name)) {
            put(&mut client.pending.borrow_mut(), name, &bytes);
            _ = client.bell.try_send(());
        }
    }

    fn set_pin(&mut self, pin: String) {
        self.guard.set_pin(pin);
        for client in self.clients.iter().filter(|c| c.phone) {
            client.ended.set(true);
            _ = client.bell.try_send(());
        }
    }

    fn counted(&mut self) {
        let phones = self.clients.iter().filter(|c| c.phone).count();
        let counts = Counts { screens: self.clients.len() - phones, phones };
        if phones == 0 {
            self.latest.retain(|(name, _)| public(name));
        }
        if self.clients.is_empty() {
            self.latest.clear();
        }
        self.streams[0].store(counts.screens, Ordering::Relaxed);
        self.streams[1].store(counts.phones, Ordering::Relaxed);
        _ = self.counts.unbounded_send(counts);
    }

    /// Whether `from` gets the share kept for phones: it gave the PIN lately, or has a phone's stream open.
    fn trusted(&self, from: IpAddr) -> bool {
        self.guard.trusted(from, Instant::now()) || self.clients.iter().any(|c| c.phone && c.from == from)
    }

    /// Lets a phone's request in, or gives the answer that keeps it out.
    fn signed_in(&mut self, from: IpAddr, pin: Option<&str>) -> Result<(), http::Answer> {
        self.guard.check(from, pin, Instant::now()).map_err(|denied| match denied {
            Denied::Wrong => http::json(401, r#"{"ok":false,"error":"pin"}"#),
            Denied::Changed => http::json(401, r#"{"ok":false,"error":"changed"}"#),
            Denied::Wait(wait) => {
                let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
                let body = format!(r#"{{"ok":false,"error":"blocked","wait":{secs}}}"#);
                http::json(429, &body)
            }
        })
    }
}

/// Accepts connections and takes the main thread's commands until told to stop (or the `Server` is gone).
async fn run(
    executor: &LocalExecutor<'_>,
    listener: std::net::TcpListener,
    commands: Receiver<Control>,
    hub: Rc<RefCell<Hub>>,
) {
    let Ok(listener) = TcpListener::try_from(listener) else { return };
    enum Next {
        Connection(std::io::Result<(TcpStream, std::net::SocketAddr)>),
        Command(Option<Control>),
    }
    // Kept across turns of the loop: made again only once it accepted, not at each command (a failed system call).
    let mut accept = Box::pin(listener.accept());
    loop {
        // `race`, not `or`: a flood of connections must not starve the commands, Stop among them.
        let next = async { Next::Connection(accept.as_mut().await) }
            .race(async { Next::Command(commands.recv().await.ok()) })
            .await;
        if matches!(next, Next::Connection(_)) {
            accept.set(listener.accept());
        }
        match next {
            Next::Command(Some(Control::Publish(name, data))) => hub.borrow_mut().publish(name, &data),
            Next::Command(Some(Control::Pin(pin))) => hub.borrow_mut().set_pin(pin),
            Next::Command(Some(Control::Stop) | None) => return,
            Next::Connection(Ok((stream, from))) => {
                // An IPv4 device on a dual-stack socket is the same device.
                let from = from.ip().to_canonical();
                let trusted = hub.borrow().trusted(from);
                if hub.borrow_mut().admission.admit(from, trusted) {
                    let open = Open { hub: hub.clone(), from, trusted, reading: Cell::new(true) };
                    executor.spawn(async move { connection(stream, from, open).await }).detach();
                } else if hub.borrow().refusing < MAX_REFUSING {
                    hub.borrow_mut().refusing += 1;
                    let hub = hub.clone();
                    executor.spawn(async move {
                        refuse(stream).await;
                        hub.borrow_mut().refusing -= 1;
                    })
                    .detach();
                }
            }
            // Out of file handles and the like: don't spin.
            Next::Connection(Err(_)) => _ = Timer::after(Duration::from_millis(100)).await,
        }
    }
}

/// Puts a ping in every stream every `KEEPALIVE`, while any is open: one timer for all, rather than one per stream
/// woken for each of its events.
async fn ping(hub: Rc<RefCell<Hub>>, first: Receiver<()>) {
    let bytes: Rc<[u8]> = PING.into();
    loop {
        if hub.borrow().clients.is_empty() && first.recv().await.is_err() {
            return;
        }
        Timer::after(KEEPALIVE).await;
        for client in &hub.borrow().clients {
            put(&mut client.pending.borrow_mut(), "ping", &bytes);
            _ = client.bell.try_send(());
        }
    }
}

/// The connections open, by kind and address, so that no address, and nobody without the PIN, can take them all.
/// Its memory is bounded by `MAX_CONNECTIONS`: an address leaves the map with its last connection.
#[derive(Default)]
struct Admission {
    open: usize,
    /// Of those, from addresses not trusted (`Hub::trusted`) when they came.
    untrusted: usize,
    /// Of those, still sending their request's head.
    reading: usize,
    by_address: HashMap<IpAddr, usize>,
}

impl Admission {
    /// Counts a new connection in, or says it is one too many.
    fn admit(&mut self, from: IpAddr, trusted: bool) -> bool {
        let mine = self.by_address.get(&from).copied().unwrap_or(0);
        let shared = trusted || (self.untrusted < MAX_CONNECTIONS - RESERVED && self.reading < MAX_READING);
        if self.open >= MAX_CONNECTIONS || mine >= if trusted { PER_TRUSTED } else { PER_ADDRESS } || !shared {
            return false;
        }
        self.open += 1;
        *self.by_address.entry(from).or_default() += 1;
        if !trusted {
            self.untrusted += 1;
            self.reading += 1;
        }
        true
    }

    /// An untrusted connection's head has arrived.
    fn headed(&mut self) {
        self.reading -= 1;
    }

    fn close(&mut self, from: IpAddr, trusted: bool, reading: bool) {
        self.open -= 1;
        if let Some(mine) = self.by_address.get_mut(&from) {
            *mine -= 1;
            if *mine == 0 {
                self.by_address.remove(&from);
            }
        }
        if !trusted {
            self.untrusted -= 1;
            if reading {
                self.reading -= 1;
            }
        }
    }
}

/// One open connection, counted (`Admission`) until dropped.
struct Open {
    hub: Rc<RefCell<Hub>>,
    from: IpAddr,
    trusted: bool,
    /// Its head isn't all here yet: it counts towards `MAX_READING`.
    reading: Cell<bool>,
}

impl Open {
    fn headed(&self) {
        if self.reading.replace(false) && !self.trusted {
            self.hub.borrow_mut().admission.headed();
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.hub.borrow_mut().admission.close(self.from, self.trusted, self.reading.get());
    }
}

/// One connection too many: a short 503, so a real device shows something sensible rather than a reset, then a
/// moment for its request to arrive and be dropped (closing on unread bytes would reset it after all).
async fn refuse(mut stream: TcpStream) {
    let answer = http::json(503, r#"{"ok":false,"error":"busy"}"#).bytes(None);
    if !matches!(within(Duration::from_secs(1), stream.write_all(&answer)).await, Some(Ok(()))) {
        return;
    }
    _ = stream.shutdown(std::net::Shutdown::Write);
    let mut rest = [0u8; 2048];
    _ = within(Duration::from_secs(1), async {
        while matches!(stream.read(&mut rest).await, Ok(n) if n > 0) {}
    })
    .await;
}

/// `future`, or None after `limit`.
async fn within<T>(limit: Duration, future: impl Future<Output = T>) -> Option<T> {
    async { Some(future.await) }.or(async {
        Timer::after(limit).await;
        None
    })
    .await
}

/// Answers requests one after another, kept open between them for `IDLE` (`IDLE_TRUSTED` once it has carried a
/// command and the address is signed in: a phone's taps, not its page loads), at most `MAX_REQUESTS`; an event stream
/// keeps it for good. Requests sent ahead (pipelined) wait in `buf`.
async fn connection(mut stream: TcpStream, from: IpAddr, open: Open) {
    let hub = &open.hub;
    // Each event is one small write: send it now, not after the next one.
    _ = stream.set_nodelay(true);
    let mut buf = Vec::with_capacity(1024);
    let mut taps = false;
    let idle = |taps: bool| if taps && hub.borrow().trusted(from) { IDLE_TRUSTED } else { IDLE };
    for served in 1..=MAX_REQUESTS {
        let wait = if served == 1 { READ_TIMEOUT } else { idle(taps) };
        let Some(Some((reply, close))) = within(wait, request(&mut stream, &mut buf)).await else { return };
        open.headed();
        let answer = match reply {
            Reply::Events => return events(stream, hub, from, false).await,
            // A wrong or missing key is no guess at the PIN: never counted, so no page can lock a phone out with it.
            Reply::PhoneEvents { key } => match hub.borrow().guard.key_is(&key) {
                true => None,
                false => Some(http::json(401, r#"{"ok":false,"error":"key"}"#)),
            },
            Reply::Command { pin, length } => {
                taps = true;
                Some(phone_command(&mut stream, from, hub, pin, length, &mut buf).await)
            }
            Reply::Bytes(answer) => Some(answer),
        };
        let Some(answer) = answer else { return events(stream, hub, from, true).await };
        let keep = (served < MAX_REQUESTS && !answer.close && !close).then(|| idle(taps));
        if !matches!(within(WRITE_TIMEOUT, stream.write_all(&answer.bytes(keep))).await, Some(Ok(()))) {
            return;
        }
        if keep.is_none() {
            break;
        }
    }
    // Closed gently: bytes of the request still unread (a refused one) would make the system reset the
    // connection and lose the answer. Done, then wait a moment for the device to hang up.
    _ = stream.shutdown(std::net::Shutdown::Write);
    let mut rest = [0u8; 2048];
    _ = within(Duration::from_secs(1), async {
        while matches!(stream.read(&mut rest).await, Ok(n) if n > 0) {}
    })
    .await;
}

/// Reads until a request's head is complete (or refused), taking it out of `buf`, which keeps what came after it:
/// what to answer, and whether the device asked to close after it. None if it hangs up first.
async fn request(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Option<(Reply, bool)> {
    let mut chunk = [0u8; 2048];
    loop {
        match http::parse(buf) {
            Parse::Partial => {}
            Parse::Done(request) => {
                let (head, close, body) = (request.head, request.close, request.length.is_some_and(|n| n > 0));
                let reply = http::reply(Parse::Done(request));
                // A body only a command reads: after any other, the next request can't be found.
                let close = close || body && !matches!(reply, Reply::Command { .. });
                buf.drain(..head);
                return Some((reply, close));
            }
            bad => {
                let reply = http::reply(bad);
                buf.clear();
                return Some((reply, true));
            }
        }
        let n = stream.read(&mut chunk).await.ok().filter(|&n| n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// A phone's command: its body (taken from `buf`, read on if it isn't all there), its PIN, then the main thread's
/// answer, which it waits for `ANSWER_TIMEOUT` at most.
async fn phone_command(
    stream: &mut TcpStream,
    from: IpAddr,
    hub: &Rc<RefCell<Hub>>,
    pin: Option<String>,
    length: usize,
    buf: &mut Vec<u8>,
) -> http::Answer {
    let mut chunk = [0u8; 2048];
    let read = within(READ_TIMEOUT, async {
        while buf.len() < length {
            let n = stream.read(&mut chunk).await.ok().filter(|&n| n > 0)?;
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(())
    });
    if read.await.flatten().is_none() {
        // What came of the body is unknown: the next request can't be found after it.
        let mut bad = http::json(400, r#"{"ok":false,"error":"bad"}"#);
        bad.close = true;
        return bad;
    }
    let body: Vec<u8> = buf.drain(..length).collect();
    if let Err(denied) = hub.borrow_mut().signed_in(from, pin.as_deref()) {
        return denied;
    }
    let command = match command::parse(&body) {
        // The stream key, which this phone's event stream carries instead of the PIN.
        Some(Command::Hello) => {
            let key = serde_json::json!({ "key": hub.borrow().guard.key() });
            return http::json(200, &command::answer_json(&Ok(Some(key))));
        }
        Some(command) => command,
        None => return http::json(400, r#"{"ok":false,"error":"bad"}"#),
    };
    // Off this thread too, so the screens' streams don't wait while a phone searches.
    let reader = hub.borrow().reader.clone().filter(|_| command.searches());
    if let Some(reader) = reader {
        let answer = smol::unblock(move || search::run(&reader.lock().unwrap_or_else(PoisonError::into_inner), &command));
        return http::json(200, &command::answer_json(&answer.await));
    }
    let (answer, answered) = oneshot::channel();
    let asked = Asked { command, at: Instant::now(), answer };
    if hub.borrow().asks.unbounded_send(asked).is_err() {
        return http::json(503, &command::answer_json(&Err(Refusal::Busy)));
    }
    match within(ANSWER_TIMEOUT, answered).await {
        Some(Ok(answer)) => http::json(200, &command::answer_json(&answer)),
        _ => http::json(503, &command::answer_json(&Err(Refusal::Busy))),
    }
}

/// An event stream until the device goes or stops taking what is sent, or its phone is signed out.
async fn events(stream: TcpStream, hub: &Rc<RefCell<Hub>>, from: IpAddr, phone: bool) {
    let (bell, rung) = smol::channel::bounded(1);
    let pending = hub.borrow().latest.iter().filter(|(name, _)| wants(phone, name)).cloned().collect();
    let client = Rc::new(Client { from, pending: RefCell::new(pending), bell, phone, ended: Cell::new(false) });
    {
        let mut hub = hub.borrow_mut();
        hub.clients.push(client.clone());
        hub.counted();
        _ = hub.first.try_send(());
    }
    let mut out = EVENTS_HEAD.to_vec();
    // Handles to one socket: a read waits for the page to hang up while a write sends.
    let (mut writer, mut reader) = (stream.clone(), stream);
    let mut scratch = [0u8; 256];
    // A page sends nothing on its stream: reading only notices that it hung up. Made once, for the whole stream.
    let mut gone = std::pin::pin!(async { while matches!(reader.read(&mut scratch).await, Ok(n) if n > 0) {} });
    while !client.ended.get() {
        for (_, bytes) in client.pending.borrow_mut().drain(..) {
            out.extend_from_slice(&bytes);
        }
        if !out.is_empty() && !matches!(within(WRITE_TIMEOUT, writer.write_all(&out)).await, Some(Ok(()))) {
            break;
        }
        out.clear();
        let news = async { rung.recv().await.is_ok() };
        if !news.or(async { gone.as_mut().await; false }).await {
            break;
        }
    }
    let mut hub = hub.borrow_mut();
    hub.clients.retain(|c| !Rc::ptr_eq(c, &client));
    hub.counted();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        Admission, Asked, Counts, IDLE, MAX_CONNECTIONS, MAX_READING, MAX_REQUESTS, PER_ADDRESS, PER_TRUSTED, RESERVED, Server,
    };
    use futures::StreamExt as _;
    use futures::channel::mpsc::UnboundedReceiver;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::Duration;

    pub(crate) const PIN: &str = "123456";

    /// A server on this computer only, with PIN `PIN`, the stream counts it reports and the commands phones send.
    pub(crate) fn serve() -> (Server, UnboundedReceiver<Counts>, UnboundedReceiver<Asked>) {
        serve_library(None)
    }

    /// `serve`, its phones' searches reading `library`.
    pub(crate) fn serve_library(library: Option<std::path::PathBuf>) -> (Server, UnboundedReceiver<Counts>, UnboundedReceiver<Asked>) {
        let (tell, counts) = futures::channel::mpsc::unbounded();
        let (ask, asks) = futures::channel::mpsc::unbounded();
        (Server::start(super::super::bind(&[0], true).unwrap(), library, PIN.into(), tell, ask).unwrap(), counts, asks)
    }

    fn open(server: &Server) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream
    }

    fn get(server: &Server, path: &str) -> String {
        let mut stream = open(server);
        write!(stream, "GET {path} HTTP/1.1\r\nHost: tv\r\nConnection: close\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// A phone's command as its page sends it, on a connection of its own; the whole answer.
    pub(crate) fn post(port: u16, pin: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let head = format!("{}Connection: close\r\n\r\n", command_head(pin, body));
        // In two pieces, as a slow network may deliver it.
        stream.write_all(head.as_bytes()).unwrap();
        stream.flush().unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// A command's head as the page sends it, without the blank line that ends it.
    fn command_head(pin: &str, body: &str) -> String {
        let length = body.len();
        format!("POST /remote/api HTTP/1.1\r\nHost: tv\r\nContent-Type: application/json\r\nX-Pin: {pin}\r\nContent-Length: {length}\r\n")
    }

    /// One answer on a connection that stays open: its head, then as many bytes as its `Content-Length` says.
    fn answer(reader: &mut BufReader<TcpStream>) -> String {
        let (mut head, mut line) = (String::new(), String::new());
        while line != "\r\n" {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0, "closed before an answer: {head}");
            head.push_str(&line);
        }
        let length = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        head + &String::from_utf8(body).unwrap()
    }

    /// An event stream as a page opens it at `path`, read up to the end of the response's head and the `retry`
    /// line.
    pub(crate) fn stream_at(port: u16, path: &str) -> BufReader<TcpStream> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n").unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        while line != "retry: 2000\n" {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0, "the stream ended before its first line");
        }
        reader
    }

    /// The stage display's event stream.
    pub(crate) fn stream(port: u16) -> BufReader<TcpStream> {
        stream_at(port, "/events")
    }

    /// The stream key `hello` gives for the PIN.
    pub(crate) fn key(port: u16) -> String {
        let answer = post(port, PIN, r#"{"cmd":"hello"}"#);
        let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
        let json: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|_| panic!("{answer}"));
        json["data"]["key"].as_str().unwrap_or_else(|| panic!("{answer}")).to_string()
    }

    /// A signed-in phone's event stream, as its page opens it: `hello` with the PIN, then the stream with the key.
    pub(crate) fn phone_stream(port: u16) -> BufReader<TcpStream> {
        stream_at(port, &format!("/events?key={}", key(port)))
    }

    /// The next event's name and data, pings left out (`KEEPALIVE` is short under test).
    pub(crate) fn next_event(reader: &mut BufReader<TcpStream>) -> (String, String) {
        loop {
            let event = next_event_or_ping(reader);
            if event.0 != "ping" {
                return event;
            }
        }
    }

    fn next_event_or_ping(reader: &mut BufReader<TcpStream>) -> (String, String) {
        let (mut name, mut data, mut line) = (String::new(), String::new(), String::new());
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0, "the stream ended");
            match line.trim_end_matches('\n') {
                "" if !name.is_empty() => return (name, data),
                "" => {}
                l => match l.split_once(": ") {
                    Some(("event", n)) => name = n.into(),
                    Some(("data", d)) => data = d.into(),
                    _ => {}
                },
            }
        }
    }

    /// The server closed `stream` with nothing more said (a stream's pings aside): an end, or a reset, but not the
    /// read timing out.
    fn closed(stream: &mut TcpStream) {
        let mut rest = vec![];
        if let Err(error) = stream.read_to_end(&mut rest) {
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset, "{error}");
        }
        let rest = String::from_utf8_lossy(&rest).replace(std::str::from_utf8(super::http::PING).unwrap(), "");
        assert!(rest.is_empty(), "{rest}");
    }

    fn count(counts: &mut UnboundedReceiver<Counts>) -> Counts {
        futures::executor::block_on(async { counts.next().await.unwrap() })
    }

    fn screens(n: usize) -> Counts {
        Counts { screens: n, phones: 0 }
    }

    #[test]
    fn pages_are_served_and_a_bad_request_is_answered() {
        let (server, _, _) = serve();
        assert!(get(&server, "/stage").starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(get(&server, "/nothing").starts_with("HTTP/1.1 404 "));
        let mut stream = open(&server);
        stream.write_all(&[b'x'; 9000]).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 431 "), "{answer}");
    }

    /// Requests one after another on one connection, sent ahead too, answered in order; `Connection: close` and the
    /// last of `MAX_REQUESTS` end it, and so does an error.
    #[test]
    fn a_connection_is_kept_for_the_next_request() {
        let (server, _, _) = serve();
        let mut reader = BufReader::new(open(&server));
        let pipelined = format!("GET /stage.css HTTP/1.1\r\n\r\n{}\r\n{{\"cmd\":\"hello\"}}GET /stage HTTP/1.1\r\n\r\n", command_head(PIN, r#"{"cmd":"hello"}"#));
        reader.get_mut().write_all(pipelined.as_bytes()).unwrap();
        let css = answer(&mut reader);
        assert!(css.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/css") && css.contains("Connection: keep-alive\r\n"), "{css}");
        // Signed in by the PIN: kept for a minute now.
        let hello = answer(&mut reader);
        assert!(hello.contains(r#""key":"#) && hello.contains("Keep-Alive: timeout=60\r\n"), "{hello}");
        assert!(answer(&mut reader).contains("Content-Type: text/html"));
        reader.get_mut().write_all(b"GET /stage.js HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
        assert!(answer(&mut reader).contains("Connection: close\r\n"));
        closed(reader.get_mut());
        // The cap.
        let mut reader = BufReader::new(open(&server));
        reader.get_mut().write_all("GET /index.css HTTP/1.1\r\n\r\n".repeat(MAX_REQUESTS + 1).as_bytes()).unwrap();
        for n in 1..=MAX_REQUESTS {
            let last = answer(&mut reader).contains("Connection: close\r\n");
            assert_eq!(last, n == MAX_REQUESTS, "answer {n}");
        }
        closed(reader.get_mut());
        // A body too big is never read: the connection ends with its answer.
        let mut stream = open(&server);
        write!(stream, "POST /remote/api HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 99999\r\n\r\nGET / HTTP/1.1\r\n\r\n").unwrap();
        let mut all = String::new();
        stream.read_to_string(&mut all).unwrap();
        assert!(all.starts_with("HTTP/1.1 413 ") && all.matches("HTTP/1.1").count() == 1, "{all}");
    }

    /// A device that goes quiet after an answer loses the connection after `IDLE`, and what it held is free again:
    /// kept connections count in every limit, so one address still has only `PER_ADDRESS`.
    #[test]
    fn a_quiet_connection_is_closed_and_counted_till_then() {
        let (server, _, _) = serve();
        let mut kept: Vec<_> = (0..PER_ADDRESS)
            .map(|_| {
                let mut reader = BufReader::new(open(&server));
                reader.get_mut().write_all(b"GET /stage.css HTTP/1.1\r\n\r\n").unwrap();
                assert!(answer(&mut reader).contains("Connection: keep-alive\r\n"));
                reader
            })
            .collect();
        assert!(get(&server, "/stage").starts_with("HTTP/1.1 503 "), "past the address's share");
        let started = std::time::Instant::now();
        for reader in &mut kept {
            closed(reader.get_mut());
        }
        assert!(started.elapsed() < IDLE + Duration::from_secs(1), "{:?}", started.elapsed());
        std::thread::sleep(Duration::from_millis(50));
        assert!(get(&server, "/stage").starts_with("HTTP/1.1 200 "));
        // Half a head on a kept connection is no way round it: the head too must come within the wait.
        let mut reader = BufReader::new(open(&server));
        reader.get_mut().write_all(b"GET /stage.css HTTP/1.1\r\n\r\nGET /stage.js HTTP/1.1\r\n").unwrap();
        answer(&mut reader);
        let started = std::time::Instant::now();
        closed(reader.get_mut());
        assert!(started.elapsed() < IDLE + Duration::from_secs(1));
    }

    /// Signing in keeps a minute only the connection that carries the phone's taps: the address's page loads, on
    /// other connections, close after `IDLE` as before, so phones behind one address don't fill its share.
    #[test]
    fn only_a_connection_with_commands_is_kept_a_minute() {
        let (server, _, _) = serve();
        let mut taps = BufReader::new(open(&server));
        write!(taps.get_mut(), "{}\r\n{{\"cmd\":\"hello\"}}", command_head(PIN, r#"{"cmd":"hello"}"#)).unwrap();
        assert!(answer(&mut taps).contains("Keep-Alive: timeout=60\r\n"));
        let mut files = BufReader::new(open(&server));
        files.get_mut().write_all(b"GET /stage.css HTTP/1.1\r\n\r\n").unwrap();
        let idle = format!("Keep-Alive: timeout={}\r\n", IDLE.as_secs());
        let got = answer(&mut files);
        assert!(got.contains(&idle), "{got}");
        let started = std::time::Instant::now();
        closed(files.get_mut());
        assert!(started.elapsed() < IDLE + Duration::from_secs(1), "{:?}", started.elapsed());
    }

    /// A body nothing reads ends the connection with the first answer, so what it holds is never taken for a
    /// second request: on a stream with a wrong key, with `Transfer-Encoding` (refused), or a command with both.
    #[test]
    fn a_body_left_unread_closes_the_connection() {
        let (server, _, _) = serve();
        let next = "GET /stage.css HTTP/1.1\r\n\r\n";
        let cases = [
            format!("GET /events?key=wrong HTTP/1.1\r\nContent-Length: {}\r\n\r\n{next}", next.len()),
            format!("GET /stage.js HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n{next}"),
            format!("{}Transfer-Encoding: chunked\r\n\r\n0\r\n\r\n{next}", command_head(PIN, "0\r\n\r\n")),
        ];
        for case in cases {
            let mut stream = open(&server);
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            stream.write_all(case.as_bytes()).unwrap();
            let mut all = vec![];
            _ = stream.read_to_end(&mut all);
            let all = String::from_utf8_lossy(&all);
            assert!(all.matches("HTTP/1.1 ").count() == 1 && all.contains("Connection: close\r\n"), "{case}\n{all}");
        }
    }

    /// The wait itself, not only its header: a signed-in phone's taps find their connection open past `IDLE`; a
    /// command with a wrong PIN, from an address not signed in, doesn't.
    #[test]
    fn taps_find_their_connection_open_past_the_short_wait() {
        let (server, _, _) = serve();
        let hello = r#"{"cmd":"hello"}"#;
        let mut taps = BufReader::new(open(&server));
        write!(taps.get_mut(), "{}\r\n{hello}", command_head(PIN, hello)).unwrap();
        assert!(answer(&mut taps).contains(r#""key":"#));
        std::thread::sleep(IDLE + Duration::from_millis(300));
        write!(taps.get_mut(), "{}\r\n{hello}", command_head(PIN, hello)).unwrap();
        assert!(answer(&mut taps).contains(r#""key":"#), "past IDLE");
        let (server, _, _) = serve();
        let mut wrong = BufReader::new(open(&server));
        write!(wrong.get_mut(), "{}\r\n{hello}", command_head("111111", hello)).unwrap();
        assert!(answer(&mut wrong).starts_with("HTTP/1.1 401 "));
        let started = std::time::Instant::now();
        closed(wrong.get_mut());
        assert!(started.elapsed() < IDLE + Duration::from_secs(1), "{:?}", started.elapsed());
    }

    /// Chromium signs in and opens the phone's stream on one connection: kept connections become streams.
    #[test]
    fn a_kept_connection_becomes_an_event_stream() {
        let (server, mut counts, _) = serve();
        let hello = r#"{"cmd":"hello"}"#;
        let mut phone = BufReader::new(open(&server));
        write!(phone.get_mut(), "GET /remote.css HTTP/1.1\r\n\r\n{}\r\n{hello}", command_head(PIN, hello)).unwrap();
        answer(&mut phone);
        let signed = answer(&mut phone);
        let key = signed.split(r#""key":""#).nth(1).and_then(|k| k.split('"').next()).unwrap_or_else(|| panic!("{signed}"));
        write!(phone.get_mut(), "GET /events?key={key} HTTP/1.1\r\n\r\n").unwrap();
        let mut line = String::new();
        while line != "retry: 2000\n" {
            line.clear();
            assert!(phone.read_line(&mut line).unwrap() > 0, "the stream ended before its first line");
        }
        assert_eq!(count(&mut counts), Counts { screens: 0, phones: 1 });
        server.publish("service", "{\"n\":1}".into());
        assert_eq!(next_event(&mut phone), ("service".into(), "{\"n\":1}".into()));
        // A screen's too.
        let mut screen = BufReader::new(open(&server));
        screen.get_mut().write_all(b"GET /stage.css HTTP/1.1\r\n\r\nGET /events HTTP/1.1\r\n\r\n").unwrap();
        answer(&mut screen);
        assert_eq!(count(&mut counts), Counts { screens: 1, phones: 1 });
        server.publish("stage", "{\"n\":2}".into());
        assert_eq!(next_event(&mut screen), ("stage".into(), "{\"n\":2}".into()));
    }

    /// The PIN is checked per request: changed between two commands on one connection, the second is told so, and
    /// the new PIN works on it at once.
    #[test]
    fn a_new_pin_between_two_commands_on_one_connection() {
        let (server, _, _) = serve();
        let hello = r#"{"cmd":"hello"}"#;
        let mut taps = BufReader::new(open(&server));
        write!(taps.get_mut(), "{}\r\n{hello}", command_head(PIN, hello)).unwrap();
        let first = answer(&mut taps);
        assert!(first.starts_with("HTTP/1.1 200 "), "{first}");
        server.set_pin("654321".into());
        // The server thread takes the new PIN between its other work: wait until it has.
        let started = std::time::Instant::now();
        let changed = loop {
            write!(taps.get_mut(), "{}\r\n{hello}", command_head(PIN, hello)).unwrap();
            let next = answer(&mut taps);
            if !next.starts_with("HTTP/1.1 200 ") || started.elapsed() > Duration::from_secs(2) {
                break next;
            }
        };
        assert!(changed.starts_with("HTTP/1.1 401 ") && changed.contains(r#""error":"changed""#), "{changed}");
        write!(taps.get_mut(), "{}\r\n{hello}", command_head("654321", hello)).unwrap();
        let again = answer(&mut taps);
        assert!(again.starts_with("HTTP/1.1 200 ") && !again.contains(first.split(r#""key":"#).nth(1).unwrap()), "{again}");
    }

    /// Wrong PINs on one kept connection count as on new ones: the fifth blocks it, the right one too.
    #[test]
    fn wrong_pins_on_one_connection_hold_it_back_too() {
        let (server, _, _) = serve();
        let mut reader = BufReader::new(open(&server));
        let wrong = r#"{"cmd":"hello"}"#;
        for n in 1..=5 {
            write!(reader.get_mut(), "{}\r\n{wrong}", command_head("111111", wrong)).unwrap();
            let answer = answer(&mut reader);
            let status = if n < 5 { "HTTP/1.1 401 " } else { "HTTP/1.1 429 " };
            assert!(answer.starts_with(status) && answer.contains("Connection: keep-alive"), "{n}: {answer}");
        }
        write!(reader.get_mut(), "{}\r\n{wrong}", command_head(PIN, wrong)).unwrap();
        assert!(answer(&mut reader).starts_with("HTTP/1.1 429 "));
    }

    /// Quiet streams get a ping every `KEEPALIVE`, all from one timer.
    #[test]
    fn quiet_streams_are_pinged() {
        let (server, _, _) = serve();
        let mut streams = [stream(server.port()), stream(server.port())];
        for stream in &mut streams {
            stream.get_ref().set_read_timeout(Some(super::KEEPALIVE + Duration::from_secs(2))).unwrap();
        }
        let started = std::time::Instant::now();
        for stream in &mut streams {
            assert_eq!(next_event_or_ping(stream), ("ping".into(), "1".into()));
        }
        assert!(started.elapsed() < super::KEEPALIVE + Duration::from_secs(1));
    }

    #[test]
    fn a_screen_gets_the_newest_event_at_once_then_each_change() {
        let (server, mut counts, _) = serve();
        let mut first = stream(server.port());
        assert_eq!(count(&mut counts), screens(1));
        server.publish("stage", "{\"n\":1}".into());
        assert_eq!(next_event(&mut first), ("stage".into(), "{\"n\":1}".into()));
        // A screen that comes later draws the newest at once.
        server.publish("stage", "{\"n\":2}".into());
        let mut second = stream(server.port());
        assert_eq!(count(&mut counts), screens(2));
        assert_eq!(next_event(&mut second), ("stage".into(), "{\"n\":2}".into()));
        assert_eq!(next_event(&mut first), ("stage".into(), "{\"n\":2}".into()));
        // Hanging up is noticed at once, not at the next ping.
        drop(first);
        assert_eq!(count(&mut counts), screens(1));
        drop(second);
        assert_eq!(count(&mut counts), screens(0));
        // With nobody left the newest is forgotten: it would be stale by the time a screen comes.
        let mut third = stream(server.port());
        assert_eq!(count(&mut counts), screens(1));
        server.publish("stage", "{\"n\":3}".into());
        assert_eq!(next_event(&mut third), ("stage".into(), "{\"n\":3}".into()));
    }

    /// One address's connections past `PER_ADDRESS` are answered 503, and stopping closes every one.
    #[test]
    fn connections_past_the_limit_are_refused_and_stopping_closes_all() {
        let (server, mut counts, _) = serve();
        let streams: Vec<_> = (0..PER_ADDRESS).map(|_| stream(server.port())).collect();
        for n in 1..=PER_ADDRESS {
            assert_eq!(count(&mut counts), screens(n));
        }
        let mut extra = open(&server);
        _ = extra.write_all(b"GET /stage HTTP/1.1\r\n\r\n");
        let mut answer = String::new();
        _ = extra.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 503 ") && answer.contains(r#""error":"busy""#), "{answer}");
        let port = server.port();
        drop(server);
        for reader in streams {
            closed(&mut reader.into_inner());
        }
        // Free again at once: turning it off and on keeps its address.
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn a_phone_signs_in_and_only_it_gets_the_phones_events() {
        let (server, mut counts, _) = serve();
        let wrong = get(&server, "/events?key=00000000000000000000000000000000");
        assert!(wrong.starts_with("HTTP/1.1 401 ") && wrong.contains(r#""error":"key""#), "{wrong}");
        let mut screen = stream(server.port());
        assert_eq!(count(&mut counts), screens(1));
        let old_key = super::tests::key(server.port());
        let mut phone = phone_stream(server.port());
        assert_eq!(count(&mut counts), Counts { screens: 1, phones: 1 });
        server.publish("service", "{\"n\":1}".into());
        server.publish("stage", "{\"n\":2}".into());
        assert_eq!(next_event(&mut phone), ("service".into(), "{\"n\":1}".into()));
        assert_eq!(next_event(&mut phone), ("stage".into(), "{\"n\":2}".into()));
        // The screen never hears of the service: its next event is the stage.
        assert_eq!(next_event(&mut screen), ("stage".into(), "{\"n\":2}".into()));
        // A screen that comes later gets the newest stage, still not the service.
        let mut later = stream(server.port());
        assert_eq!(count(&mut counts), Counts { screens: 2, phones: 1 });
        server.publish("live", "{\"n\":3}".into());
        server.publish("stage", "{\"n\":4}".into());
        assert_eq!(next_event(&mut later), ("stage".into(), "{\"n\":2}".into()));
        assert_eq!(next_event(&mut later), ("stage".into(), "{\"n\":4}".into()));
        // The clock and captions are the screens' alone.
        server.publish("clock", "\"9:41\"".into());
        server.publish("captions", "null".into());
        server.publish("live", "{\"n\":5}".into());
        assert_eq!(next_event(&mut later), ("clock".into(), "\"9:41\"".into()));
        assert_eq!(next_event(&mut later), ("captions".into(), "null".into()));
        // The phone's next ones: no clock or captions among them.
        for want in ["live", "stage", "live"] {
            assert_eq!(next_event(&mut phone).0, want);
        }
        // A new PIN signs the phone out; the screens stay.
        server.set_pin("654321".into());
        assert_eq!(count(&mut counts), Counts { screens: 2, phones: 0 });
        let mut rest = String::new();
        while phone.read_line(&mut rest).unwrap() > 0 {}
        // Its key went with the PIN; `hello` with the old PIN says it changed, and the new one gives a new key.
        let refused = get(&server, &format!("/events?key={old_key}"));
        assert!(refused.starts_with("HTTP/1.1 401 ") && refused.contains(r#""error":"key""#), "{refused}");
        let changed = post(server.port(), PIN, r#"{"cmd":"hello"}"#);
        assert!(changed.starts_with("HTTP/1.1 401 ") && changed.contains(r#""error":"changed""#), "{changed}");
        assert!(!post(server.port(), "654321", r#"{"cmd":"hello"}"#).contains(&old_key));
        drop((screen, later));
        assert_eq!(count(&mut counts), screens(1));
        assert_eq!(count(&mut counts), screens(0));
    }

    #[test]
    fn a_phones_command_goes_to_the_main_thread_and_its_answer_back() {
        let (server, _, mut asks) = serve();
        let port = server.port();
        let main = std::thread::spawn(move || {
            let asked = futures::executor::block_on(asks.next()).unwrap();
            assert_eq!(asked.command, crate::remote::command::Command::Slide { index: 2, token: 7 });
            _ = asked.answer.send(Err(crate::remote::command::Refusal::Locked));
            asks
        });
        let answer = post(port, PIN, r#"{"cmd":"slide","index":2,"token":7}"#);
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"), "{answer}");
        assert!(answer.ends_with(r#"{"error":"locked","ok":false}"#) || answer.ends_with(r#"{"ok":false,"error":"locked"}"#));
        let mut asks = main.join().unwrap();
        // Checking the PIN needs no main thread; nothing else gets past a wrong one, a bad body or no PIN.
        assert!(post(port, PIN, r#"{"cmd":"hello"}"#).contains(r#""ok":true"#));
        assert!(post(port, "000000", r#"{"cmd":"next"}"#).starts_with("HTTP/1.1 401 "));
        assert!(post(port, PIN, r#"{"cmd":"lock"}"#).starts_with("HTTP/1.1 400 "));
        assert!(post(port, PIN, r#"{"cmd":"#).starts_with("HTTP/1.1 400 "));
        assert!(asks.try_recv().is_err(), "a refused request reached the main thread");
        // A main thread that doesn't answer in time: `busy`, and the phone is not left waiting.
        let started = std::time::Instant::now();
        let busy = post(port, PIN, r#"{"cmd":"next"}"#);
        assert!(busy.starts_with("HTTP/1.1 503 ") && busy.contains(r#""error":"busy""#), "{busy}");
        assert!(started.elapsed() < super::ANSWER_TIMEOUT + Duration::from_secs(1));
        assert!(asks.try_recv().is_ok_and(|asked| asked.at <= started + Duration::from_millis(500)));
    }

    #[test]
    fn five_wrong_pins_hold_a_phone_back_with_the_time_to_wait() {
        let (server, _, _) = serve();
        for _ in 0..4 {
            assert!(post(server.port(), "111111", r#"{"cmd":"hello"}"#).starts_with("HTTP/1.1 401 "));
        }
        let blocked = post(server.port(), "111111", r#"{"cmd":"hello"}"#);
        assert!(blocked.starts_with("HTTP/1.1 429 ") && blocked.contains(r#""error":"blocked","wait":60}"#), "{blocked}");
        assert!(post(server.port(), PIN, r#"{"cmd":"hello"}"#).starts_with("HTTP/1.1 429 "));
    }

    /// With a library file, a phone's search is answered on the server's side, never by the main thread. Without
    /// one, it goes to the main thread like any command.
    #[test]
    fn a_phones_search_is_answered_without_the_main_thread() {
        let dir = std::env::temp_dir().join(format!("worship-badi-remote-reader-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        let db = crate::db::Db::open(&dir.join("library.db")).unwrap();
        let bible = crate::remote::search::tests::fill(&db);
        let (server, _, mut asks) = serve_library(db.file());
        let found = post(server.port(), PIN, &format!(r#"{{"cmd":"find_verses","bible":{bible},"text":"jn 3:16"}}"#));
        assert!(found.starts_with("HTTP/1.1 200 ") && found.contains(r#""label":"John 3:16""#), "{found}");
        let songs = post(server.port(), PIN, r#"{"cmd":"find_songs","text":"grace"}"#);
        assert!(songs.contains(r#""title":"Amazing Grace""#), "{songs}");
        assert!(asks.try_recv().is_err(), "a search reached the main thread");
        let (in_memory, _, mut asks) = serve();
        assert!(post(in_memory.port(), PIN, r#"{"cmd":"find_songs","text":""}"#).contains(r#""error":"busy""#));
        assert!(asks.try_recv().is_ok_and(|asked| asked.command.searches()));
        drop((server, in_memory, db));
        _ = std::fs::remove_dir_all(&dir);
    }

    /// The stream takes only the key `hello` gives: a wrong one, however many, never makes the phone wait, and a
    /// PIN in the address (which a page on another site can send, as an `<img>`) signs nothing in.
    #[test]
    fn a_wrong_stream_key_is_never_a_guess_and_a_pin_in_the_address_signs_nothing_in() {
        let (server, _, _) = serve();
        for n in 0..20 {
            let wrong = get(&server, &format!("/events?key={n:032x}"));
            assert!(wrong.starts_with("HTTP/1.1 401 "), "{wrong}");
            // As a cross-site `<img>` sends it: a screen's stream, which the page drops.
            drop(stream_at(server.port(), "/events?pin=000001&x=1"));
        }
        assert!(post(server.port(), PIN, r#"{"cmd":"hello"}"#).starts_with("HTTP/1.1 200 "));
        // With the right PIN in the address it is still only a screen: it never hears a phone's event.
        let mut screen = stream_at(server.port(), &format!("/events?pin={PIN}"));
        server.publish("live", "{}".into());
        server.publish("stage", "{}".into());
        assert_eq!(next_event(&mut screen).0, "stage");
        assert_eq!(server.phones(), 0);
    }

    /// Half-sent requests hold only their own share: a phone's stream and its commands still work.
    #[test]
    fn half_sent_requests_do_not_stop_a_signed_in_phone() {
        let (server, mut counts, asks) = serve();
        let mut phone = phone_stream(server.port());
        assert_eq!(count(&mut counts), Counts { screens: 0, phones: 1 });
        let stalled: Vec<_> = (0..PER_ADDRESS - 2)
            .map(|_| {
                let mut stream = open(&server);
                stream.write_all(b"GET /stage HTTP/1.1\r\nHost: tv\r\n").unwrap();
                stream
            })
            .collect();
        server.publish("live", "{\"n\":1}".into());
        assert_eq!(next_event(&mut phone), ("live".into(), "{\"n\":1}".into()));
        let main = std::thread::spawn(move || {
            let mut asks = asks;
            let asked = futures::executor::block_on(asks.next()).unwrap();
            _ = asked.answer.send(Ok(None));
        });
        assert!(post(server.port(), PIN, r#"{"cmd":"next"}"#).starts_with("HTTP/1.1 200 "));
        main.join().unwrap();
        drop(stalled);
    }

    /// Phones behind one router share an address: once it is signed in, 9 phones (2 connections each) and a page
    /// loading (3) fit, as before connections were kept; a PIN-less address keeps `PER_ADDRESS`.
    #[test]
    fn nine_phones_fit_behind_one_signed_in_address() {
        let ip = std::net::IpAddr::from([192, 168, 1, 7]);
        let mut admission = Admission::default();
        let let_in = (0..PER_TRUSTED + 1).filter(|_| admission.admit(ip, true)).count();
        assert_eq!(let_in, PER_TRUSTED);
        let mut admission = Admission::default();
        assert_eq!((0..PER_TRUSTED).filter(|_| admission.admit(ip, false)).count(), PER_ADDRESS);
    }

    /// The limits by address and kind, with addresses no loopback test can make.
    #[test]
    fn no_address_and_nobody_without_the_pin_takes_every_connection() {
        let ip = |n: u8| std::net::IpAddr::from([192, 168, 1, n]);
        let mut admission = Admission::default();
        // 32 PIN-less streams from one address: only its share gets in.
        let let_in = (0..32).filter(|_| admission.admit(ip(2), false)).count();
        assert_eq!(let_in, PER_ADDRESS);
        for _ in 0..PER_ADDRESS {
            admission.headed();
        }
        // A phone at another address signs in, opens its stream, and its commands come.
        assert!(admission.admit(ip(3), false));
        admission.headed();
        for _ in 0..3 {
            assert!(admission.admit(ip(3), true));
        }
        // Half-sent heads from many addresses fill only `MAX_READING`; streams without the PIN from many addresses
        // never reach the share kept for phones.
        let mut stalled = 0;
        for n in 10..40 {
            while admission.admit(ip(n), false) {
                stalled += 1;
            }
        }
        assert_eq!(stalled, MAX_READING);
        for _ in 0..MAX_READING {
            admission.headed();
        }
        for n in 40..100 {
            while admission.admit(ip(n), false) {
                admission.headed();
            }
        }
        assert_eq!((admission.untrusted, admission.open), (MAX_CONNECTIONS - RESERVED, MAX_CONNECTIONS - RESERVED + 3));
        // The rest is the phones': the one at .3 has 3, two more share what is left, then it is full.
        let phones = (0..RESERVED).filter(|&n| admission.admit(ip(200 + n as u8 % 2), true)).count();
        assert_eq!((phones, admission.open), (RESERVED - 3, MAX_CONNECTIONS));
        assert!(!admission.admit(ip(202), true));
        // Everything closed: nothing is left over, the map included.
        let mut closing = Admission::default();
        assert!(closing.admit(ip(5), false));
        closing.close(ip(5), false, true);
        assert!(closing.admit(ip(6), true));
        closing.close(ip(6), true, true);
        assert_eq!((closing.open, closing.untrusted, closing.reading, closing.by_address.len()), (0, 0, 0, 0));
    }
}
