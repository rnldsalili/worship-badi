//! The QA channel: a test driver (an AI agent, a script) runs the real app through two files, the same
//! way on every system. On only when `WORSHIP_BADI_QA` names an existing folder; unset, the app never
//! starts a timer or touches a file for it. Use a scratch library with it (`WORSHIP_BADI_DB`).
//! With it on, the app does not bring itself to the front at launch (`main`), so a suite can run while someone
//! works on the same machine, unless `WORSHIP_BADI_QA_FRONT` is set (to anything). Commands, keys and the state
//! work either way; but macOS stops drawing a window another app's window covers (output and stage windows
//! went on drawing when tried), so a screenshot of the operator window needs the app in front. Whether a new
//! window takes the keyboard anyway is the desktop's choice. macOS: seen not to. Windows: it does when the window
//! asks, so while `behind()` the operator, Settings and startup-error windows open with `focus: false`, as outputs
//! and the stage always do, and Settings is not activated when asked for again; they open on top of the user's
//! windows without the keyboard. Linux: not yet tried.
//! With it on, the app also starts no automatic backups (`main`): a driven library may be a copy of a real one,
//! still naming its owner's backup folder.
//!
//! # Commands in: `<folder>/commands.txt`
//!
//! The driver creates the file and only ever appends to it, never rewrites or shortens it. Each line
//! ending in `\n` (or `\r\n`) is one command, in UTF-8. The app looks every 30 ms and runs at most one
//! line per look, in order, starting from the top of the file (lines written before the launch run
//! too). A line still missing its `\n` is left until it has one.
//!
//! | Line | Does |
//! |---|---|
//! | `next`, `black`, `song/Amazing Grace`, `bible/jn 3:16`, `item/2`… | Every `worshipbadi://` command, spelled as the URL after `worshipbadi://` and read by the same parser (`command_url`), so `%`, `?` and `#` in a title must be percent-encoded |
//! | `quit` | Quits the app (exit code 0) |
//! | `key/<keystrokes>` | Presses keys in the key window: `key/secondary-k`, `key/escape`, `key/shift-escape`, `key/cmd-,`. GPUI's spelling; `secondary-` is ⌘ on macOS and Ctrl elsewhere; several separated by spaces are pressed in turn |
//! | `type/<text>` | Types the rest of the line into the key window, one key per character, as a keyboard would: into the field that has the focus, or as the slide keys (`c`, `.`, `l`…) when none has |
//! | `action/<name>` | Dispatches a GPUI action by its full name to the key window's focus: `action/operator::ToggleOutput`, `action/settings::ShowSettings` |
//! | `import/<absolute path>` | Imports the file or folder as if dropped on the operator window (songs, Bibles, service packages, media): `import//home/me/Song.txt`, `import/C:\Songs\Song.txt` |
//! | `window/<operator, settings, output or stage>` | Makes that window the key window (`output`: the first open one). It is not brought to the front. The operator window at launch, and again once the chosen window closes |
//!
//! `quit` and the commands with a `/` in this table exist only here: a `worshipbadi://` link can't
//! reach them, since any web page can open one. An empty line does nothing. A line that is none of
//! these, a keystroke or action name GPUI doesn't know, a path that isn't there and a window that isn't
//! open are counted in `bad` and do nothing else. A command that is understood but finds nothing (no
//! such song) is not bad: the app shows its warning, as it does for a link.
//!
//! # State out: `<folder>/state.json`
//!
//! One flat JSON object, written whole (to `state.json.tmp`, then renamed over) whenever it changed,
//! checked every 30 ms. It first appears after the operator window's first frame, so the file appearing
//! is "the app is ready"; a `state.json` left by an earlier run is removed at launch, and `pid` tells
//! the runs apart. If the rename fails (a reader holding the file open on Windows) the app tries again
//! at the next look.
//!
//! **The seq rule:** `seq` counts the lines taken from `commands.txt`, good, bad and empty. After
//! appending its nth line the driver waits for `seq >= n`: the state carrying that `seq` already shows
//! everything the command did before it returned (the live slide, the cue, Black, the tab). What a
//! command only starts shows later: a window opening (`outputs_open`, `stage_open`, `settings_open`),
//! an import (`songs`), a fade's frames. Wait for the field itself.
//!
//! After a `key/`, `type/` or `action/` line the app draws the key window before it counts the line: keys go to
//! what the frame drawn last holds, and a covered window gets no frames of its own, so without this the first
//! key of the next line would miss the dialog this line opened.
//!
//! | Field | Is |
//! |---|---|
//! | `seq`, `bad`, `last_bad` | Lines taken; how many were bad; the last bad line, or null |
//! | `pid`, `startup_ms` | The process; milliseconds from the top of `main` to the operator window's first frame request (the window is built and drawn once, about to be shown) |
//! | `key_window` | Where `key/`, `type/` and `action/` go: `operator`, `settings`, `output` or `stage` |
//! | `tab` | `songs`, `bible`, `service`, `listen` or `media` |
//! | `item_title`, `item`, `slides` | The item in the slide list: its title, its number in the service as `item/<n>` counts (null when it came from Songs, Bible or Media), how many slides it has |
//! | `cue_ix`, `live_ix` | The slide `next` shows first, and the slide on the output, counted from 0; null for none |
//! | `live_item`, `live_item_title` | The service item whose slide went to the output last: its number and row label, or null |
//! | `service_items`, `songs`, `bibles` | Numbered items in the open service; songs listed in the Songs tab (under its search); Bibles in the library (an import adds one when it has finished) |
//! | `text`, `second_text`, `caption`, `footer` | The live slide: its lines, its second-language lines (null when it has none), the reference under it, the copyright line |
//! | `black`, `cleared`, `logo`, `quick_text`, `test_pattern`, `locked` | Black, text cleared (Esc), the logo screen, a quick text, the test pattern, the output lock |
//! | `theme_id`, `theme_name`, `media` | The live slide's theme; the live media file's path, or null |
//! | `message`, `overlay`, `hide_background`, `captions` | The audience message's text or null; corner overlay on; Clear background on; live captions on |
//! | `outputs`, `outputs_open`, `stage_open`, `settings_open` | Outputs in Settings → Outputs; output windows open now; whether the stage display and Settings windows are open |
//! | `remote_url`, `remote_screens`, `remote_phones` | The local-network server as this computer reaches it (`http://127.0.0.1:<port>`; a driven app takes any free port and listens on this computer only), or null while it is off or couldn't start; stage event streams open on it (screens) and signed-in phones' streams |
//! | `sermon_timer`, `service_timer`, `stage_message` | The stage display's timers, each `running`, `paused` or null (never started, or reset), and its message or null |
//! | `output_renders` | Experimental: times an output window drew, all outputs together |
//! | `transition_frames`, `transition_ms`, `transition_max_gap_ms` | Experimental: the latest run of output draws with a fade or move under way (one more draw ends it): draws, first to last, and the longest wait between two. With several outputs their draws are mixed; GPUI draws an inactive app's windows less often |
use crate::command_url::{UrlCommand, parse_command_url};
use crate::operator::Operator;
use gpui_kit::*;
use std::io::{BufRead as _, Seek as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the commands are read and the state compared.
const TICK: Duration = Duration::from_millis(30);

/// The channel's folder, and when `main` started.
pub struct Qa {
    dir: PathBuf,
    started: Instant,
    /// `WORSHIP_BADI_QA_FRONT` is set: come to the front at launch, as without the channel.
    pub front: bool,
}

/// The channel, when `WORSHIP_BADI_QA` asks for it. Call first in `main`: `startup_ms` counts from here.
pub fn from_env() -> Option<Qa> {
    let dir = PathBuf::from(std::env::var_os("WORSHIP_BADI_QA")?);
    if !dir.is_dir() {
        eprintln!("WORSHIP_BADI_QA is not a folder, so the QA channel is off: {}", dir.display());
        return None;
    }
    let front = std::env::var_os("WORSHIP_BADI_QA_FRONT").is_some();
    BEHIND.store(!front, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    Some(Qa { dir, started: Instant::now(), front })
}

static BEHIND: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);

/// The channel is on: the local-network server then takes any free port on this computer only (`remote::ports`).
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The channel is on and the app stays behind its user's windows: nothing of the app may ask for the keyboard.
pub fn behind() -> bool {
    BEHIND.load(Ordering::Relaxed)
}

impl Qa {
    /// Starts reading commands and writing state at the operator window's first frame. Call while the
    /// window is built, before it has drawn.
    pub fn start(self, operator: &Entity<Operator>, window: &Window) {
        // Weak: closing the operator window must release it, and its release quits the app.
        let operator = operator.downgrade();
        _ = std::fs::remove_file(self.dir.join("state.json"));
        window.on_next_frame(move |window, cx| {
            PACING.set(Some(Pacing::default()));
            let os = cx.platform_info().os;
            let mut channel = Channel {
                commands: Reader { path: self.dir.join("commands.txt"), offset: 0 },
                dir: self.dir,
                operator,
                window: window.window_handle(),
                target: Target::Operator,
                written: String::new(),
                counts: State {
                    pid: std::process::id(),
                    startup_ms: self.started.elapsed().as_millis() as u64,
                    ..State::default()
                },
            };
            cx.spawn(async move |cx| {
                // Until the operator is gone: the app is quitting.
                loop {
                    if let Some(line) = channel.commands.next_line() {
                        let done = match std::str::from_utf8(&line).ok().map(|text| (text, parse(text, os))) {
                            Some((text, _)) if text.trim().is_empty() => true,
                            Some((_, Some(command))) => {
                                let keys = matches!(command, Command::Keys(_) | Command::Action(_));
                                let done = channel.run(command, cx);
                                if keys {
                                    channel.draw(cx);
                                }
                                done
                            }
                            _ => false,
                        };
                        if !done {
                            channel.counts.bad += 1;
                            channel.counts.last_bad = Some(String::from_utf8_lossy(&line).into_owned());
                        }
                        channel.counts.seq += 1;
                    }
                    // A new turn of the app: what the command set off (observers, a dispatched action) has run.
                    if !cx.update(|cx| channel.write_state(cx)) {
                        break;
                    }
                    cx.background_executor().timer(TICK).await;
                }
            })
            .detach();
        });
    }
}

/// `commands.txt` and how much of it has been run.
struct Reader {
    path: PathBuf,
    /// Bytes taken so far: whole lines only.
    offset: u64,
}

impl Reader {
    /// The next whole line without its line end, or None while there is none (no file yet, nothing
    /// new, or a line still being written).
    fn next_line(&mut self) -> Option<Vec<u8>> {
        let mut file = std::fs::File::open(&self.path).ok()?;
        file.seek(std::io::SeekFrom::Start(self.offset)).ok()?;
        let mut line = Vec::new();
        std::io::BufReader::new(file).read_until(b'\n', &mut line).ok()?;
        if line.pop() != Some(b'\n') {
            return None;
        }
        self.offset += line.len() as u64 + 1;
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Some(line)
    }
}

/// A window `key/`, `type/` and `action/` can go to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Operator,
    Settings,
    Output,
    Stage,
}

/// A line of `commands.txt`.
#[derive(Debug, PartialEq)]
enum Command {
    Url(UrlCommand),
    Quit,
    /// `key/` and `type/`: the keys to press, in turn.
    Keys(Vec<Keystroke>),
    Action(String),
    Import(PathBuf),
    Window(Target),
}

/// Reads a line; `os` says what `secondary-` is. The names here are tried first and never reach the URL
/// parser, so no link can spell them.
fn parse(line: &str, os: OperatingSystem) -> Option<Command> {
    let (name, arg) = line.split_once('/').unwrap_or((line, ""));
    let given = |arg: &str| (!arg.is_empty()).then(|| arg.to_string());
    Some(match name.to_ascii_lowercase().as_str() {
        "quit" if line.trim().eq_ignore_ascii_case("quit") => Command::Quit,
        "key" => Command::Keys(
            given(arg.trim())?.split_whitespace().map(|key| Keystroke::parse_with_os(key, os).ok()).collect::<Option<_>>()?,
        ),
        // As written, spaces included.
        "type" => Command::Keys(given(arg)?.chars().map(typed).collect()),
        "action" => Command::Action(given(arg.trim())?),
        "import" => Command::Import(Some(PathBuf::from(arg.trim())).filter(|path| path.is_absolute())?),
        "window" => Command::Window(match arg.trim().to_ascii_lowercase().as_str() {
            "operator" => Target::Operator,
            "settings" => Target::Settings,
            "output" => Target::Output,
            "stage" => Target::Stage,
            _ => return None,
        }),
        _ => Command::Url(parse_command_url(&format!("worshipbadi://{line}"))?),
    })
}

/// The key a keyboard sends for a typed character.
fn typed(ch: char) -> Keystroke {
    let key = if ch == ' ' { "space".to_string() } else { ch.to_lowercase().to_string() };
    let modifiers = Modifiers { shift: ch.is_uppercase(), ..Modifiers::default() };
    Keystroke { modifiers, key, key_char: Some(ch.to_string()) }
}

/// The running channel.
struct Channel {
    dir: PathBuf,
    commands: Reader,
    operator: WeakEntity<Operator>,
    /// The operator window.
    window: AnyWindowHandle,
    /// The key window.
    target: Target,
    /// `state.json` as last written.
    written: String,
    /// `seq`, `bad`, `last_bad`, `pid` and `startup_ms`; the rest is filled in at each look.
    counts: State,
}

impl Channel {
    /// Runs a command; false when it names something that isn't there.
    fn run(&mut self, command: Command, cx: &mut AsyncApp) -> bool {
        match command {
            Command::Url(command) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.run_command(command, window, cx)))
            }
            Command::Quit => {
                cx.update(|cx| cx.quit());
                true
            }
            // A turn of the app for each key, as between a typist's: what the last one set off has run.
            Command::Keys(keys) => keys.into_iter().all(|key| {
                cx.update(|cx| {
                    self.key_window(cx).update(cx, |_, window, cx| _ = window.dispatch_keystroke(key, cx)).is_ok()
                })
            }),
            Command::Action(name) => cx.update(|cx| match cx.build_action(&name, None) {
                Ok(action) => self.key_window(cx).update(cx, |_, window, cx| window.dispatch_action(action, cx)).is_ok(),
                Err(_) => false,
            }),
            Command::Import(path) => {
                path.exists()
                    && cx.update(|cx| self.operate(cx, |operator, window, cx| operator.import_dropped(&[path], window, cx)))
            }
            Command::Window(target) => {
                let open = cx.update(|cx| self.find(target, cx)).is_some();
                if open {
                    self.target = target;
                }
                open
            }
        }
    }

    /// Draws the key window now, so the next line's keys go to what this line's keys or action set off (a
    /// dialog's field, a search's rows): a window covered by another app's gets no frames of its own.
    fn draw(&mut self, cx: &mut AsyncApp) {
        cx.update(|cx| _ = self.key_window(cx).update(cx, |_, window, cx| window.draw(cx).clear(cx)));
    }

    /// Calls the operator in its window; false when it is gone.
    fn operate(&self, cx: &mut App, f: impl FnOnce(&mut Operator, &mut Window, &mut Context<Operator>)) -> bool {
        let operator = self.operator.clone();
        let ran = self.window.update(cx, |_, window, cx| operator.update(cx, |operator, cx| f(operator, window, cx)).is_ok());
        ran.unwrap_or(false)
    }

    fn find(&self, target: Target, cx: &mut App) -> Option<AnyWindowHandle> {
        match target {
            Target::Operator => Some(self.window),
            Target::Settings => crate::settings::window(cx),
            Target::Output | Target::Stage => {
                self.operator.update(cx, |operator, cx| operator.qa_window(target == Target::Stage, cx)).ok().flatten()
            }
        }
    }

    /// The key window; the operator's again once the chosen one has closed.
    fn key_window(&mut self, cx: &mut App) -> AnyWindowHandle {
        self.find(self.target, cx).unwrap_or_else(|| {
            self.target = Target::Operator;
            self.window
        })
    }

    /// Writes `state.json` if it would differ from the one written last; false once the operator is gone.
    fn write_state(&mut self, cx: &mut App) -> bool {
        self.key_window(cx);
        let mut state = State {
            key_window: match self.target {
                Target::Operator => "operator",
                Target::Settings => "settings",
                Target::Output => "output",
                Target::Stage => "stage",
            },
            settings_open: crate::settings::window(cx).is_some(),
            ..self.counts.clone()
        };
        if let Some(pacing) = PACING.get() {
            let ms = |d: Duration| (d.as_secs_f64() * 10_000.).round() / 10.;
            state.output_renders = pacing.renders;
            state.transition_frames = pacing.frames;
            state.transition_ms = ms(pacing.last.duration_since(pacing.first));
            state.transition_max_gap_ms = ms(pacing.gap);
        }
        if self.operator.update(cx, |operator, cx| operator.qa_state(&mut state, cx)).is_err() {
            return false;
        }
        let json = serde_json::to_string_pretty(&state).unwrap_or_default();
        if json != self.written {
            let (tmp, file) = (self.dir.join("state.json.tmp"), self.dir.join("state.json"));
            // A failure (a reader holding the file) leaves `written` as it was: the next look tries again.
            if std::fs::write(&tmp, &json).and_then(|_| std::fs::rename(&tmp, &file)).is_ok() {
                self.written = json;
            }
        }
        true
    }
}

/// `state.json`: its keys are these fields' names, described at the top of this file.
/// `Operator::qa_state` fills the operator's and the live slide's.
#[derive(Clone, Default, serde::Serialize)]
pub struct State {
    pub seq: u64,
    pub bad: u64,
    pub last_bad: Option<String>,
    pub pid: u32,
    pub startup_ms: u64,
    pub key_window: &'static str,
    pub tab: &'static str,
    pub item_title: String,
    pub item: Option<usize>,
    pub slides: usize,
    pub cue_ix: Option<usize>,
    pub live_ix: Option<usize>,
    pub live_item: Option<usize>,
    pub live_item_title: Option<String>,
    pub service_items: usize,
    pub songs: usize,
    pub bibles: usize,
    pub text: String,
    pub second_text: Option<String>,
    pub caption: String,
    pub footer: String,
    pub black: bool,
    pub cleared: bool,
    pub logo: bool,
    pub quick_text: bool,
    pub test_pattern: bool,
    pub locked: bool,
    pub theme_id: i64,
    pub theme_name: String,
    pub media: Option<String>,
    pub message: Option<String>,
    pub overlay: bool,
    pub hide_background: bool,
    pub captions: bool,
    pub outputs: usize,
    pub outputs_open: usize,
    pub stage_open: bool,
    pub settings_open: bool,
    pub remote_url: Option<String>,
    pub remote_screens: usize,
    pub remote_phones: usize,
    pub sermon_timer: Option<&'static str>,
    pub service_timer: Option<&'static str>,
    pub stage_message: Option<String>,
    pub output_renders: u64,
    pub transition_frames: u32,
    pub transition_ms: f64,
    pub transition_max_gap_ms: f64,
}

/// The output windows' draws; see `output_renders` and `transition_*` at the top of this file.
#[derive(Clone, Copy)]
struct Pacing {
    renders: u64,
    /// A transition was under way at the last draw.
    moving: bool,
    frames: u32,
    first: Instant,
    last: Instant,
    gap: Duration,
}

impl Default for Pacing {
    fn default() -> Self {
        let now = Instant::now();
        Self { renders: 0, moving: false, frames: 0, first: now, last: now, gap: Duration::ZERO }
    }
}

thread_local! {
    /// None unless the channel is on: then `frame` is one check and nothing else.
    static PACING: std::cell::Cell<Option<Pacing>> = const { std::cell::Cell::new(None) };
}

/// From an output window's draw; `animating`: a fade or move is under way, so it asked for another frame.
pub fn frame(animating: bool) {
    let Some(mut pacing) = PACING.get() else { return };
    let now = Instant::now();
    pacing.renders += 1;
    if animating && !pacing.moving {
        (pacing.frames, pacing.first, pacing.last, pacing.gap) = (0, now, now, Duration::ZERO);
    }
    if animating || pacing.moving {
        pacing.frames += 1;
        pacing.gap = pacing.gap.max(now.duration_since(pacing.last));
        pacing.last = now;
    }
    pacing.moving = animating;
    PACING.set(Some(pacing));
}

#[cfg(test)]
mod tests {
    use super::{Command, Reader, State, Target, typed};
    use crate::command_url::{UrlCommand, parse_command_url};
    use gpui_kit::{Keystroke, OperatingSystem};
    use std::io::Write as _;

    fn parse(line: &str) -> Option<Command> {
        super::parse(line, OperatingSystem::Mac)
    }

    /// A commands file in a folder of its own, and a reader at its top.
    fn commands(name: &str) -> (std::path::PathBuf, Reader) {
        let dir = std::env::temp_dir().join(format!("worship-badi-qa-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("commands.txt");
        (path.clone(), Reader { path, offset: 0 })
    }

    fn append(path: &std::path::Path, bytes: &[u8]) {
        std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(bytes).unwrap();
    }

    #[test]
    fn whole_lines_are_taken_once_across_appends() {
        let (path, mut reader) = commands("appends");
        // No file yet.
        assert_eq!(reader.next_line(), None);
        append(&path, b"next\nbla");
        assert_eq!(reader.next_line().as_deref(), Some(&b"next"[..]));
        // The line still being written waits, however often it is looked at.
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.offset, 5);
        append(&path, b"ck\r\n\nsong/Caf\xc3\xa9\n");
        assert_eq!(reader.next_line().as_deref(), Some(&b"black"[..]));
        // An empty line is a line.
        assert_eq!(reader.next_line().as_deref(), Some(&b""[..]));
        assert_eq!(reader.next_line().as_deref(), Some("song/Café".as_bytes()));
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.offset, std::fs::metadata(&path).unwrap().len());
        _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn bytes_that_are_not_utf8_are_a_bad_line_not_a_panic() {
        let (path, mut reader) = commands("utf8");
        append(&path, b"song/\xff\xfe\nnext\n");
        let line = reader.next_line().unwrap();
        assert!(std::str::from_utf8(&line).is_err());
        assert_eq!(reader.next_line().as_deref(), Some(&b"next"[..]));
        _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn lines_are_url_commands_or_qa_commands() {
        assert_eq!(parse("next"), Some(Command::Url(UrlCommand::Next)));
        assert_eq!(parse("song/Amazing Grace"), Some(Command::Url(UrlCommand::Song("Amazing Grace".into()))));
        assert_eq!(parse("bible/jn 3:16"), Some(Command::Url(UrlCommand::Bible("jn 3:16".into()))));
        assert_eq!(parse("Item/2"), Some(Command::Url(UrlCommand::Item(2))));
        assert_eq!(parse("quit"), Some(Command::Quit));
        let keys = |keys: &[&'static str]| Some(Command::Keys(keys.iter().map(|k| Keystroke::parse(k).unwrap()).collect()));
        // `secondary-` is the system's own: ⌘ on a Mac, Ctrl elsewhere.
        assert_eq!(parse("key/secondary-k"), keys(&["cmd-k"]));
        assert_eq!(super::parse("key/secondary-k", OperatingSystem::Linux), keys(&["ctrl-k"]));
        assert_eq!(parse("key/escape shift-escape"), keys(&["escape", "shift-escape"]));
        // The first slash ends the name: the rest is the key, the text or the path.
        assert_eq!(parse("key/cmd-/"), keys(&["cmd-/"]));
        // Typed as written, spaces included: a capital is the key with Shift, as a keyboard sends it.
        assert_eq!(parse("type/ A/b"), Some(Command::Keys(" A/b".chars().map(typed).collect())));
        assert_eq!(typed('A'), Keystroke { key_char: Some("A".into()), ..Keystroke::parse("shift-a").unwrap() });
        assert_eq!(typed(' '), Keystroke { key_char: Some(" ".into()), ..Keystroke::parse("space").unwrap() });
        assert_eq!(parse("action/operator::ToggleOutput"), Some(Command::Action("operator::ToggleOutput".into())));
        assert_eq!(parse("window/Settings"), Some(Command::Window(Target::Settings)));
        let path = std::env::temp_dir().join("Amazing Grace.txt");
        assert_eq!(parse(&format!("import/{}", path.display())), Some(Command::Import(path)));
        let bad = ["", "jump", "quit/now", "key/", "type/", "action/", "import/song.txt", "window/", "window/preview", "next/1"];
        for bad in bad {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    /// Any web page can open a link: the commands only this channel has must stay off it.
    #[test]
    fn no_link_reaches_a_qa_command() {
        // An absolute path of this system, the only kind `import/` takes: `/tmp/x` is not one on Windows.
        let import = format!("import/{}", std::env::temp_dir().join("x").display());
        for line in ["quit", "key/escape", "type/a", "action/app::Quit", &import, "window/operator"] {
            assert!(!matches!(parse(line), None | Some(Command::Url(_))), "{line}");
            assert_eq!(parse_command_url(&format!("worshipbadi://{line}")), None, "{line}");
        }
    }

    /// The driver reads these names: renaming one is a change to the protocol at the top of this file.
    #[test]
    fn state_keys_are_the_protocol() {
        let state = serde_json::to_value(State::default()).unwrap();
        let mut keys: Vec<&str> = state.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        let mut expected = [
            "seq", "bad", "last_bad", "pid", "startup_ms", "key_window", "tab", "item_title", "item", "slides", "cue_ix",
            "live_ix", "live_item", "live_item_title", "service_items", "songs", "bibles", "text", "second_text", "caption",
            "footer",
            "black", "cleared", "logo", "quick_text", "test_pattern", "locked", "theme_id", "theme_name", "media", "message",
            "overlay", "hide_background", "captions", "outputs", "outputs_open", "stage_open", "settings_open",
            "remote_url", "remote_screens", "remote_phones", "sermon_timer", "service_timer", "stage_message", "output_renders", "transition_frames", "transition_ms",
            "transition_max_gap_ms",
        ];
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    /// Names each `UrlCommand`. The match is exhaustive, so a new variant doesn't compile until it is listed here.
    macro_rules! url_commands {
        ($($variant:pat => $name:literal),* $(,)?) => {
            const URL_COMMANDS: &[&str] = &[$($name),*];
            fn url_command(command: &UrlCommand) -> &'static str {
                use UrlCommand::*;
                match command { $($variant => $name),* }
            }
        };
    }
    url_commands! {
        Next => "next", Previous => "previous", First => "first", Last => "last", Clear => "clear", Black => "black",
        Output => "output", Stage => "stage", Logo => "logo", Lock => "lock", NextItem => "item/next",
        PreviousItem => "item/previous", Item(_) => "item/<n>", Song(_) => "song/<title>", Bible(_) => "bible/<reference>",
        HideMessage => "message/hide", Overlay => "overlay", ClearAll => "clearall", Captions => "captions",
    }

    /// A Python string literal at the start of `s` (`'…'` or `"…"`, escapes left as written): its text, then the rest.
    fn literal(s: &str) -> Option<(&str, &str)> {
        let quote = s.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let mut escaped = false;
        for (i, c) in s.char_indices().skip(1) {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if c == quote => return Some((&s[1..i], &s[i + 1..])),
                _ => {}
            }
        }
        None
    }

    /// A call's arguments, `s` starting just after its `(`.
    fn arguments(start: &str) -> &str {
        let (mut s, mut depth) = (start, 0);
        loop {
            if let Some((_, rest)) = literal(s) {
                s = rest;
                continue;
            }
            let Some(c) = s.chars().next() else { return start };
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth == 0 => return &start[..start.len() - s.len()],
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            s = &s[c.len_utf8()..];
        }
    }

    /// The lines app.py's e2e scenarios send: the leading string arguments of each `t.do(…)` in a function that
    /// `SCENARIOS` lists, but not from a call with `allow_bad=True` (lines meant to be refused).
    fn scenario_lines(app: &str) -> Vec<String> {
        let listed: String = app
            .lines()
            .skip_while(|line| !line.starts_with("SCENARIOS"))
            .take_while(|line| !line.trim().is_empty())
            .collect();
        let is_listed = |name: &str| listed.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == name);
        let (mut body, mut inside) = (String::new(), false);
        for line in app.lines() {
            if let Some(def) = line.strip_prefix("def ") {
                inside = def.starts_with("s_") && is_listed(def.split('(').next().unwrap_or_default());
            } else if line.starts_with(|c: char| !c.is_whitespace()) {
                inside = false;
            } else if inside {
                body.extend([line, "\n"]);
            }
        }
        let mut lines = vec![];
        for (at, _) in body.match_indices("t.do(") {
            let args = arguments(&body[at + "t.do(".len()..]);
            if args.split_whitespace().collect::<String>().contains("allow_bad=True") {
                continue;
            }
            let mut rest = args.trim_start();
            while let Some((line, after)) = literal(rest) {
                let after = after.trim_start();
                if !(after.is_empty() || after.starts_with(',')) {
                    break;
                }
                lines.push(line.to_string());
                rest = after.trim_start_matches(',').trim_start();
            }
        }
        lines
    }

    #[test]
    fn scenario_lines_are_the_sent_ones() {
        let app = "def helper(t):\n    t.do('black')\n\n\
            def s_one(t: Run) -> None:\n    t.start('bible')\n    t.do('song/A', \"song/Don't\", key_window='output')\n\
            \x20   t.do(\n        'next',\n        wait={'overlay': True},\n    )\n    t.do('next/1', allow_bad=True)\n\
            \x20   t.do(f'song/{x}', 'last')\n\n\
            def s_unlisted(t: Run) -> None:\n    t.do('first')\n\n\
            SCENARIOS = {fn.__name__[2:]: fn for fn in (\n    s_one,\n)}\n";
        assert_eq!(scenario_lines(app), ["song/A", "song/Don't", "next"]);
    }

    /// A new URL command can't ship undriven: an e2e scenario in the quality skill's app.py sends it (E2E.md, Add a
    /// scenario), or `UNDRIVEN` names it with the reason the channel can't.
    #[test]
    fn every_url_command_has_an_e2e_scenario() {
        const UNDRIVEN: [&str; 1] = ["captions"]; // the listener needs the microphone and the bundled app
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".agents/skills/quality/app.py");
        let app = std::fs::read_to_string(app).unwrap();
        let sent: std::collections::HashSet<&str> = scenario_lines(&app)
            .iter()
            .filter_map(|line| match parse(line)? {
                Command::Url(command) => Some(url_command(&command)),
                _ => None,
            })
            .collect();
        assert!(UNDRIVEN.iter().all(|name| URL_COMMANDS.contains(name)), "{UNDRIVEN:?}");
        for name in URL_COMMANDS {
            if UNDRIVEN.contains(name) {
                assert!(!sent.contains(name), "a scenario sends `{name}` now: take it out of UNDRIVEN");
            } else {
                assert!(sent.contains(name), "no e2e scenario sends `{name}`: add one to .agents/skills/quality/app.py");
            }
        }
    }
}
