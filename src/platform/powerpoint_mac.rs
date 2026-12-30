//! PowerPoint for Mac, asked in AppleScript. Only one runs at a time, so it may be the operator's own, with work in it that
//! isn't saved: what this did not start or open, it leaves alone.
use super::PowerPointTrouble;
use super::job::Job;
use anyhow::{Context as _, Result, anyhow, bail};
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSAppleEventDescriptor, NSBundle, NSString, ns_string};
use std::cell::Cell;
use std::ffi::OsString;
use std::fs::File;
use std::io::{Error, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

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
/// How long the operator may take to answer the question that keeps the deck open in their PowerPoint.
const GIVES_UP_AFTER: Duration = Duration::from_secs(30 * 60);
/// The same as `CLOSES_WITHIN` after a cancel: quitting the app waits 2 s for all of it.
const HURRIES_WITHIN: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(20);

/// Ends with this instead of a number of AppleScript's own.
const IN_A_SHOW: i32 = 1001;
const NOT_OPEN: i32 = 1002;
const OTHERS_OPEN: i32 = 1003;
/// AppleScript's, for what the system's *Automation* settings don't allow.
const NOT_ALLOWED: i32 = -1743;
/// The system's: PowerPoint isn't running, or closes just then.
const GONE: [i32; 2] = [-600, -609];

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

/// PowerPoint does it once it is done with what it is at, even if the app has ended by then.
const CLOSE_NEXT: &str = r#"on run argv
  if application id "com.microsoft.Powerpoint" is not running then return
  ignoring application responses
    tell application id "com.microsoft.Powerpoint" to close presentation (item 1 of argv) saving no
  end ignoring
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
    let cancelled = || cancel.load(Ordering::Relaxed);
    let powerpoint = PowerPoint::take(&cancelled)?;
    let made = powerpoint.ready(&cancelled).and_then(|()| powerpoint.make(&deck, &name, &pdf, &cancelled));
    let made = made.map_err(|e| match cancelled() || powerpoint.runs() && !number_of(&e).is_some_and(|number| GONE.contains(&number)) {
        true => e,
        false => e.context(PowerPointTrouble::Gone),
    });
    powerpoint.leave(name, made.is_ok(), &cancelled);
    made
}

struct PowerPoint {
    pid: i32,
    /// Started here, and since then not looked at by the operator, whose it is from then on.
    ours: Cell<bool>,
    hidden: Cell<bool>,
    /// The deck was, or may have been.
    opened: Cell<bool>,
}

fn running() -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(ID)).firstObject()
}

/// The system leaves a program that runs off its list now and then, for an instant, so one that wasn't there may be the
/// operator's all the same.
fn is_new(app: &NSRunningApplication, since: SystemTime) -> bool {
    let since = since.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    app.launchDate().is_some_and(|started| started.timeIntervalSince1970() >= since)
}

/// Whether it was `there` in time.
fn wait_for(within: Duration, stop: &dyn Fn() -> bool, there: impl Fn() -> bool) -> bool {
    let until = Instant::now() + within;
    while !there() {
        if stop() || Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
    true
}

/// Goes on a little after a cancel, to leave things tidy.
fn hurried(cancelled: &dyn Fn() -> bool) -> impl Fn() -> bool {
    let since = Cell::new(None);
    move || {
        if since.get().is_none() && cancelled() {
            since.set(Some(Instant::now()));
        }
        since.get().is_some_and(|since| since.elapsed() >= HURRIES_WITHIN)
    }
}

fn is_late(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Error>().is_some_and(|e| e.kind() == ErrorKind::TimedOut)
}

fn number_of(e: &anyhow::Error) -> Option<i32> {
    e.downcast_ref::<Refused>().map(|refused| refused.number)
}

impl PowerPoint {
    fn new(pid: i32, ours: bool) -> PowerPoint {
        PowerPoint { pid, ours: Cell::new(ours), hidden: Cell::new(false), opened: Cell::new(false) }
    }

    /// The one that runs, or a new one.
    fn take(cancelled: &dyn Fn() -> bool) -> Result<PowerPoint> {
        if let Some(app) = running() {
            return Ok(PowerPoint::new(app.processIdentifier(), false));
        }
        let before = SystemTime::now();
        let args = ["-g", "-j", "-b", ID].map(OsString::from);
        // Not stopped by a cancel, here and just below: what it starts would be left behind.
        let opened = Job::start(Path::new("/usr/bin/open"), &args, Path::new("/"), &[])?.wait_unless(Instant::now() + ANSWERS_WITHIN, &|| false);
        wait_for(HIDES_WITHIN, &|| false, || running().is_some());
        let Some(app) = running() else {
            let said = opened.map_or_else(|e| e.to_string(), |(_, said)| said.trim().to_owned());
            return Err(anyhow!("open said: {said}").context(PowerPointTrouble::Gone));
        };
        let powerpoint = PowerPoint::new(app.processIdentifier(), is_new(&app, before));
        // Asked for something earlier, it comes to the front.
        let started = wait_for(STARTS_WITHIN, cancelled, || {
            powerpoint.look();
            powerpoint.app().is_some_and(|app| app.isFinishedLaunching()) || !powerpoint.runs()
        });
        if started && !wait_for(HIDES_WITHIN, cancelled, || !powerpoint.is_unseen() || powerpoint.hidden.get()) && !cancelled() {
            _ = powerpoint.app().is_some_and(|app| app.hide());
        }
        if !started || !powerpoint.runs() {
            powerpoint.quit(HURRIES_WITHIN, cancelled);
            return Err(PowerPointTrouble::Gone.into());
        }
        Ok(powerpoint)
    }

    fn app(&self) -> Option<Retained<NSRunningApplication>> {
        running().filter(|app| app.processIdentifier() == self.pid)
    }

    /// The system may list it a moment longer than it runs, and the next file would take it for the operator's.
    fn runs(&self) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(self.pid, 0) == 0 || self.app().is_some() }
    }

    /// Called all the time, as the operator may use it and hide it again.
    fn look(&self) {
        if let Some(app) = self.app() {
            self.saw(app.isActive(), app.isHidden());
        }
    }

    fn saw(&self, active: bool, hidden: bool) {
        if active || self.hidden.get() && !hidden {
            self.ours.set(false);
        }
        self.hidden.set(self.hidden.get() || hidden);
    }

    fn is_unseen(&self) -> bool {
        self.look();
        self.ours.get()
    }

    fn ask(&self, script: &str, args: &[OsString], within: Duration, stop: &dyn Fn() -> bool) -> Result<()> {
        ask(script, args, within, &|| {
            self.look();
            stop()
        })
    }

    /// Allowed, done with starting, and neither asking something nor showing slides.
    fn ready(&self, cancelled: &dyn Fn() -> bool) -> Result<()> {
        self.allowed(cancelled)?;
        let (whose, within) = if self.is_unseen() { ("ours", STARTS_WITHIN) } else { ("theirs", ANSWERS_WITHIN) };
        self.ask(READY, &[whose.into()], within, cancelled).map_err(|e| self.waits(e))
    }

    fn make(&self, deck: &Path, name: &OsString, pdf: &Path, cancelled: &dyn Fn() -> bool) -> Result<()> {
        let until = Instant::now() + LIMIT;
        self.opened.set(true);
        self.ask(OPEN, &[deck.into(), name.clone()], OPENS_WITHIN, cancelled).map_err(|e| self.waits(e))?;
        // Its sandbox lets it write only to a file that is there when it is asked to.
        File::create(pdf).with_context(|| format!("can't write {}", pdf.display()))?;
        self.ask(SAVE, &[pdf.into(), name.clone()], until.saturating_duration_since(Instant::now()), cancelled)?;
        // It answers that all went well, too, when it stops at a part it can't draw.
        if !pdf.metadata().is_ok_and(|made| made.len() > 0) {
            bail!("PowerPoint wrote no PDF");
        }
        Ok(())
    }

    /// Without an answer: the operator sees the question in their own PowerPoint, but not in the hidden one.
    fn waits(&self, e: anyhow::Error) -> anyhow::Error {
        match number_of(&e) {
            Some(NOT_OPEN) => e.context(PowerPointTrouble::DidntOpen),
            Some(IN_A_SHOW) => Error::new(ErrorKind::ResourceBusy, "PowerPoint is showing slides").into(),
            _ if is_late(&e) && self.is_unseen() => e.context(PowerPointTrouble::DidntOpen),
            _ if is_late(&e) => Error::new(ErrorKind::ResourceBusy, "PowerPoint is open and doesn't answer").into(),
            _ => e,
        }
    }

    /// Closes the deck, and PowerPoint too if nobody else uses it.
    fn leave(self, name: OsString, made: bool, cancelled: &dyn Fn() -> bool) {
        let within = if !made && self.is_unseen() { HURRIES_WITHIN } else { CLOSES_WITHIN };
        if self.opened.get() && self.runs() {
            let closed = self.ask(CLOSE, std::slice::from_ref(&name), within, &hurried(cancelled));
            match closed.as_ref().err().map(number_of) {
                None => {}
                Some(Some(OTHERS_OPEN)) => return,
                _ if !self.is_unseen() => {
                    _ = self.ask(CLOSE_NEXT, std::slice::from_ref(&name), HURRIES_WITHIN, &|| false);
                    return self.close_later(name);
                }
                _ => {}
            }
        }
        self.quit(within, cancelled);
    }

    /// In the operator's own PowerPoint, which asks them something: once it answers again.
    fn close_later(self, name: OsString) {
        let closes = move || {
            let until = Instant::now() + GIVES_UP_AFTER;
            while self.runs() && Instant::now() < until {
                match ask(CLOSE, std::slice::from_ref(&name), LIMIT, &|| false) {
                    Err(e) if number_of(&e) != Some(OTHERS_OPEN) => log::warn!("{} is still open in PowerPoint: {e:#}", name.display()),
                    _ => return,
                }
                std::thread::sleep(ANSWERS_WITHIN);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("close-in-powerpoint".into()).spawn(closes) {
            log::error!("can't wait for PowerPoint: {e}");
        }
    }

    fn quit(&self, within: Duration, cancelled: &dyn Fn() -> bool) {
        if !self.is_unseen() {
            return;
        }
        if let Some(app) = self.app() {
            app.terminate();
        }
        if !wait_for(within, &hurried(cancelled), || !self.runs() || !self.is_unseen()) && self.is_unseen() {
            log::warn!("PowerPoint didn't quit, so it was ended");
            // Told to end in a kinder way, it shows an error report.
            // SAFETY: the process started here, still there a moment ago.
            unsafe { libc::kill(self.pid, libc::SIGKILL) };
            wait_for(HURRIES_WITHIN, &|| false, || !self.runs());
        }
    }

    /// The system asks the operator the first time, and remembers the answer. PowerPoint must be running.
    fn allowed(&self, cancelled: &dyn Fn() -> bool) -> Result<()> {
        let (tx, answer) = mpsc::channel();
        // It returns only once the question is answered.
        std::thread::Builder::new().name("may-use-powerpoint".into()).spawn(move || _ = tx.send(permission()))?;
        loop {
            match answer.recv_timeout(POLL) {
                Ok(0) => return Ok(()),
                Ok(NOT_ALLOWED) => return Err(PowerPointTrouble::NotAllowed.into()),
                Ok(number) => return Err(Refused { number, said: "it can't be told whether PowerPoint may be used".into() }.into()),
                Err(RecvTimeoutError::Disconnected) => bail!("the thread that asks for PowerPoint ended early"),
                Err(RecvTimeoutError::Timeout) if cancelled() => bail!("cancelled"),
                Err(RecvTimeoutError::Timeout) => self.look(),
            }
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

fn ask(script: &str, args: &[OsString], within: Duration, stop: &dyn Fn() -> bool) -> Result<()> {
    let args: Vec<_> = [OsString::from("-e"), script.into()].into_iter().chain(args.iter().cloned()).collect();
    let (status, said) = Job::start(Path::new("/usr/bin/osascript"), &args, Path::new("/"), &[])?.wait_unless(Instant::now() + within, stop)?;
    if status.success() {
        return Ok(());
    }
    let refused = Refused::new(&said);
    if refused.number == NOT_ALLOWED {
        return Err(PowerPointTrouble::NotAllowed.into());
    }
    Err(refused.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(text: &str, within: Duration) -> Result<()> {
        ask(text, &["a \"name\" 한.pptx".into()], within, &|| false)
    }

    #[test]
    fn a_script_tells_how_it_ended() {
        let second = Duration::from_secs(20);
        script("on run argv\nif item 1 of argv is not \"a \\\"name\\\" 한.pptx\" then error number 7\nend run", second).unwrap();
        let refused = script("error \"No (2)\" number 1002", second).unwrap_err();
        assert_eq!(refused.downcast_ref::<Refused>().unwrap().number, NOT_OPEN);
        let denied = script("error number -1743", second).unwrap_err();
        assert_eq!(denied.downcast_ref::<PowerPointTrouble>(), Some(&PowerPointTrouble::NotAllowed));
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
        let theirs = PowerPoint::new(i32::MAX, false);
        let silent = || Error::from(ErrorKind::TimedOut).into();
        assert_eq!(theirs.waits(silent()).downcast_ref::<Error>().unwrap().kind(), ErrorKind::ResourceBusy);
        let refused = |number| anyhow::Error::from(Refused { number, said: String::new() });
        assert_eq!(theirs.waits(refused(IN_A_SHOW)).downcast_ref::<Error>().unwrap().kind(), ErrorKind::ResourceBusy);
        assert_eq!(theirs.waits(refused(NOT_OPEN)).downcast_ref::<PowerPointTrouble>(), Some(&PowerPointTrouble::DidntOpen));
        assert_eq!(theirs.waits(refused(5)).downcast_ref::<Refused>().unwrap().number, 5);
    }

    #[test]
    fn once_the_operator_used_it_it_is_theirs() {
        let starting = PowerPoint::new(i32::MAX, true);
        starting.saw(false, false);
        starting.saw(false, true);
        assert!(starting.ours.get() && starting.hidden.get());
        for (active, hidden) in [(true, false), (true, true), (false, false)] {
            let powerpoint = PowerPoint::new(i32::MAX, true);
            powerpoint.saw(false, true);
            powerpoint.saw(active, hidden);
            // Hidden by them.
            powerpoint.saw(false, true);
            assert!(!powerpoint.ours.get(), "{active} {hidden}");
        }
    }

    #[test]
    fn one_that_ran_before_is_not_ours() {
        let finder = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.apple.finder")).firstObject();
        let Some(finder) = finder else { return };
        assert!(!is_new(&finder, SystemTime::now()));
    }

    #[test]
    fn a_cancel_still_leaves_a_moment_to_tidy() {
        let cancelled = Cell::new(false);
        let asked = || cancelled.get();
        let stop = hurried(&asked);
        assert!(!stop());
        cancelled.set(true);
        assert!(!stop());
        std::thread::sleep(HURRIES_WITHIN);
        assert!(stop());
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
        // While it starts, while it hides, and at work.
        let cancels = [100, 300, 900].map(|after| {
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(after));
                    stop.store(true, Ordering::Relaxed);
                });
                let started = Instant::now();
                let made = convert(&copy, &dir.join("none.pdf"), &stop);
                (after, made.is_err(), started.elapsed().saturating_sub(Duration::from_millis(after)), running().is_none())
            })
        });
        std::fs::remove_dir_all(&dir).unwrap();
        made.unwrap();
        println!("{:?} pages, cancelled: {cancels:?}", pages.as_ref().map(|pages| pages.1));
        assert!(gone, "PowerPoint stays open");
        assert!(pages.unwrap().1 > 0);
        assert!(cancels.iter().all(|(_, failed, took, gone)| *failed && *gone && *took < Duration::from_secs(2)));
    }
}
