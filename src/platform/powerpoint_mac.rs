//! PowerPoint for Mac, asked in AppleScript. Only one runs at a time, so it may be the operator's own, with work in it that
//! isn't saved: what this did not start or open, it leaves alone.
use super::PowerPointNeeds;
use super::job::Job;
use anyhow::{Context as _, Result, anyhow, bail};
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSAppleEventDescriptor, NSBundle, NSString, ns_string};
use std::ffi::OsString;
use std::fs::File;
use std::io::{Error, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

const ID: &str = "com.microsoft.Powerpoint";
/// The first made for this system's scripting as it is used here.
const OLDEST: u32 = 16;

const LIMIT: Duration = Duration::from_secs(120);
/// How long PowerPoint may take to start, and then to be hidden.
const STARTS_WITHIN: Duration = Duration::from_secs(60);
const HIDES_WITHIN: Duration = Duration::from_secs(2);
/// One that is open already answers nobody while a dialog of its own waits.
const ANSWERS_WITHIN: Duration = Duration::from_secs(15);
/// `open` returns only once a dialog about the file is answered, which nobody sees when PowerPoint is hidden.
const OPENS_WITHIN: Duration = Duration::from_secs(60);
const CLOSES_WITHIN: Duration = Duration::from_secs(10);
/// The same after a cancel: quitting the app waits 2 s for all of it.
const HURRIES_WITHIN: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(20);

/// Ends with this instead of a number of AppleScript's own.
const IN_A_SHOW: i32 = 1001;
const NOT_OPEN: i32 = 1002;
const OTHERS_OPEN: i32 = 1003;
/// AppleScript's, for what the system's *Automation* settings don't allow.
const NOT_ALLOWED: i32 = -1743;

/// Its macros setting can't be read, so it couldn't be put back in the operator's own.
const READY: &str = r#"on run argv
  if application id "com.microsoft.Powerpoint" is not running then error number -600
  tell application id "com.microsoft.Powerpoint"
    if (count of slide show windows) > 0 then error number 1001
    if item 1 of argv is "ours" then set automation security to msoAutomationSecurityForceDisable
  end tell
end run"#;
const OPEN: &str = r#"on run argv
  set deck to POSIX file (item 1 of argv)
  if application id "com.microsoft.Powerpoint" is not running then error number -600
  tell application id "com.microsoft.Powerpoint"
    open deck
    if not (exists presentation (item 2 of argv)) then error number 1002
  end tell
end run"#;
const SAVE: &str = r#"on run argv
  set made to POSIX file (item 1 of argv)
  if application id "com.microsoft.Powerpoint" is not running then error number -600
  tell application id "com.microsoft.Powerpoint" to save presentation (item 2 of argv) in made as save as PDF
end run"#;
const CLOSE: &str = r#"on run argv
  if application id "com.microsoft.Powerpoint" is not running then return
  tell application id "com.microsoft.Powerpoint"
    if exists presentation (item 1 of argv) then close presentation (item 1 of argv) saving no
    if (count of presentations) > 0 then error number 1003
  end tell
end run"#;

/// Whether PowerPoint is installed and takes files ending in `ext`. Starts nothing.
pub fn find(ext: &str) -> bool {
    ["pptx", "ppsx", "ppt", "pps"].contains(&ext) && version().is_some_and(|version| version >= OLDEST)
}

fn version() -> Option<u32> {
    let app = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(ID))?;
    let version = NSBundle::bundleWithURL(&app)?.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))?;
    version.downcast::<NSString>().ok()?.to_string().split('.').next()?.parse().ok()
}

pub fn convert(deck: &Path, pdf: &Path, cancel: &AtomicBool) -> Result<()> {
    let (deck, pdf) = (std::path::absolute(deck)?, std::path::absolute(pdf)?);
    let name = deck.file_name().context("the file has no name")?.to_owned();
    let powerpoint = PowerPoint::take(cancel)?;
    let made = powerpoint.make(&deck, &name, &pdf, cancel);
    powerpoint.leave(&name, made.is_ok(), cancel);
    made
}

struct PowerPoint {
    pid: libc::pid_t,
    /// Started here, hidden, for the operator not to notice.
    ours: bool,
    hidden: bool,
}

fn running() -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(ID)).firstObject()
}

fn wait_for(within: Duration, cancel: &AtomicBool, there: impl Fn() -> bool) -> bool {
    let until = Instant::now() + within;
    while !there() {
        if cancel.load(Ordering::Relaxed) || Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
    true
}

impl PowerPoint {
    /// The one that runs, or a new one.
    fn take(cancel: &AtomicBool) -> Result<PowerPoint> {
        if let Some(app) = running() {
            return Ok(PowerPoint { pid: app.processIdentifier(), ours: false, hidden: false });
        }
        let args = ["-g", "-j", "-b", ID].map(OsString::from);
        // Not stopped by a cancel: what it starts would be left behind.
        let (status, said) =
            Job::start(Path::new("/usr/bin/open"), &args, Path::new("/"), &[])?.wait(Instant::now() + STARTS_WITHIN, &AtomicBool::new(false))?;
        if !status.success() {
            bail!("PowerPoint can't be started: {}", said.trim());
        }
        let app = running().context("PowerPoint closed as soon as it started")?;
        let mut powerpoint = PowerPoint { pid: app.processIdentifier(), ours: true, hidden: false };
        // Asked for something earlier, it comes to the front.
        let started = wait_for(STARTS_WITHIN, cancel, || running().is_none_or(|app| app.isFinishedLaunching()));
        powerpoint.hidden = started && wait_for(HIDES_WITHIN, cancel, || running().is_none_or(|app| app.isHidden()));
        if !started || !powerpoint.runs() {
            powerpoint.quit(HURRIES_WITHIN);
            bail!("PowerPoint didn't start");
        }
        Ok(powerpoint)
    }

    /// The system may list it a moment longer than it runs, and the next file would take it for the operator's.
    fn runs(&self) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(self.pid, 0) == 0 || running().is_some_and(|app| app.processIdentifier() == self.pid) }
    }

    /// Started here, and since then not looked at by the operator, whose it would be then.
    fn unseen(&self) -> bool {
        self.ours && running().is_none_or(|app| !app.isActive() && (app.isHidden() || !self.hidden))
    }

    fn make(&self, deck: &Path, name: &OsString, pdf: &Path, cancel: &AtomicBool) -> Result<()> {
        allowed(cancel)?;
        let until = Instant::now() + LIMIT;
        let whose = if self.ours { "ours" } else { "theirs" };
        ask(READY, &[whose.into()], ANSWERS_WITHIN, cancel).map_err(|e| self.waits(e))?;
        ask(OPEN, &[deck.into(), name.clone()], OPENS_WITHIN, cancel).map_err(|e| self.waits(e))?;
        // Its sandbox lets it write only to a file that is there when it is asked to.
        File::create(pdf).with_context(|| format!("can't write {}", pdf.display()))?;
        ask(SAVE, &[pdf.into(), name.clone()], until.saturating_duration_since(Instant::now()), cancel)
    }

    /// Without an answer: the operator sees the question in their own PowerPoint, but not in the hidden one.
    fn waits(&self, e: anyhow::Error) -> anyhow::Error {
        let silent = e.chain().any(|cause| cause.downcast_ref::<Error>().is_some_and(|e| e.kind() == ErrorKind::TimedOut));
        match e.downcast_ref::<Refused>().map(|refused| refused.number) {
            Some(NOT_OPEN) => e.context(PowerPointNeeds::Look),
            Some(IN_A_SHOW) => Error::new(ErrorKind::ResourceBusy, "PowerPoint is showing slides").into(),
            _ if silent && self.unseen() => anyhow!(PowerPointNeeds::Look),
            _ if silent => Error::new(ErrorKind::ResourceBusy, "PowerPoint is open and doesn't answer").into(),
            _ => e,
        }
    }

    /// Closes the deck, and PowerPoint too if nobody else uses it.
    fn leave(self, name: &OsString, made: bool, cancel: &AtomicBool) {
        let within = if cancel.load(Ordering::Relaxed) || !made { HURRIES_WITHIN } else { CLOSES_WITHIN };
        let closed = ask(CLOSE, std::slice::from_ref(name), within, &AtomicBool::new(false));
        let others = closed.as_ref().err().and_then(|e| e.downcast_ref::<Refused>()).is_some_and(|refused| refused.number == OTHERS_OPEN);
        if let Err(e) = closed && !others {
            log::warn!("PowerPoint didn't close {}: {e:#}", name.display());
        }
        if !others {
            self.quit(within);
        }
    }

    fn quit(&self, within: Duration) {
        if !self.unseen() {
            return;
        }
        if let Some(app) = running() {
            app.terminate();
        }
        if !wait_for(within, &AtomicBool::new(false), || !self.runs()) && self.unseen() {
            log::warn!("PowerPoint didn't quit, so it was ended");
            // Told to end in a kinder way, it shows an error report.
            // SAFETY: the process started here, still there a moment ago.
            unsafe { libc::kill(self.pid, libc::SIGKILL) };
            wait_for(HURRIES_WITHIN, &AtomicBool::new(false), || !self.runs());
        }
    }
}

/// The system asks the operator the first time, and remembers the answer. PowerPoint must be running.
fn allowed(cancel: &AtomicBool) -> Result<()> {
    let (tx, answer) = mpsc::channel();
    // It returns only once the question is answered.
    std::thread::Builder::new().name("may-use-powerpoint".into()).spawn(move || _ = tx.send(permission()))?;
    loop {
        match answer.recv_timeout(POLL) {
            Ok(0) => return Ok(()),
            Ok(NOT_ALLOWED) => return Err(PowerPointNeeds::Permission.into()),
            Ok(status) => bail!("the system didn't say whether PowerPoint may be used ({status})"),
            Err(RecvTimeoutError::Disconnected) => bail!("the thread that asks for PowerPoint ended early"),
            Err(RecvTimeoutError::Timeout) if cancel.load(Ordering::Relaxed) => bail!("cancelled"),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Where the operator can change that answer.
pub fn open_permissions() {
    let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation";
    if let Err(e) = std::process::Command::new("/usr/bin/open").arg(pane).status() {
        log::error!("can't open System Settings: {e}");
    }
}

fn permission() -> i32 {
    use objc2_core_services::{AEDeterminePermissionToAutomateTarget, typeWildCard};
    let powerpoint = NSAppleEventDescriptor::descriptorWithBundleIdentifier(&NSString::from_str(ID));
    // SAFETY: the descriptor that `aeDesc` points into lives until the call returns.
    unsafe { AEDeterminePermissionToAutomateTarget(powerpoint.aeDesc(), typeWildCard, typeWildCard, true) }
}

/// A script that ended with an error.
#[derive(Debug)]
struct Refused {
    number: i32,
    said: String,
}

impl std::error::Error for Refused {}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PowerPoint answered {}: {}", self.number, self.said)
    }
}

impl Refused {
    /// From `0:12: execution error: What it says. (-1743)`, where only the number is the same in every language.
    fn new(said: &str) -> Refused {
        let said = said.trim();
        let number = said.strip_suffix(')').and_then(|said| said.rsplit_once('(')?.1.parse().ok());
        Refused { number: number.unwrap_or(0), said: said.into() }
    }
}

fn ask(script: &str, args: &[OsString], within: Duration, cancel: &AtomicBool) -> Result<()> {
    let args: Vec<_> = [OsString::from("-e"), script.into()].into_iter().chain(args.iter().cloned()).collect();
    let (status, said) = Job::start(Path::new("/usr/bin/osascript"), &args, Path::new("/"), &[])?.wait(Instant::now() + within, cancel)?;
    if status.success() {
        return Ok(());
    }
    let refused = Refused::new(&said);
    if refused.number == NOT_ALLOWED {
        return Err(PowerPointNeeds::Permission.into());
    }
    Err(refused.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(text: &str, within: Duration) -> Result<()> {
        ask(text, &["a \"name\" 한.pptx".into()], within, &AtomicBool::new(false))
    }

    #[test]
    fn a_script_tells_how_it_ended() {
        let second = Duration::from_secs(20);
        script("on run argv\nif item 1 of argv is not \"a \\\"name\\\" 한.pptx\" then error number 7\nend run", second).unwrap();
        let refused = script("error \"No (2)\" number 1002", second).unwrap_err();
        assert_eq!(refused.downcast_ref::<Refused>().unwrap().number, NOT_OPEN);
        let denied = script("error number -1743", second).unwrap_err();
        assert_eq!(denied.downcast_ref::<PowerPointNeeds>(), Some(&PowerPointNeeds::Permission));
        let late = script("delay 60", Duration::from_millis(300)).unwrap_err();
        assert_eq!(late.downcast_ref::<Error>().unwrap().kind(), ErrorKind::TimedOut);
    }

    #[test]
    fn the_number_is_read_in_any_language() {
        assert_eq!(Refused::new("0:9: error de ejecución: Se ha producido un error. (-1712)\n").number, -1712);
        assert_eq!(Refused::new("nothing").number, 0);
    }

    #[test]
    fn a_silent_powerpoint_is_the_operators_to_answer_when_they_see_it() {
        let theirs = PowerPoint { pid: 0, ours: false, hidden: false };
        let silent = || Error::from(ErrorKind::TimedOut).into();
        assert_eq!(theirs.waits(silent()).downcast_ref::<Error>().unwrap().kind(), ErrorKind::ResourceBusy);
        let refused = |number| anyhow::Error::from(Refused { number, said: String::new() });
        assert_eq!(theirs.waits(refused(IN_A_SHOW)).downcast_ref::<Error>().unwrap().kind(), ErrorKind::ResourceBusy);
        assert_eq!(theirs.waits(refused(NOT_OPEN)).downcast_ref::<PowerPointNeeds>(), Some(&PowerPointNeeds::Look));
        assert_eq!(theirs.waits(refused(5)).downcast_ref::<Refused>().unwrap().number, 5);
    }

    #[test]
    fn it_is_not_asked_for_other_files() {
        assert!(!find("odp") && !find("key"));
    }

    /// With PowerPoint installed, closed and allowed: `cargo test powerpoint_converts -- --ignored`, with a `.pptx` in
    /// `WORSHIP_BADI_DECK`.
    #[test]
    #[ignore]
    fn powerpoint_converts_a_real_deck_and_leaves() {
        let deck = std::env::var_os("WORSHIP_BADI_DECK").expect("no deck named in WORSHIP_BADI_DECK");
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let dir = home.join(format!("Library/Caches/wb-powerpoint Señor 한 {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (copy, pdf) = (dir.join("deck-1.pptx"), dir.join("made.pdf"));
        std::fs::copy(deck, &copy).unwrap();
        assert!(find("pptx") && running().is_none(), "PowerPoint is missing or open");
        let go = AtomicBool::new(false);
        let started = Instant::now();
        let made = convert(&copy, &pdf, &go);
        println!("made in {:?}", started.elapsed());
        let (gone, pages) = (running().is_none(), crate::media::probe(&pdf, crate::media::MediaKind::Pdf));
        let stop = AtomicBool::new(false);
        let (cancelled, took) = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(900));
                stop.store(true, Ordering::Relaxed);
            });
            let started = Instant::now();
            (convert(&copy, &dir.join("none.pdf"), &stop), started.elapsed())
        });
        let gone_too = running().is_none();
        std::fs::remove_dir_all(&dir).unwrap();
        made.unwrap();
        println!("{:?} pages, cancelled after {took:?}", pages.as_ref().map(|pages| pages.1));
        assert!(gone, "PowerPoint stays open");
        assert!(pages.unwrap().1 > 0);
        assert!(cancelled.is_err() && gone_too, "a cancel leaves PowerPoint open");
        assert!(took < Duration::from_millis(900) + Duration::from_secs(2), "{took:?}");
    }
}
