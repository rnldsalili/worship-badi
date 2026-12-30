//! PowerPoint, through its automation objects. Only one runs at a time, so it may be the operator's own, with work in it
//! that isn't saved: what this did not start or open, it leaves alone.
use super::job::Leash;
use anyhow::{Context as _, Result, anyhow, bail};
use std::io::ErrorKind;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, DISP_E_EXCEPTION, HANDLE, HWND, LPARAM, RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER, WAIT_TIMEOUT,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, DISPATCH_FLAGS,
    DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, WaitForSingleObject,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, BSTR, GUID, HSTRING, PCWSTR, w};

const LIMIT: Duration = Duration::from_secs(120);
/// A PowerPoint that is open already answers nobody while a dialog of its own waits.
const ANSWERS_WITHIN: Duration = Duration::from_secs(15);
/// After a cancel, for the call going on, and again once its PowerPoint was ended. Quitting the app waits 2 s for all of it.
const GRACE: Duration = Duration::from_millis(400);
/// For the deck to be closed and the settings put back, once the PDF is made: the rest goes on without the caller.
const TIDIES_WITHIN: Duration = Duration::from_secs(1);
/// The app is quitting. Another launch waits for this one to end.
const QUITS_WITHIN: Duration = Duration::from_secs(5);
/// For PowerPoint to end by itself.
const LEAVES_WITHIN: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);

const MSO_TRUE: i32 = -1;
const MSO_FALSE: i32 = 0;
const SECURITY_FORCE_DISABLE: i32 = 3;
const ALERTS_NONE: i32 = 1;
const SAVE_AS_PDF: i32 = 32;

/// Whether PowerPoint is there and takes `ext`. Starts nothing.
pub fn find(ext: &str) -> bool {
    ["pptx", "ppsx", "ppt", "pps"].contains(&ext) && class().is_ok_and(|class| server_of(&class).is_some_and(|file| file.is_file()))
}

fn class() -> windows::core::Result<GUID> {
    // SAFETY: it reads the text alone.
    unsafe { CLSIDFromProgID(w!("PowerPoint.Application")) }
}

fn server_of(class: &GUID) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegGetValueW};
    let key = HSTRING::from(format!("CLSID\\{{{class:?}}}\\LocalServer32"));
    [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY].into_iter().find_map(|view| {
        let mut line = [0u16; 1024];
        let mut bytes = size_of_val(&line) as u32;
        // SAFETY: it writes at most `bytes` bytes into `line`, and ends the text with a NUL. Text with variables comes filled in.
        let read = unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &key, None, RRF_RT_REG_SZ | view, None, Some(line.as_mut_ptr().cast()), Some(&mut bytes)) };
        read.is_ok().then(|| program_in(String::from_utf16_lossy(&line).trim_end_matches('\0')))?
    })
}

/// The program of a command line, which may have spaces without quotes: `C:\Program Files\…\POWERPNT.EXE /AUTOMATION`.
fn program_in(line: &str) -> Option<PathBuf> {
    let line = line.trim();
    let program = match line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => &line[..line.to_ascii_lowercase().find(".exe")? + 4],
    };
    Some(program.into())
}

pub fn convert(deck: &Path, pdf: &Path, cancel: &AtomicBool) -> Result<()> {
    convert_within(deck, pdf, cancel, LIMIT)
}

/// Since when a PowerPoint that was open already has left the run whose turn it is without an answer.
static SILENT: Mutex<Option<Instant>> = Mutex::new(None);

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The run whose turn it is.
static AT_WORK: Mutex<Option<Arc<Run>>> = Mutex::new(None);

/// Held until PowerPoint has gone: one that is closing can't be joined.
struct Turn(#[expect(dead_code, reason = "held")] MutexGuard<'static, ()>);

impl Turn {
    fn take(run: &Arc<Run>) -> Turn {
        static ONE: Mutex<()> = Mutex::new(());
        let turn = Turn(locked(&ONE));
        *locked(&AT_WORK) = Some(run.clone());
        turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *locked(&AT_WORK) = None;
        *locked(&SILENT) = None;
    }
}

fn convert_within(deck: &Path, pdf: &Path, cancel: &AtomicBool, limit: Duration) -> Result<()> {
    let (deck, pdf) = (super::whole_path(deck)?, super::whole_path(pdf)?);
    let started = Instant::now();
    let run = Arc::new(Run {
        before: OnceLock::new(),
        given_up: AtomicBool::new(false),
        warned: AtomicBool::new(false),
        whose: Mutex::new(Whose::Unknown),
    });
    let (tx, told) = mpsc::channel();
    let its = run.clone();
    // A call that never returns holds this thread, not the caller. It then cleans up whenever PowerPoint answers.
    std::thread::Builder::new().name("powerpoint".into()).spawn(move || {
        let _turn = Turn::take(&its);
        if !its.given_up.load(Ordering::Relaxed) {
            if let Err(e) = its.begin().and_then(|()| drive(&its, &deck, &pdf, &tx)) {
                _ = tx.send(Err(e));
            }
            drop(tx);
            its.see_it_off();
        }
    })?;
    let why = loop {
        match told.recv_timeout(POLL) {
            Ok(made) => {
                _ = told.recv_timeout(TIDIES_WITHIN);
                return made;
            }
            Err(RecvTimeoutError::Disconnected) => bail!("the thread for PowerPoint ended early"),
            Err(RecvTimeoutError::Timeout) => run.look(),
        }
        if cancel.load(Ordering::Relaxed) {
            break anyhow!("cancelled");
        }
        // Also that of the run before, whose turn it still is while a dialog holds it up.
        let silent = locked(&SILENT).map(|since| since.elapsed());
        if let Some(late) = late(started.elapsed(), limit, silent) {
            break late.into();
        }
    };
    run.given_up.store(true, Ordering::Relaxed);
    if !over(&told, GRACE) && run.end() {
        over(&told, GRACE);
    }
    Err(why)
}

/// Whether PowerPoint is left as it was found, or on its way out, `within` this time.
fn over(told: &Receiver<Result<()>>, within: Duration) -> bool {
    let until = Instant::now() + within;
    loop {
        match told.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(_) => {}
            Err(e) => return e == RecvTimeoutError::Disconnected,
        }
    }
}

/// Before the process ends: only this one can close the deck it opened in the operator's PowerPoint and put the settings
/// back. One of this app's own ends with it.
pub fn finish() {
    finish_within(QUITS_WITHIN);
}

fn finish_within(limit: Duration) {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        // The lock is let go of at once: the run needs it to end.
        let run = locked(&AT_WORK).clone();
        let Some(run) = run.filter(|run| matches!(*run.whose(), Whose::Theirs)) else { return };
        run.given_up.store(true, Ordering::Relaxed);
        std::thread::sleep(POLL);
    }
}

fn late(waited: Duration, limit: Duration, silent: Option<Duration>) -> Option<std::io::Error> {
    use std::io::Error;
    match waited {
        _ if waited >= limit => Some(Error::new(ErrorKind::TimedOut, "PowerPoint took too long")),
        _ if silent >= Some(ANSWERS_WITHIN) => Some(Error::new(ErrorKind::ResourceBusy, "PowerPoint is open and doesn't answer")),
        _ => None,
    }
}

struct Run {
    /// Those running before, once it is this run's turn.
    before: OnceLock<Vec<u32>>,
    given_up: AtomicBool,
    warned: AtomicBool,
    whose: Mutex<Whose>,
}

enum Whose {
    Unknown,
    /// Started by this run, and used by nobody else.
    Ours(Process),
    Theirs,
}

impl Run {
    fn whose(&self) -> MutexGuard<'_, Whose> {
        locked(&self.whose)
    }

    fn begin(&self) -> Result<()> {
        let before: Vec<u32> = running()?.into_iter().map(|(pid, _)| pid).collect();
        if !before.is_empty() {
            *locked(&SILENT) = Some(Instant::now());
        }
        _ = self.before.set(before);
        Ok(())
    }

    /// Finds the PowerPoint this run started, and lets go of it once the operator opens something in it.
    fn look(&self) {
        let Some(before) = self.before.get() else { return };
        let mut whose = self.whose();
        if let Whose::Unknown = *whose
            && let Ok(running) = running()
            && let Some((pid, _)) = running.into_iter().find(|(pid, by_com)| *by_com && !before.contains(pid))
        {
            match Process::hold(pid) {
                Ok(process) => *whose = Whose::Ours(process),
                Err(e) if !self.warned.swap(true, Ordering::Relaxed) => log::warn!("can't hold on to PowerPoint: {e:#}"),
                Err(_) => {}
            }
        }
        if let Whose::Ours(process) = &*whose
            && in_use(process.pid)
        {
            Self::leave(&mut whose);
        }
    }

    fn leave(whose: &mut Whose) {
        if let Whose::Ours(process) = std::mem::replace(whose, Whose::Theirs) {
            process.let_go();
        }
    }

    fn connected(&self) {
        self.look();
        let mut whose = self.whose();
        if let Whose::Unknown = *whose {
            *whose = Whose::Theirs;
        }
    }

    fn goes_on(&self) -> Result<()> {
        if self.given_up.load(Ordering::Relaxed) { bail!("cancelled") } else { Ok(()) }
    }

    /// Puts something back, however long a dialog in the operator's PowerPoint refuses it.
    fn tidy(&self, ask: impl Fn() -> Result<()>) -> Result<()> {
        loop {
            match ask() {
                Err(e) if crate::deck::is_io(&e, ErrorKind::ResourceBusy) && !self.ours() => {}
                done => return done,
            }
        }
    }

    fn ours(&self) -> bool {
        self.look();
        matches!(*self.whose(), Whose::Ours(_))
    }

    /// Ends the PowerPoint this run started. COM may start another for the call that waits, so it looks again after this.
    fn end(&self) -> bool {
        self.look();
        let mut whose = self.whose();
        if !matches!(*whose, Whose::Ours(_)) {
            return false;
        }
        if let Whose::Ours(Process { handle, leash, .. }) = std::mem::replace(&mut *whose, Whose::Unknown) {
            drop(leash);
            // Else it would be found once more. SAFETY: the handle is open.
            unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), GRACE.as_millis() as u32) };
        }
        true
    }

    fn see_it_off(&self) {
        let until = Instant::now() + LEAVES_WITHIN;
        while self.ours() && matches!(&*self.whose(), Whose::Ours(process) if process.runs()) && Instant::now() < until {
            std::thread::sleep(POLL);
        }
        *self.whose() = Whose::Theirs;
    }
}

/// Dropped, it ends, and so it does when the app ends, however it ends.
struct Process {
    pid: u32,
    handle: OwnedHandle,
    leash: Leash,
}

impl Process {
    fn hold(pid: u32) -> Result<Process> {
        // SAFETY: the new handle has no other owner.
        let handle = unsafe {
            OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_SET_QUOTA, false, pid)?.0)
        };
        let leash = Leash::new()?;
        leash.hold(&handle)?;
        Ok(Process { pid, handle, leash })
    }

    fn runs(&self) -> bool {
        // SAFETY: the handle is open as long as `self`.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
    }

    fn let_go(self) {
        if let Err(e) = self.leash.let_go() {
            // Closed, it would end PowerPoint.
            log::error!("PowerPoint can't be let go of: {e:#}");
            std::mem::forget(self);
        }
    }
}

/// Each PowerPoint, and whether COM started it.
fn running() -> Result<Vec<(u32, bool)>> {
    let mut all = vec![];
    // SAFETY: `entry` says its size, as the calls want; the snapshot is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more.is_ok() {
            let name = String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').to_ascii_lowercase();
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, name.split('\0').next().unwrap_or_default().to_owned()));
            more = Process32NextW(snapshot, &mut entry);
        }
        _ = CloseHandle(snapshot);
    }
    let by_com = |parent: u32| all.iter().any(|(pid, _, name)| *pid == parent && name == "svchost.exe");
    Ok(all.iter().filter(|(_, _, name)| name == "powerpnt.exe").map(|(pid, parent, _)| (*pid, by_com(*parent))).collect())
}

/// Whether a PowerPoint window or a slide show is up. The dialogs of a hidden one don't count.
fn in_use(pid: u32) -> bool {
    struct Seen(u32, bool);
    unsafe extern "system" fn see(window: HWND, seen: LPARAM) -> BOOL {
        // SAFETY: `seen` is the caller's, which waits; the buffer goes with its length.
        unsafe {
            let seen = &mut *(seen.0 as *mut Seen);
            let (mut pid, mut class) = (0, [0u16; 32]);
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == seen.0 && IsWindowVisible(window).as_bool() {
                let length = GetClassNameW(window, &mut class).max(0) as usize;
                seen.1 |= ["PPTFrameClass", "screenClass"].contains(&String::from_utf16_lossy(&class[..length]).as_str());
            }
            (!seen.1).into()
        }
    }
    let mut seen = Seen(pid, false);
    // It fails when `see` stops it. SAFETY: `see` runs only during the call, while `seen` lives.
    _ = unsafe { EnumWindows(Some(see), LPARAM(&raw mut seen as isize)) };
    seen.1
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Apartment> {
        // SAFETY: a thread of its own, left once by `drop`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Apartment)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: entered on this thread, whose objects are gone.
        unsafe { CoUninitialize() };
    }
}

/// Tells what was made, and once more when it is tidied up. Its error is one `told` hasn't been told.
fn drive(run: &Run, deck: &Path, pdf: &Path, told: &Sender<Result<()>>) -> Result<()> {
    let _apartment = Apartment::enter()?;
    let class = class()?;
    // SAFETY: the apartment is entered and outlives the object.
    let start = || unsafe { CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER) }.map_err(|e| (e, String::new()));
    let app = Object(patiently("its start", ANSWERS_WITHIN, start)?);
    run.connected();
    let made = run.goes_on().and_then(|()| save(run, &app, deck, pdf, told)).inspect(|()| _ = told.send(Ok(())));
    if run.ours() {
        let decks = app.object("Presentations").and_then(|decks| decks.number("Count"));
        match decks {
            Ok(0) => _ = app.call("Quit", vec![]).inspect_err(|e| log::warn!("{e:#}")),
            Ok(_) => Run::leave(&mut run.whose()),
            // It has gone, or is ended soon.
            Err(e) => log::warn!("{e:#}"),
        }
    }
    made
}

fn save(run: &Run, app: &Object, deck: &Path, pdf: &Path, told: &Sender<Result<()>>) -> Result<()> {
    let decks = app.object("Presentations")?;
    if decks.number("Count")? > 0 {
        Run::leave(&mut run.whose());
    }
    let _alerts = Setting::new(run, app, "DisplayAlerts", ALERTS_NONE)?;
    let open = {
        let _macros = Setting::new(run, app, "AutomationSecurity", SECURITY_FORCE_DISABLE)?;
        // With a password, right or wrong, a locked file fails instead of asking for one.
        let name = format!("{}::none::", deck.display());
        decks.call("Open", vec![name.as_str().into(), MSO_TRUE.into(), MSO_FALSE.into(), MSO_FALSE.into()])?
    };
    let open = Object(IDispatch::try_from(&open).context("PowerPoint opened nothing")?);
    let made = run.goes_on().and_then(|()| {
        // Saving none asks for others in a dialog.
        if open.object("Slides")?.number("Count")? == 0 {
            bail!("it has no slides");
        }
        let pdf = pdf.to_str().context("the PDF's path isn't text")?;
        open.call("SaveAs", vec![pdf.into(), SAVE_AS_PDF.into()]).map(|_| ())
    });
    _ = told.send(made);
    // Not allowed for one locked against changes, which closes without a question anyway.
    _ = run.tidy(|| open.set("Saved", MSO_TRUE));
    if let Err(e) = run.tidy(|| open.call("Close", vec![]).map(|_| ())) {
        log::warn!("{e:#}");
    }
    Ok(())
}

/// One that all of PowerPoint shares, put back when dropped.
struct Setting<'a> {
    run: &'a Run,
    app: &'a Object,
    name: &'static str,
    was: i32,
}

impl Setting<'_> {
    fn new<'a>(run: &'a Run, app: &'a Object, name: &'static str, value: i32) -> Result<Setting<'a>> {
        let was = app.number(name)?;
        app.set(name, value)?;
        Ok(Setting { run, app, name, was })
    }
}

impl Drop for Setting<'_> {
    fn drop(&mut self) {
        if let Err(e) = self.run.tidy(|| self.app.set(self.name, self.was)) {
            log::warn!("{e:#}");
        }
    }
}

/// Asks again while PowerPoint is busy with a dialog of the operator's. An error comes with PowerPoint's own words, if it
/// had any.
fn patiently<T>(name: &str, within: Duration, mut ask: impl FnMut() -> Result<T, (windows::core::Error, String)>) -> Result<T> {
    let until = Instant::now() + within;
    loop {
        match ask() {
            Err((e, _)) if [RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER].contains(&e.code()) => {
                locked(&SILENT).get_or_insert_with(Instant::now);
                if Instant::now() >= until {
                    return Err(std::io::Error::new(ErrorKind::ResourceBusy, format!("PowerPoint is busy at {name}")).into());
                }
                std::thread::sleep(POLL);
            }
            answer => {
                *locked(&SILENT) = None;
                return answer.map_err(|(e, said)| match said.is_empty() {
                    true => anyhow::Error::new(e).context(format!("PowerPoint failed at {name}")),
                    false => anyhow!("PowerPoint failed at {name}: {said} ({:#010x})", e.code().0),
                });
            }
        }
    }
}

struct Object(IDispatch);

impl Object {
    fn object(&self, name: &str) -> Result<Object> {
        let value = self.invoke(name, DISPATCH_PROPERTYGET, vec![])?;
        Ok(Object(IDispatch::try_from(&value).with_context(|| format!("PowerPoint has no {name}"))?))
    }

    fn number(&self, name: &str) -> Result<i32> {
        let value = self.invoke(name, DISPATCH_PROPERTYGET, vec![])?;
        i32::try_from(&value).with_context(|| format!("PowerPoint's {name} isn't a number"))
    }

    fn set(&self, name: &str, value: i32) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, vec![value.into()]).map(|_| ())
    }

    fn call(&self, name: &str, args: Vec<VARIANT>) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_METHOD, args)
    }

    fn invoke(&self, name: &str, kind: DISPATCH_FLAGS, mut args: Vec<VARIANT>) -> Result<VARIANT> {
        args.reverse();
        patiently(name, ANSWERS_WITHIN, || self.invoke_once(name, kind, &mut args))
    }

    /// `args`: the last one first.
    fn invoke_once(&self, name: &str, kind: DISPATCH_FLAGS, args: &mut [VARIANT]) -> Result<VARIANT, (windows::core::Error, String)> {
        const USER_DEFAULT: u32 = 0x400;
        let wide = HSTRING::from(name);
        let (mut id, mut value, mut problem) = (0, VARIANT::default(), EXCEPINFO::default());
        let mut puts = DISPID_PROPERTYPUT;
        let mut params = DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
        if kind == DISPATCH_PROPERTYPUT {
            (params.rgdispidNamedArgs, params.cNamedArgs) = (&mut puts, 1);
        }
        // SAFETY: every pointer is to a local or to `args`, which outlive the calls, with its length.
        let done = unsafe {
            self.0.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, USER_DEFAULT, &mut id).and_then(|()| {
                self.0.Invoke(id, &GUID::zeroed(), USER_DEFAULT, kind, &params, Some(&mut value), Some(&mut problem), None)
            })
        };
        // The texts are the caller's to free.
        let [said, _, _] = [&mut problem.bstrDescription, &mut problem.bstrSource, &mut problem.bstrHelpFile]
            .map(|text| -> BSTR { std::mem::take(&mut **text) });
        done.map(|()| value).map_err(|e| match e.code() {
            DISP_E_EXCEPTION if problem.scode != 0 => (windows::core::HRESULT(problem.scode).into(), said.to_string()),
            _ => (e, said.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{LRESULT, WPARAM};

    #[test]
    fn the_program_is_found_in_its_command_line() {
        let program = |line: &str| program_in(line).map(|file| file.to_string_lossy().into_owned());
        let office = r"C:\Program Files\Microsoft Office\Root\Office16\POWERPNT.EXE";
        assert_eq!(program(&format!("{office} /AUTOMATION")).as_deref(), Some(office));
        assert_eq!(program(&format!("\"{office}\" /AUTOMATION")).as_deref(), Some(office));
        assert_eq!(program(office).as_deref(), Some(office));
        assert_eq!((program(""), program("rundll32 office.dll")), (None, None));
    }

    #[test]
    fn it_is_not_asked_for_other_files() {
        assert!(["odp", "pptm", "pdf", ""].iter().all(|ext| !find(ext)));
    }

    #[test]
    fn one_that_is_open_and_silent_is_told_apart_from_a_slow_one() {
        use ErrorKind::{ResourceBusy, TimedOut};
        let kind = |waited, silent| late(waited, LIMIT, silent).map(|e| e.kind());
        let nearly = Duration::from_secs(14);
        assert_eq!((kind(nearly, Some(ANSWERS_WITHIN)), kind(ANSWERS_WITHIN, Some(nearly))), (Some(ResourceBusy), None));
        assert_eq!((kind(LIMIT - POLL, None), kind(LIMIT, None), kind(LIMIT, Some(LIMIT))), (None, Some(TimedOut), Some(TimedOut)));
    }

    #[test]
    fn waiting_for_the_run_before_is_no_silence_unless_that_one_is_held_up() {
        use ErrorKind::{ResourceBusy, TimedOut};
        let turn = Turn::take(&a_run(Whose::Unknown));
        let convert = || {
            let started = Instant::now();
            let e = convert_within(Path::new("no.pptx"), Path::new("no.pdf"), &AtomicBool::new(false), Duration::from_secs(1)).unwrap_err();
            (e.downcast::<std::io::Error>().unwrap().kind(), started.elapsed() < Duration::from_millis(900))
        };
        assert_eq!(convert(), (TimedOut, false));
        *locked(&SILENT) = Instant::now().checked_sub(ANSWERS_WITHIN);
        assert_eq!(convert(), (ResourceBusy, true));
        drop(turn);
        assert_eq!(*locked(&SILENT), None);
    }

    #[test]
    fn a_busy_powerpoint_is_asked_again_and_told_as_busy() {
        let turn = Turn::take(&a_run(Whose::Unknown));
        let asked = |refusals: usize, then: windows::core::HRESULT| {
            let mut times = 0;
            let answer = patiently("Close", POLL * 4, || {
                times += 1;
                let code = if times <= refusals { RPC_E_CALL_REJECTED } else { then };
                code.ok().map(|()| times).map_err(|e| (e, String::new()))
            });
            (answer, locked(&SILENT).is_some())
        };
        assert!(matches!(asked(2, windows::core::HRESULT(0)), (Ok(3), false)));
        let (never, silent) = asked(usize::MAX, DISP_E_EXCEPTION);
        assert!(crate::deck::is_io(&never.unwrap_err(), ErrorKind::ResourceBusy) && silent);
        let (gone, silent) = asked(1, DISP_E_EXCEPTION);
        assert!(!crate::deck::is_io(&gone.unwrap_err(), ErrorKind::ResourceBusy) && !silent);
        drop(turn);
    }

    #[test]
    fn what_was_changed_is_put_back_however_long_it_takes() {
        let tried = std::cell::Cell::new(0);
        let ask = |last: Option<ErrorKind>| {
            tried.set(0);
            a_run(Whose::Theirs).tidy(|| {
                tried.set(tried.get() + 1);
                let kind = if tried.get() < 5 { Some(ErrorKind::ResourceBusy) } else { last };
                kind.map_or(Ok(()), |kind| Err(std::io::Error::from(kind).into()))
            })
        };
        assert!(ask(None).is_ok() && tried.get() == 5);
        assert!(ask(Some(ErrorKind::NotConnected)).is_err() && tried.get() == 5);
    }

    fn a_run(whose: Whose) -> Arc<Run> {
        let no = || AtomicBool::new(false);
        Arc::new(Run { before: OnceLock::new(), given_up: no(), warned: no(), whose: Mutex::new(whose) })
    }

    #[test]
    fn quitting_waits_only_for_work_in_the_operators_powerpoint() {
        let waited = || {
            let started = Instant::now();
            finish_within(POLL * 10);
            started.elapsed()
        };
        let turn = Turn::take(&a_run(Whose::Unknown));
        assert!(waited() < POLL * 5);
        drop(turn);
        let run = a_run(Whose::Theirs);
        let turn = Turn::take(&run);
        assert!(waited() >= POLL * 10 && run.given_up.load(Ordering::Relaxed));
        std::thread::scope(|scope| {
            let waits = scope.spawn(waited);
            std::thread::sleep(POLL);
            drop(turn);
            assert!(waits.join().unwrap() < POLL * 10);
        });
    }

    #[test]
    fn a_process_ends_with_its_hold_unless_let_go() {
        let sleeper = || std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let (mut held, mut free) = (sleeper(), sleeper());
        let (first, second) = (Process::hold(held.id()).unwrap(), Process::hold(free.id()).unwrap());
        assert!(first.runs() && !in_use(held.id()));
        let started = Instant::now();
        drop(first);
        second.let_go();
        held.wait().unwrap();
        assert!(started.elapsed() < LEAVES_WITHIN, "it ran on");
        std::thread::sleep(Duration::from_millis(300));
        assert!(free.try_wait().unwrap().is_none(), "it was let go of and ended all the same");
        free.kill().unwrap();
        free.wait().unwrap();
    }

    #[test]
    fn a_slide_show_counts_as_in_use() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_POPUP,
        };
        unsafe extern "system" fn plain(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: handed on as it came.
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        for (class, counts) in [(w!("NUIDialog"), false), (w!("screenClass"), true), (w!("PPTFrameClass"), true)] {
            // SAFETY: the window is this thread's own, made and gone here; its class names a function that stays.
            unsafe {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: class, ..Default::default() });
                let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                let window = CreateWindowExW(style, class, w!(""), WS_POPUP, -32000, -32000, 1, 1, None, None, None, None).unwrap();
                assert!(!in_use(std::process::id()));
                _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                assert_eq!(in_use(std::process::id()), counts);
                DestroyWindow(window).unwrap();
            }
        }
    }

    fn powerpoint() -> Object {
        // SAFETY: the caller's apartment outlives the object.
        Object(unsafe { CoCreateInstance(&class().unwrap(), None, CLSCTX_LOCAL_SERVER) }.unwrap())
    }

    fn deck_of(value: VARIANT) -> Object {
        Object(IDispatch::try_from(&value).unwrap())
    }

    /// Presses Escape in the dialog of that PowerPoint.
    fn answer(pid: u32) {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, PostMessageW, WM_COMMAND};
        let mut window = None;
        // SAFETY: the calls take windows that may have gone; `owner` outlives its call.
        while let Ok(next) = unsafe { FindWindowExW(None, window, w!("#32770"), None) } {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(next, Some(&mut owner)) };
            if owner == pid {
                unsafe { PostMessageW(Some(next), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
            }
            window = Some(next);
        }
    }

    /// Needs PowerPoint, and none open.
    #[test]
    #[ignore]
    fn powerpoint_with_a_dialog_up_is_left_as_it_was_in_the_end() {
        assert!(running().unwrap().is_empty(), "PowerPoint is open: close it first");
        let dir = std::env::temp_dir().join(format!("wb-powerpoint-dialog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (deck, empty, pdf) = (dir.join("deck.pptx"), dir.join("empty.pptx"), dir.join("made.pdf"));
        std::fs::write(&empty, "").unwrap();
        let _apartment = Apartment::enter().unwrap();
        let app = powerpoint();
        // Ends with the test, however that ends.
        let theirs = Process::hold(running().unwrap()[0].0).unwrap();
        let decks = app.object("Presentations").unwrap();
        let new = deck_of(decks.call("Add", vec![MSO_FALSE.into()]).unwrap());
        for n in 1..=40 {
            new.object("Slides").unwrap().call("Add", vec![n.into(), 12.into()]).unwrap();
        }
        new.call("SaveCopyAs", vec![deck.to_str().unwrap().into()]).unwrap();
        let (alerts_all, security_by_ui) = (2, 2);
        app.set("DisplayAlerts", alerts_all).unwrap();
        app.set("AutomationSecurity", security_by_ui).unwrap();
        let (now, its_turn) = mpsc::channel::<()>();
        let (ready, is_ready) = mpsc::channel();
        let asks = dir.join("asks.pdf");
        let asker = std::thread::spawn(move || {
            let _apartment = Apartment::enter().unwrap();
            let args = vec![empty.to_str().unwrap().into(), MSO_TRUE.into(), MSO_FALSE.into(), MSO_FALSE.into()];
            let none = deck_of(powerpoint().object("Presentations").unwrap().call("Open", args).unwrap());
            ready.send(()).unwrap();
            its_turn.recv().unwrap();
            // Saving no slides asks for others, for as long as nobody answers.
            _ = none.call("SaveAs", vec![asks.to_str().unwrap().into(), SAVE_AS_PDF.into()]);
            _ = none.call("Close", vec![]);
        });
        is_ready.recv().unwrap();
        let go = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let started = Instant::now();
            let made = scope.spawn(|| convert(&deck, &pdf, &go));
            // Its turn comes after the PDF, which is being written, and before anything is put back.
            while !pdf.exists() {
                assert!(started.elapsed() < ANSWERS_WITHIN, "the PDF was never begun");
            }
            now.send(()).unwrap();
            made.join().unwrap().unwrap();
            eprintln!("made after {:?}", started.elapsed());
        });
        std::thread::sleep(POLL * 4);
        assert!(locked(&SILENT).is_some(), "the dialog came too late for this test");
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
        std::fs::rename(&pdf, dir.join("named.pdf")).unwrap();
        eprintln!("the deck it has open can be removed: {:?}", std::fs::remove_file(&deck));
        std::fs::copy(dir.join("empty.pptx"), &deck).unwrap();
        let started = Instant::now();
        let e = convert(&deck, &pdf, &go).unwrap_err();
        eprintln!("the next one, after {:?}: {e:#}", started.elapsed());
        assert!(crate::deck::is_io(&e, ErrorKind::ResourceBusy) && started.elapsed() <= ANSWERS_WITHIN + GRACE * 3);
        let started = Instant::now();
        finish();
        eprintln!("quitting waits {:?}", started.elapsed());
        assert!(started.elapsed() >= QUITS_WITHIN && started.elapsed() < QUITS_WITHIN * 2);
        answer(theirs.pid);
        let started = Instant::now();
        while locked(&AT_WORK).is_some() {
            assert!(started.elapsed() < ANSWERS_WITHIN, "it is never done");
            std::thread::sleep(POLL);
        }
        eprintln!("put back {:?} after the answer", started.elapsed());
        asker.join().unwrap();
        assert_eq!(decks.number("Count").unwrap(), 1);
        assert_eq!((new.object("Slides").unwrap().number("Count").unwrap(), new.number("Saved").unwrap()), (40, MSO_FALSE));
        assert_eq!((app.number("DisplayAlerts").unwrap(), app.number("AutomationSecurity").unwrap()), (alerts_all, security_by_ui));
        new.set("Saved", MSO_TRUE).unwrap();
        new.call("Close", vec![]).unwrap();
        app.call("Quit", vec![]).unwrap();
        drop((new, decks, app, theirs));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Needs PowerPoint, and none open: `cargo test powerpoint -- --ignored --test-threads 1`.
    #[test]
    #[ignore]
    fn powerpoint_converts_a_real_deck_and_stops_when_told() {
        assert!(find("pptx"), "PowerPoint isn't installed");
        assert!(running().unwrap().is_empty(), "PowerPoint is open: close it first");
        let dir = std::env::temp_dir().join(format!("wb-powerpoint-{} Señor 한", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("deck.pptx");
        let dir = dir.canonicalize().unwrap();
        let (deck, pdf) = (dir.join("deck.pptx"), dir.join("made.pdf"));
        let go = AtomicBool::new(false);
        let gone = || {
            let until = Instant::now() + LEAVES_WITHIN;
            while !running().unwrap().is_empty() {
                assert!(Instant::now() < until, "PowerPoint runs on");
                std::thread::sleep(POLL);
            }
        };
        {
            let _apartment = Apartment::enter().unwrap();
            let app = powerpoint();
            let new = deck_of(app.object("Presentations").unwrap().call("Add", vec![MSO_FALSE.into()]).unwrap());
            for n in 1..=3 {
                new.object("Slides").unwrap().call("Add", vec![n.into(), 12.into()]).unwrap();
            }
            new.call("SaveAs", vec![plain.to_str().unwrap().into()]).unwrap();
            new.call("Close", vec![]).unwrap();
            app.call("Quit", vec![]).unwrap();
        }
        gone();
        for turn in ["first", "second"] {
            let started = Instant::now();
            convert(&deck, &pdf, &go).unwrap();
            eprintln!("{turn}: {:?}", started.elapsed());
            assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
        }
        gone();
        std::fs::write(dir.join("none.pptx"), "").unwrap();
        let none = convert(&dir.join("none.pptx"), &pdf, &go).unwrap_err();
        assert!(format!("{none:#}").contains("no slides"), "{none:#}");
        gone();
        for wait in [50, 200, 400] {
            let started = Instant::now();
            let late = convert_within(&deck, &pdf, &go, Duration::from_millis(wait)).unwrap_err();
            assert!(crate::deck::is_io(&late, ErrorKind::TimedOut), "{late:#}");
            assert!(started.elapsed() < Duration::from_millis(wait + 1900), "stopped only after {:?}", started.elapsed());
            gone();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
