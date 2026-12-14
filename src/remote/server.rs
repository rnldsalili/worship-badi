//! The server's thread, "remote": one smol executor that owns every socket. The main thread hands it events to send
//! (`publish`, never blocking) and hears how many screens are connected; it waits for the thread only when stopping
//! it, which takes a moment since nothing here blocks.
use super::http::{self, EVENTS_HEAD, PING, Parse, Reply};
use futures::channel::mpsc::UnboundedSender;
use smol::channel::{Receiver, Sender};
use smol::future::FutureExt as _;
use smol::io::{AsyncReadExt as _, AsyncWriteExt as _};
use smol::net::{TcpListener, TcpStream};
use smol::{LocalExecutor, Timer};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Connections open at once; more are closed as they come.
const MAX_CONNECTIONS: usize = 32;
/// A request's head must arrive within this.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// A screen that takes longer than this to take what was sent is dropped (its page reconnects).
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// A ping this often keeps a quiet stream open and the page's watchdog fed.
const KEEPALIVE: Duration = Duration::from_secs(10);

enum Control {
    Publish(&'static str, String),
    Stop,
}

/// The running server; dropping it stops it and closes every connection.
pub struct Server {
    control: Sender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    port: u16,
    screens: Arc<AtomicUsize>,
}

impl Server {
    /// Serves on `listener` from a thread of its own; every change of the number of event streams open (screens) is
    /// sent on `screens`.
    pub fn start(listener: std::net::TcpListener, screens: UnboundedSender<usize>) -> std::io::Result<Server> {
        let port = listener.local_addr()?.port();
        let (control, commands) = smol::channel::unbounded();
        let count = Arc::new(AtomicUsize::new(0));
        let shared = count.clone();
        let thread = std::thread::Builder::new().name("remote".into()).spawn(move || {
            let hub = Hub { latest: vec![], clients: vec![], open: 0, count: shared, tell: screens };
            let executor = LocalExecutor::new();
            smol::block_on(executor.run(run(&executor, listener, commands, Rc::new(RefCell::new(hub)))));
        })?;
        Ok(Server { control, thread: Some(thread), port, screens: count })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Screens with an event stream open.
    pub fn screens(&self) -> usize {
        self.screens.load(Ordering::Relaxed)
    }

    /// Sends `data` (one line of JSON) as event `name` to every screen, and to each one that connects later. A screen
    /// still busy with an older one of the same name gets only the newest.
    pub fn publish(&self, name: &'static str, data: String) {
        _ = self.control.try_send(Control::Publish(name, data));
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
    pending: RefCell<Slots>,
    bell: Sender<()>,
}

struct Hub {
    /// Sent to a screen as it connects, so it draws at once; cleared when the last one leaves, since the operator
    /// then stops sending and it would go stale.
    latest: Slots,
    clients: Vec<Rc<Client>>,
    /// Connections open, streams or not.
    open: usize,
    count: Arc<AtomicUsize>,
    tell: UnboundedSender<usize>,
}

impl Hub {
    fn publish(&mut self, name: &'static str, data: &str) {
        let bytes: Rc<[u8]> = http::event(name, data).into();
        put(&mut self.latest, name, &bytes);
        for client in &self.clients {
            put(&mut client.pending.borrow_mut(), name, &bytes);
            _ = client.bell.try_send(());
        }
    }

    fn counted(&mut self) {
        let n = self.clients.len();
        if n == 0 {
            self.latest.clear();
        }
        self.count.store(n, Ordering::Relaxed);
        _ = self.tell.unbounded_send(n);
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
    loop {
        // `race`, not `or`: a flood of connections must not starve the commands, Stop among them.
        let next = async { Next::Connection(listener.accept().await) }
            .race(async { Next::Command(commands.recv().await.ok()) })
            .await;
        match next {
            Next::Command(Some(Control::Publish(name, data))) => hub.borrow_mut().publish(name, &data),
            Next::Command(Some(Control::Stop) | None) => return,
            Next::Connection(Ok((stream, _))) => {
                if hub.borrow().open >= MAX_CONNECTIONS {
                    continue;
                }
                let open = Open::new(&hub);
                executor.spawn(async move { connection(stream, &open.0).await }).detach();
            }
            // Out of file handles and the like: don't spin.
            Next::Connection(Err(_)) => _ = Timer::after(Duration::from_millis(100)).await,
        }
    }
}

/// One open connection, counted until dropped.
struct Open(Rc<RefCell<Hub>>);

impl Open {
    fn new(hub: &Rc<RefCell<Hub>>) -> Open {
        hub.borrow_mut().open += 1;
        Open(hub.clone())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.borrow_mut().open -= 1;
    }
}

/// `future`, or None after `limit`.
async fn within<T>(limit: Duration, future: impl Future<Output = T>) -> Option<T> {
    async { Some(future.await) }.or(async {
        Timer::after(limit).await;
        None
    })
    .await
}

async fn connection(mut stream: TcpStream, hub: &Rc<RefCell<Hub>>) {
    // Each event is one small write: send it now, not after the next one.
    _ = stream.set_nodelay(true);
    let Some(Some(reply)) = within(READ_TIMEOUT, request(&mut stream)).await else { return };
    match reply {
        Reply::Events => events(stream, hub).await,
        Reply::Bytes(bytes) => {
            if !matches!(within(WRITE_TIMEOUT, stream.write_all(&bytes)).await, Some(Ok(()))) {
                return;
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
    }
}

/// Reads until a request's head is complete (or refused); None if the device hangs up first.
async fn request(stream: &mut TcpStream) -> Option<Reply> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        match http::parse(&buf) {
            Parse::Partial => {}
            parsed => return Some(http::reply(parsed)),
        }
        let n = stream.read(&mut chunk).await.ok().filter(|&n| n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// An event stream until the screen goes or stops taking what is sent.
async fn events(stream: TcpStream, hub: &Rc<RefCell<Hub>>) {
    let (bell, rung) = smol::channel::bounded(1);
    let client = Rc::new(Client { pending: RefCell::new(hub.borrow().latest.clone()), bell });
    {
        let mut hub = hub.borrow_mut();
        hub.clients.push(client.clone());
        hub.counted();
    }
    let mut out = EVENTS_HEAD.to_vec();
    // Handles to one socket: a read waits for the page to hang up while a write sends.
    let (mut writer, mut reader) = (stream.clone(), stream);
    loop {
        for (_, bytes) in client.pending.borrow_mut().drain(..) {
            out.extend_from_slice(&bytes);
        }
        if !out.is_empty() && !matches!(within(WRITE_TIMEOUT, writer.write_all(&out)).await, Some(Ok(()))) {
            break;
        }
        out.clear();
        enum Wake {
            News,
            Ping,
            Gone,
        }
        let mut scratch = [0u8; 256];
        // A page sends nothing on its stream: reading only notices that it hung up.
        let heard = async {
            match reader.read(&mut scratch).await {
                Ok(0) | Err(_) => Wake::Gone,
                Ok(_) => Wake::News,
            }
        };
        let ping = async {
            Timer::after(KEEPALIVE).await;
            Wake::Ping
        };
        match async { rung.recv().await.map_or(Wake::Gone, |()| Wake::News) }.or(ping).or(heard).await {
            Wake::News => {}
            Wake::Ping => out.extend_from_slice(PING),
            Wake::Gone => break,
        }
    }
    let mut hub = hub.borrow_mut();
    hub.clients.retain(|c| !Rc::ptr_eq(c, &client));
    hub.counted();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{MAX_CONNECTIONS, Server};
    use futures::StreamExt as _;
    use futures::channel::mpsc::UnboundedReceiver;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::Duration;

    /// A server on this computer only, and the screen counts it reports.
    pub(crate) fn serve() -> (Server, UnboundedReceiver<usize>) {
        let (tell, counts) = futures::channel::mpsc::unbounded();
        (Server::start(super::super::bind(&[0], true).unwrap(), tell).unwrap(), counts)
    }

    fn open(server: &Server) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream
    }

    fn get(server: &Server, path: &str) -> String {
        let mut stream = open(server);
        write!(stream, "GET {path} HTTP/1.1\r\nHost: tv\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// An event stream as a page opens it, read up to the end of the response's head and the `retry` line.
    pub(crate) fn stream(port: u16) -> BufReader<TcpStream> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(b"GET /events HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n").unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        while line != "retry: 2000\n" {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0, "the stream ended before its first line");
        }
        reader
    }

    /// The next event's name and data.
    pub(crate) fn next_event(reader: &mut BufReader<TcpStream>) -> (String, String) {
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

    /// The server closed `stream` with nothing more said: an end, or a reset, but not the read timing out.
    fn closed(stream: &mut TcpStream) {
        let mut rest = vec![];
        if let Err(error) = stream.read_to_end(&mut rest) {
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset, "{error}");
        }
        assert!(rest.is_empty(), "{}", String::from_utf8_lossy(&rest));
    }

    fn count(counts: &mut UnboundedReceiver<usize>) -> usize {
        futures::executor::block_on(async { counts.next().await.unwrap() })
    }

    #[test]
    fn pages_are_served_and_a_bad_request_is_answered() {
        let (server, _) = serve();
        assert!(get(&server, "/stage").starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(get(&server, "/nothing").starts_with("HTTP/1.1 404 "));
        let mut stream = open(&server);
        stream.write_all(&[b'x'; 9000]).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 431 "), "{answer}");
    }

    #[test]
    fn a_screen_gets_the_newest_event_at_once_then_each_change() {
        let (server, mut counts) = serve();
        let mut first = stream(server.port());
        assert_eq!(count(&mut counts), 1);
        server.publish("stage", "{\"n\":1}".into());
        assert_eq!(next_event(&mut first), ("stage".into(), "{\"n\":1}".into()));
        // A screen that comes later draws the newest at once.
        server.publish("stage", "{\"n\":2}".into());
        let mut second = stream(server.port());
        assert_eq!(count(&mut counts), 2);
        assert_eq!(next_event(&mut second), ("stage".into(), "{\"n\":2}".into()));
        assert_eq!(next_event(&mut first), ("stage".into(), "{\"n\":2}".into()));
        // Hanging up is noticed at once, not at the next ping.
        drop(first);
        assert_eq!(count(&mut counts), 1);
        drop(second);
        assert_eq!(count(&mut counts), 0);
        // With nobody left the newest is forgotten: it would be stale by the time a screen comes.
        let mut third = stream(server.port());
        assert_eq!(count(&mut counts), 1);
        server.publish("stage", "{\"n\":3}".into());
        assert_eq!(next_event(&mut third), ("stage".into(), "{\"n\":3}".into()));
    }

    #[test]
    fn connections_past_the_limit_are_closed_and_stopping_closes_all() {
        let (server, mut counts) = serve();
        let streams: Vec<_> = (0..MAX_CONNECTIONS).map(|_| stream(server.port())).collect();
        for n in 1..=MAX_CONNECTIONS {
            assert_eq!(count(&mut counts), n);
        }
        let mut extra = open(&server);
        _ = extra.write_all(b"GET /stage HTTP/1.1\r\n\r\n");
        closed(&mut extra);
        let port = server.port();
        drop(server);
        for reader in streams {
            closed(&mut reader.into_inner());
        }
        // Free again at once: turning it off and on keeps its address.
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }
}
