//! A program and everything it starts, ended together: when it is done, when it is given up, and when the app itself
//! ends, however it ends.
use anyhow::{Context as _, Result, bail};
use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

/// The most of its error output kept; the rest is read and dropped so it never blocks on a full pipe.
const MAX_ERRORS: usize = 8 << 10;
const POLL: Duration = Duration::from_millis(20);
/// How long those killed may take to go: `wait` takes at least this long if one runs on.
pub const LAST_BREATH: Duration = Duration::from_secs(5);

pub struct Job {
    child: Child,
    leash: Leash,
    errors: Receiver<String>,
    name: String,
}

impl Job {
    /// Runs `program` in the folder `dir`, behind the app in priority.
    pub fn start(program: &Path, args: &[OsString], dir: &Path, env: &[(&str, &OsStr)]) -> Result<Job> {
        let name = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (mut child, leash) = Leash::start(program, |command| {
            command.args(args).envs(env.iter().copied()).current_dir(dir).stdout(Stdio::null()).stderr(Stdio::piped());
        })
        .with_context(|| format!("can't run {}", program.display()))?;
        let stderr = child.stderr.take();
        let (tx, errors) = sync_channel(1);
        let job = Job { child, leash, errors, name };
        let mut stderr = stderr.context("no error pipe")?;
        std::thread::spawn(move || {
            let (mut kept, mut buf) = (Vec::new(), [0u8; 4096]);
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => kept.extend_from_slice(&buf[..n.min(MAX_ERRORS.saturating_sub(kept.len()))]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            _ = tx.send(String::from_utf8_lossy(&kept).into_owned());
        });
        Ok(job)
    }

    pub fn wait(self, until: Instant, cancel: &AtomicBool) -> Result<(ExitStatus, String)> {
        self.wait_unless(until, &|| cancel.load(Ordering::Relaxed))
    }

    /// `stop` is asked again and again, and ends it when it says so.
    pub fn wait_unless(mut self, until: Instant, stop: &dyn Fn() -> bool) -> Result<(ExitStatus, String)> {
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok((status, self.stop()));
            }
            if stop() {
                bail!("cancelled");
            }
            if Instant::now() >= until {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("{} took too long", self.name)).into());
            }
            std::thread::sleep(POLL);
        }
    }

    fn stop(&mut self) -> String {
        self.leash.pull(&mut self.child);
        let until = Instant::now() + LAST_BREATH;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(POLL);
        }
        _ = self.child.kill();
        _ = self.child.wait();
        // Each process holds the pipe's other end, so its end means they have all gone.
        self.errors.recv_timeout(LAST_BREATH).unwrap_or_default()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The shell leads a process group of its own. Its reader kills the group, itself included, once the app's end of the pipe
/// closes: the system closes it when the app ends, even if it crashes.
#[cfg(unix)]
struct Leash;

#[cfg(unix)]
impl Leash {
    fn start(program: &Path, set: impl FnOnce(&mut Command)) -> Result<(Child, Leash)> {
        use std::os::unix::process::CommandExt as _;
        const SCRIPT: &str = r#"exec 3<&0 </dev/null; (read -r line <&3; kill -KILL 0) & exec 3<&-; nice -n 10 "$@""#;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", SCRIPT, "sh"]).arg(program).process_group(0).stdin(Stdio::piped());
        set(&mut command);
        Ok((command.spawn()?, Leash))
    }

    fn pull(&mut self, child: &mut Child) {
        drop(child.stdin.take());
    }
}

/// A job object: closing its only handle, which the system does when the app ends, ends what is in it.
#[cfg(windows)]
pub struct Leash(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl Leash {
    pub fn new() -> Result<Leash> {
        use std::os::windows::io::{FromRawHandle as _, OwnedHandle};
        use windows::Win32::System::JobObjects::{CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
        // SAFETY: the new handle has no other owner.
        let leash = Leash(unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0) });
        leash.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(leash)
    }

    fn limit(&self, flags: windows::Win32::System::JobObjects::JOB_OBJECT_LIMIT) -> Result<()> {
        use windows::Win32::System::JobObjects::{
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: `limits` is the structure the call names, with its size.
        unsafe { SetInformationJobObject(self.job(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)? };
        Ok(())
    }

    fn job(&self) -> windows::Win32::Foundation::HANDLE {
        windows::Win32::Foundation::HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&self.0))
    }

    pub fn hold(&self, process: &impl std::os::windows::io::AsRawHandle) -> Result<()> {
        let process = windows::Win32::Foundation::HANDLE(process.as_raw_handle());
        // SAFETY: both handles are open for as long as they are borrowed.
        unsafe { windows::Win32::System::JobObjects::AssignProcessToJobObject(self.job(), process)? };
        Ok(())
    }

    /// What it holds runs on.
    pub fn let_go(&self) -> Result<()> {
        self.limit(Default::default())
    }

    fn start(program: &Path, set: impl FnOnce(&mut Command)) -> Result<(Child, Leash)> {
        use std::os::windows::io::AsRawHandle as _;
        use std::os::windows::process::{ChildExt as _, CommandExt as _};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread};
        let leash = Leash::new()?;
        let mut command = Command::new(program);
        command.stdin(Stdio::null()).creation_flags((CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0);
        set(&mut command);
        let mut child = command.spawn()?;
        // Suspended until it is in the job, so nothing it starts is left out.
        let running = leash.hold(&child).and_then(|()| {
            // SAFETY: `child` keeps the handle open.
            match unsafe { ResumeThread(HANDLE(child.main_thread_handle().as_raw_handle())) } {
                u32::MAX => Err(windows::core::Error::from_thread().into()),
                _ => Ok(()),
            }
        });
        if let Err(e) = running {
            _ = child.kill();
            _ = child.wait();
            return Err(e);
        }
        Ok((child, leash))
    }

    fn pull(&mut self, _child: &mut Child) {
        // SAFETY: the job's own handle, open as long as `self`.
        _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.job(), 1) };
    }
}
