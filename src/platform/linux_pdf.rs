//! Linux's PDF pages (`linux.rs` includes this file): Poppler's command-line tools, run as child
//! processes. Poppler is GPL and this app MIT, so the library is never linked or loaded; no other PDF
//! library is used either. The tools are found on `PATH` at each call (`pdf_slides`): without them the
//! app runs and the media bin refuses PDFs, as it refuses videos without GStreamer.
//!
//! `pdfinfo -box -f 1 -l <MAX_PAGES>` gives the page count and each page's crop box and rotation (as on
//! macOS and Windows, the crop box turned by `/Rotate` is the page). Pages of the same size form a run;
//! each run is rendered by one `pdftoppm -cropbox -r <dpi> -f <first> -l <last>` per fit, every fit's
//! process at once. One resolution for both axes, so the tools' own handling of rotation can't stretch a
//! page: `-scale-to-x`/`-scale-to-y` apply to the unturned page (26.12 drew 270×203 when asked for
//! 203×270 of a page turned a quarter), and other versions may differ. pdftoppm writes the pages to its stdout one after another as binary PPM (P6: a short text
//! header, then RGB bytes), read straight from the pipe: no temporary files, and no decoder (the `image`
//! crate here reads only PNG, JPEG and GIF). `save` gets each page's fits in order, page by page, as on
//! macOS.
//!
//! Every tool runs with an empty environment except `LC_ALL=C` (so neither `-r 259.2` nor the numbers
//! `pdfinfo` writes can depend on the user's locale) and what fontconfig needs to find fonts and its
//! cache (`HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`), stdin from `/dev/null`, in `/`,
//! at a lower priority, and dies with the app (`PR_SET_PDEATHSIG`). The file is passed as an absolute
//! path, so it can never read as an option. Timeouts and limits are the constants below; a tool that
//! hangs or is killed fails that PDF, and the `Tool` guard kills and reaps its process on every path.
use anyhow::{Context as _, Result, bail};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long `pdfinfo` may take: it reads only the file's structure, a few ms even for a 500-page manual.
/// Package import asks for page counts on the UI thread, so this is also the longest it can stall there.
const INFO_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `pdftoppm` may take over one page (the first, or each next one). A heavy page at 1920×1080
/// takes well under a second; a minute means it has hung, and a whole deck has no limit of its own.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);
/// PDFs with more pages are refused: two PNGs a page in the cache, and minutes of rendering, for what is
/// no longer a deck of slides.
const MAX_PAGES: u32 = 1000;
/// The most of `pdfinfo`'s output read: about 400 bytes a page at `MAX_PAGES`, plus the metadata.
const MAX_INFO: u64 = 4 << 20;
/// The most of a tool's error output kept for the message; the rest is read and dropped so it never
/// blocks on a full pipe.
const MAX_ERRORS: usize = 8 << 10;
/// Pixels a page may be off the size worked out here (the tools round their own way); fixed by scaling.
const SLACK: u32 = 2;

/// Whether the media bin's PDFs work: Poppler's `pdfinfo` and `pdftoppm` are on `PATH`. Looked up at
/// each call (a few file checks), so installing them takes effect without a restart.
pub fn pdf_slides() -> bool {
    super::PDF_SLIDES && tool("pdfinfo").is_ok() && tool("pdftoppm").is_ok()
}

/// Why the media bin refuses PDFs here, for its message: None when they work.
pub fn pdf_missing() -> Option<String> {
    (!pdf_slides()).then(|| {
        t!("PDFs need Poppler's command-line tools (pdfinfo and pdftoppm), which aren't installed on this system.").into()
    })
}

/// The number of pages of the PDF at `path`. Blocks on `pdfinfo` (a few ms, at most `INFO_TIMEOUT`).
pub fn pdf_pages(path: &Path) -> Result<u32> {
    let path = std::path::absolute(path)?;
    let text = info(&tool("pdfinfo")?, &path, false, INFO_TIMEOUT)?;
    let count = parse_info(&text)?.0;
    check_count(count)?;
    Ok(count)
}

/// Renders every page of the PDF at `path` as large as fits each of `fits` (px), on white paper,
/// turned as the PDF says, and hands each to `save` with its page number (from 1) and the index
/// of its fit. Returns the number of pages. Blocks while the tools run: call it off the main thread.
pub fn render_pdf(path: &Path, fits: &[(f32, f32)], save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    let path = std::path::absolute(path)?;
    let text = info(&tool("pdfinfo")?, &path, true, INFO_TIMEOUT)?;
    let (count, sizes) = parse_info(&text)?;
    if count == 0 {
        bail!("it has no pages");
    }
    check_count(count)?;
    if sizes.len() != count as usize {
        bail!("pdfinfo gave the size of {} of {count} pages", sizes.len());
    }
    let pdftoppm = tool("pdftoppm")?;
    let mut first = 0;
    while first < sizes.len() {
        let (pw, ph) = sizes[first];
        let end = first + sizes[first..].iter().take_while(|&&s| s == (pw, ph)).count();
        if !(pw > 0. && ph > 0. && pw.is_finite() && ph.is_finite()) {
            bail!("page {} has no size", first + 1);
        }
        // One process per fit, all running at once; each page taken from each in turn.
        let mut runs = vec![];
        for &fit in fits {
            let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
            let size = ((pw * scale).round().max(1.) as u32, (ph * scale).round().max(1.) as u32);
            let args = run_args(&path, first as u32 + 1, end as u32, scale * 72.);
            runs.push((Render::start(&pdftoppm, &args, size, PAGE_TIMEOUT)?, size));
        }
        for number in first as u32 + 1..=end as u32 {
            for (ix, (run, size)) in runs.iter_mut().enumerate() {
                let page = run.next(*size).with_context(|| format!("page {number}"))?;
                save(number, ix, page)?;
            }
        }
        for (run, _) in runs {
            run.finish()?;
        }
        first = end;
    }
    Ok(count)
}

fn check_count(count: u32) -> Result<()> {
    if count > MAX_PAGES {
        bail!("it has {count} pages, more than the {MAX_PAGES} the media bin takes");
    }
    Ok(())
}

/// The arguments that render pages `first` to `last` of `pdf` at `dpi`, crop box only, to stdout.
fn run_args(pdf: &Path, first: u32, last: u32, dpi: f64) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-cropbox", "-r", &dpi.to_string(), "-f", &first.to_string(), "-l", &last.to_string()]
        .map(OsString::from)
        .into();
    args.push(pdf.into());
    args
}

// ---- finding and running the tools -----------------------------------------------------------

/// The tool `name` on `PATH`.
fn tool(name: &str) -> Result<PathBuf> {
    find_tool(name, std::env::var_os("PATH").as_deref())
        .with_context(|| format!("Poppler's {name} isn't installed on this system (it isn't on PATH)"))
}

/// The first executable file `name` in the folders of `path` (`PATH`'s format). Relative folders are
/// skipped: they would name a different file depending on the working folder.
fn find_tool(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// A running tool: killed (if still running) and reaped when dropped, so no path leaves it behind.
struct Tool {
    child: Child,
    name: String,
    /// The first `MAX_ERRORS` bytes of its error output, read on a thread of its own.
    errors: Option<JoinHandle<String>>,
}

impl Tool {
    fn spawn(program: &Path, args: &[OsString]) -> Result<Tool> {
        use std::os::unix::process::CommandExt as _;
        let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut command = Command::new(program);
        command.args(args).env_clear().env("LC_ALL", "C");
        for var in ["HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"] {
            if let Some(value) = std::env::var_os(var) {
                command.env(var, value);
            }
        }
        command.current_dir("/").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let parent = std::process::id();
        // SAFETY: between fork and exec the closure makes only async-signal-safe system calls.
        unsafe {
            command.pre_exec(move || {
                // Killed when the thread that started it ends, the app included, however it ends.
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                // The app ended before the line above: nobody would ever read the output.
                if libc::getppid() as u32 != parent {
                    libc::_exit(1);
                }
                // Behind the projector's video and the operator's window.
                libc::nice(10);
                Ok(())
            });
        }
        let mut child = command.spawn().with_context(|| format!("can't run {}", program.display()))?;
        let mut stderr = child.stderr.take().context("no error pipe")?;
        let errors = std::thread::spawn(move || {
            let (mut kept, mut buf) = (Vec::new(), [0u8; 4096]);
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => kept.extend_from_slice(&buf[..n.min(MAX_ERRORS.saturating_sub(kept.len()))]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            String::from_utf8_lossy(&kept).into_owned()
        });
        Ok(Tool { child, name, errors: Some(errors) })
    }

    /// Kills it if it still runs and returns what it wrote to stderr.
    fn stop(&mut self) -> String {
        if self.child.try_wait().ok().flatten().is_none() {
            _ = self.child.kill();
        }
        _ = self.child.wait();
        self.errors.take().and_then(|e| e.join().ok()).unwrap_or_default()
    }

    /// Waits for it to end by `deadline` (killed then) and returns its status and error output.
    fn wait(&mut self, deadline: Instant) -> Result<(ExitStatus, String)> {
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok((status, self.stop()));
            }
            if Instant::now() >= deadline {
                self.stop();
                bail!("{} took too long", self.name);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The error for a run that ended with `status`, from its error output.
    fn failed(&self, status: ExitStatus, errors: &str) -> anyhow::Error {
        let name = &self.name;
        if errors.contains("Incorrect password") {
            return anyhow::anyhow!("the PDF is locked with a password");
        }
        // Poppler prints its usage for an option it doesn't know.
        if errors.contains("Usage:") {
            return anyhow::anyhow!("{name} didn't take its options; Poppler may be too old");
        }
        let mut said = errors.lines().map(str::trim).filter(|l| !l.is_empty()).take(3).collect::<Vec<_>>().join("; ");
        if let Some((cut, _)) = said.char_indices().nth(300) {
            said.truncate(cut);
            said.push('…');
        }
        match status.code() {
            Some(code) => anyhow::anyhow!("{name} failed ({code}): {said}"),
            None => anyhow::anyhow!("{name} was stopped ({status}): {said}"),
        }
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What `pdfinfo` writes about `pdf`: with `boxes`, each page's boxes and rotation too.
fn info(pdfinfo: &Path, pdf: &Path, boxes: bool, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    let mut args: Vec<OsString> = vec![];
    if boxes {
        args.extend(["-box", "-f", "1", "-l", &MAX_PAGES.to_string()].map(OsString::from));
    }
    args.push(pdf.into());
    let mut tool = Tool::spawn(pdfinfo, &args)?;
    let stdout = tool.child.stdout.take().context("no output pipe")?;
    let (tx, rx) = sync_channel(1);
    let reader = std::thread::spawn(move || {
        let mut text = vec![];
        let read = stdout.take(MAX_INFO + 1).read_to_end(&mut text);
        _ = tx.send(read.map(|_| text));
    });
    let text = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(read) => read?,
        Err(_) => {
            tool.stop();
            _ = reader.join();
            bail!("pdfinfo took too long");
        }
    };
    _ = reader.join();
    if text.len() as u64 > MAX_INFO {
        bail!("pdfinfo wrote too much");
    }
    let (status, errors) = tool.wait(deadline)?;
    if !status.success() {
        // pdfinfo fails only when it can't open the file; macOS's words.
        if errors.contains("Incorrect password") {
            bail!("{} is locked with a password", pdf.display());
        }
        return Err(tool.failed(status, &errors).context(format!("can't open {} as a PDF", pdf.display())));
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The page count and each page's size in points, turned as it shows (crop box, then `/Rotate`), from
/// `pdfinfo`'s output. The last line of each kind wins: the metadata (a title, an author…), which
/// a file may fill with lines of its own, always comes before the real ones.
fn parse_info(text: &str) -> Result<(u32, Vec<(f64, f64)>)> {
    use std::collections::HashMap;
    let mut count = None;
    let (mut crops, mut turns) = (HashMap::new(), HashMap::new());
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        // One page asked for: "CropBox: …", "Page rot: 90"; several: "Page    3 CropBox: …".
        let (page, rest) = match words.as_slice() {
            ["Pages:", n] => {
                count = Some(n.parse::<u32>().context("pdfinfo's page count")?);
                continue;
            }
            ["Page", "rot:", ..] | ["CropBox:", ..] => (1, &words[..]),
            ["Page", n, rest @ ..] => match n.parse::<u32>() {
                Ok(n) => (n, rest),
                Err(_) => continue,
            },
            _ => continue,
        };
        match rest {
            ["CropBox:", x0, y0, x1, y1] => {
                let n: Vec<f64> = [x0, y0, x1, y1].iter().filter_map(|v| v.parse().ok()).collect();
                if let [x0, y0, x1, y1] = n[..] {
                    crops.insert(page, ((x1 - x0).abs(), (y1 - y0).abs()));
                }
            }
            ["rot:", r] | ["Page", "rot:", r] => {
                if let Ok(r) = r.parse::<i64>() {
                    turns.insert(page, r.rem_euclid(180) != 0);
                }
            }
            _ => {}
        }
    }
    let count = count.context("pdfinfo gave no page count")?;
    let sizes = (1..=count.min(MAX_PAGES))
        .map_while(|n| {
            let (w, h) = *crops.get(&n)?;
            Some(if turns.get(&n).copied().unwrap_or(false) { (h, w) } else { (w, h) })
        })
        .collect();
    Ok((count, sizes))
}

// ---- pdftoppm's pages ------------------------------------------------------------------------

/// A `pdftoppm` writing a run of pages to its stdout, read on a thread of its own a page ahead.
struct Render {
    /// Dropped before the tool, so a reader waiting to hand over a page stops.
    pages: Option<Receiver<Result<image::RgbImage>>>,
    reader: Option<JoinHandle<()>>,
    tool: Tool,
    timeout: Duration,
}

impl Render {
    /// Starts `pdftoppm` with `args`; pages larger than `size` by more than `SLACK` are refused.
    fn start(pdftoppm: &Path, args: &[OsString], size: (u32, u32), timeout: Duration) -> Result<Render> {
        let mut tool = Tool::spawn(pdftoppm, args)?;
        let stdout = tool.child.stdout.take().context("no output pipe")?;
        let (tx, rx) = sync_channel(1);
        let most = (size.0 + SLACK, size.1 + SLACK);
        let reader = std::thread::spawn(move || {
            let mut stdout = BufReader::with_capacity(1 << 16, stdout);
            loop {
                let page = read_ppm(&mut stdout, most);
                let end = !matches!(page, Ok(Some(_)));
                let Some(page) = page.transpose() else { break };
                if tx.send(page).is_err() || end {
                    break;
                }
            }
        });
        Ok(Render { pages: Some(rx), reader: Some(reader), tool, timeout })
    }

    /// The next page, at exactly `size`.
    fn next(&mut self, size: (u32, u32)) -> Result<image::RgbaImage> {
        let pages = self.pages.as_ref().context("finished")?;
        let page = match pages.recv_timeout(self.timeout) {
            Ok(page) => page?,
            Err(RecvTimeoutError::Timeout) => {
                self.tool.stop();
                bail!("{} took over {} s on a page", self.tool.name, self.timeout.as_secs());
            }
            // It ended without writing the page.
            Err(RecvTimeoutError::Disconnected) => {
                let (status, errors) = self.tool.wait(Instant::now() + self.timeout)?;
                return Err(match status.success() {
                    true => anyhow::anyhow!("{} wrote fewer pages than asked", self.tool.name),
                    false => self.tool.failed(status, &errors),
                });
            }
        };
        let (w, h) = page.dimensions();
        if w.abs_diff(size.0) > SLACK || h.abs_diff(size.1) > SLACK {
            bail!("{} drew a page {w}×{h} for {}×{}", self.tool.name, size.0, size.1);
        }
        let page = image::DynamicImage::ImageRgb8(page).into_rgba8();
        Ok(match page.dimensions() == size {
            true => page,
            false => image::imageops::resize(&page, size.0, size.1, image::imageops::FilterType::Triangle),
        })
    }

    /// Waits for the run to end and checks it went well.
    fn finish(mut self) -> Result<()> {
        let (status, errors) = self.tool.wait(Instant::now() + self.timeout)?;
        if !status.success() {
            return Err(self.tool.failed(status, &errors));
        }
        Ok(())
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        self.pages = None;
        self.tool.stop();
        if let Some(reader) = self.reader.take() {
            _ = reader.join();
        }
    }
}

/// The next binary PPM (`P6`, 8 bits a channel) in `input`, no larger than `most`; None at the end.
fn read_ppm(input: &mut impl BufRead, most: (u32, u32)) -> Result<Option<image::RgbImage>> {
    // "P6", width, height, the largest value: each ended by one whitespace byte; then the pixels.
    let mut fields: Vec<Vec<u8>> = vec![vec![]];
    while fields.len() <= 4 {
        let mut byte = [0u8];
        match input.read_exact(&mut byte) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                if fields.len() == 1 && fields[0].is_empty() {
                    return Ok(None);
                }
                bail!("pdftoppm's output ends inside a page's header");
            }
            Err(e) => return Err(e.into()),
        }
        match byte[0] {
            b if b.is_ascii_whitespace() => {
                if !fields.last().is_some_and(Vec::is_empty) {
                    fields.push(vec![]);
                }
            }
            b if fields.last().is_some_and(|f| f.len() < 12) && b.is_ascii_alphanumeric() => fields.last_mut().unwrap().push(b),
            _ => bail!("pdftoppm wrote something that isn't a PPM image"),
        }
    }
    let number = |field: &[u8]| std::str::from_utf8(field).ok().and_then(|s| s.parse::<u32>().ok());
    let (Some(w), Some(h), Some(255)) = (number(&fields[1]), number(&fields[2]), number(&fields[3])) else {
        bail!("pdftoppm wrote something that isn't an 8-bit PPM image");
    };
    if fields[0] != b"P6" {
        bail!("pdftoppm wrote something that isn't a colour PPM image");
    }
    if w == 0 || h == 0 || w > most.0 || h > most.1 {
        bail!("pdftoppm drew a page {w}×{h}, larger than {}×{}", most.0, most.1);
    }
    let mut pixels = vec![0; w as usize * h as usize * 3];
    input.read_exact(&mut pixels).context("pdftoppm's output ends inside a page")?;
    image::RgbImage::from_raw(w, h, pixels).context("a page of the wrong size").map(Some)
}

#[cfg(test)]
mod tests {
    use super::{
        Duration, Instant, MAX_PAGES, OsString, Path, PathBuf, Render, find_tool, info, parse_info, pdf_pages, pdf_slides,
        read_ppm, render_pdf, run_args,
    };

    /// A fresh folder in the temp dir, removed when the guard drops.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("wb-pdf-{}-{name}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// An executable shell script `name` in `dir` running `body`.
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Whether the process `pid` is gone (reaped: `kill` finds nothing).
    fn gone(pid: u32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as libc::pid_t, 0) == -1 }
    }

    /// A PDF of `objects`, numbered from 1 (the first is the catalog), as `media.rs`'s tests make them.
    fn pdf(objects: &[String]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![];
        for (ix, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", ix + 1).bytes());
        }
        let (xref, size) = (pdf.len(), objects.len() + 1);
        pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(format!("trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").bytes());
        pdf
    }

    /// `pages` pages of `media_box`, each with the top half of its box black.
    fn pages_pdf(pages: usize, media_box: [f64; 4]) -> Vec<u8> {
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", i + 4)).collect();
        let [x0, y0, x1, y1] = media_box;
        let content = format!("0 g {x0} {} {} {} re f", (y0 + y1) / 2., x1 - x0, (y1 - y0) / 2.);
        let mut objects = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            format!("<</Type/Pages/Kids[{}]/Count {pages}/MediaBox[{x0} {y0} {x1} {y1}]>>", kids.join(" ")),
            format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        ];
        objects.extend((0..pages).map(|_| "<</Type/Page/Parent 2 0 R/Contents 3 0 R>>".to_string()));
        pdf(&objects)
    }

    fn none(_: u32, _: usize, _: image::RgbaImage) -> anyhow::Result<()> {
        Ok(())
    }

    /// Where the tools must be there (CI), a test that needs them fails instead of passing unseen.
    fn tools_here() -> bool {
        let here = pdf_slides();
        assert!(here || std::env::var_os("CI").is_none(), "CI must install Poppler's tools (poppler-utils)");
        here
    }

    #[test]
    fn tools_are_found_on_path_never_in_relative_folders() {
        let dir = scratch("path");
        let bin = dir.0.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let tool = script(&bin, "pdftoppm", "exit 0");
        std::fs::write(bin.join("pdfinfo"), "not executable").unwrap();
        let path = std::env::join_paths([Path::new("/nonexistent"), &bin]).unwrap();
        assert_eq!(find_tool("pdftoppm", Some(&path)), Some(tool));
        assert_eq!(find_tool("pdfinfo", Some(&path)), None, "not executable");
        assert_eq!(find_tool("pdftoppm", None), None);
        assert_eq!(find_tool("pdftoppm", Some(&OsString::from("bin:.:"))), None, "relative folders");
    }

    #[test]
    fn page_sizes_come_from_the_crop_box_turned() {
        let several = "Pages:           2\n\
            Page    1 size:  400 x 300 pts\nPage    1 rot:   0\nPage    2 size:  400 x 300 pts\nPage    2 rot:   270\n\
            Page    1 MediaBox:      0.00     0.00   400.00   300.00\n\
            Page    1 CropBox:     100.00     0.00   400.00   300.00\n\
            Page    2 MediaBox:      0.00     0.00   400.00   300.00\n\
            Page    2 CropBox:       0.00     0.00   400.00   200.00\nFile size:       817 bytes\n";
        assert_eq!(parse_info(several).unwrap(), (2, vec![(300., 300.), (200., 400.)]));
        // One page, as some versions write it without page numbers.
        let one = "Pages:           1\nPage size:       400 x 300 pts\nPage rot:        90\n\
            MediaBox:            0.00     0.00   400.00   300.00\nCropBox:             0.00     0.00   400.00   300.00\n";
        assert_eq!(parse_info(one).unwrap(), (1, vec![(300., 400.)]));
        // A title can't pass for the real lines, which come after it.
        let forged = "Title:           x\nPages:           999999\nPage    1 CropBox: 0 0 1 1\nPage    1 rot: 90\n\
            Author:          y\n"
            .to_string()
            + several;
        assert_eq!(parse_info(&forged).unwrap(), (2, vec![(300., 300.), (200., 400.)]));
        assert!(parse_info("Title: no pages line\n").is_err());
        // Sizes stop at the first page without one: the caller checks the count.
        assert_eq!(parse_info("Pages: 3\nPage 1 CropBox: 0 0 10 20\nPage 3 CropBox: 0 0 10 20\n").unwrap().1, [(10., 20.)]);
    }

    #[test]
    fn ppm_pages_are_read_one_after_another() {
        let mut stream = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06".to_vec();
        stream.extend(b"P6 1 1 255\n\xff\xff\xff");
        let mut input = std::io::Cursor::new(stream);
        let first = read_ppm(&mut input, (4, 4)).unwrap().unwrap();
        assert_eq!((first.dimensions(), first.get_pixel(1, 0).0), ((2, 1), [4, 5, 6]));
        assert_eq!(read_ppm(&mut input, (4, 4)).unwrap().unwrap().get_pixel(0, 0).0, [255, 255, 255]);
        assert!(read_ppm(&mut input, (4, 4)).unwrap().is_none(), "the end");
        let read = |bytes: &[u8]| read_ppm(&mut std::io::Cursor::new(bytes.to_vec()), (4, 4));
        assert!(read(b"P6\n2 2\n255\n\x01\x02").is_err(), "cut short");
        assert!(read(b"P6\n2").is_err(), "cut short in the header");
        assert!(read(b"P6\n5 1\n255\n").is_err(), "larger than asked");
        assert!(read(b"P6\n99999999999999 1\n255\n").is_err(), "absurd");
        assert!(read(b"P5\n1 1\n255\n\x00").is_err(), "grey");
        assert!(read(b"P6\n1 1\n65535\n\x00\x00\x00\x00\x00\x00").is_err(), "16 bits");
        assert!(read(b"%PDF-1.4").is_err());
    }

    /// The arguments pass the file last, whole and absolute, after options only Poppler 0.x already had.
    #[test]
    fn arguments() {
        let args = run_args(Path::new("/media/-r 72.pdf"), 2, 5, 259.2);
        assert_eq!(args, ["-cropbox", "-r", "259.2", "-f", "2", "-l", "5", "/media/-r 72.pdf"].map(OsString::from));
    }

    /// A tool that hangs is killed at its timeout, one that is killed or fails says so, error output
    /// larger than a pipe holds doesn't block it, and no process is left behind.
    #[test]
    fn hung_killed_failing_and_old_tools() {
        let dir = scratch("tools");
        let pdf = Path::new("/nonexistent.pdf");
        let short = Duration::from_millis(300);
        let pids = dir.0.join("pids");
        let hang = script(&dir.0, "hang", &format!("echo $$ >> {}\nexec sleep 30", pids.display()));
        let started = Instant::now();
        let e = info(&hang, pdf, false, short).unwrap_err();
        assert!(format!("{e:#}").contains("took too long") && started.elapsed() < Duration::from_secs(5), "{e:#}");
        let run = || Render::start(&hang, &[], (10, 10), short).unwrap();
        let e = run().next((10, 10)).unwrap_err();
        assert!(format!("{e:#}").contains("took over"), "{e:#}");
        drop(run());
        for pid in std::fs::read_to_string(&pids).unwrap().lines() {
            assert!(gone(pid.parse().unwrap()), "process {pid} still running");
        }
        let killed = script(&dir.0, "killed", "kill -9 $$");
        let e = Render::start(&killed, &[], (10, 10), short).unwrap().next((10, 10)).unwrap_err();
        assert!(format!("{e:#}").contains("was stopped"), "{e:#}");
        let noisy = script(&dir.0, "noisy", "head -c 1000000 /dev/zero | tr '\\0' x >&2\necho Syntax Error: broken >&2\nexit 1");
        let e = info(&noisy, pdf, false, Duration::from_secs(10)).unwrap_err();
        assert!(format!("{e:#}").contains("can't open /nonexistent.pdf as a PDF"), "{e:#}");
        let old = script(&dir.0, "old", "echo 'pdftoppm version 0.10' >&2\necho 'Usage: pdftoppm [options]' >&2\nexit 99");
        let e = Render::start(&old, &[], (10, 10), short).unwrap().next((10, 10)).unwrap_err();
        assert!(format!("{e:#}").contains("too old"), "{e:#}");
        let short_run = script(&dir.0, "short", "printf 'P6\\n1 1\\n255\\n\\377\\377\\377'");
        let mut render = Render::start(&short_run, &[], (1, 1), short).unwrap();
        assert_eq!(render.next((1, 1)).unwrap().get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert!(format!("{:#}", render.next((1, 1)).unwrap_err()).contains("fewer pages"));
        // The environment is empty but for the C locale and what fontconfig needs.
        // Output file must differ from the script's own name: bash (/bin/sh on Arch) reads a script lazily, so
        // redirecting over it executes the tail of `env`'s output as shell commands.
        let env_out = dir.0.join("env.out");
        let env = script(&dir.0, "env", &format!("env > {}", env_out.display()));
        info(&env, pdf, false, Duration::from_secs(10)).unwrap();
        let seen = std::fs::read_to_string(&env_out).unwrap();
        let names: Vec<&str> = seen.lines().filter_map(|l| l.split('=').next()).filter(|n| !["PWD", "SHLVL", "_"].contains(n)).collect();
        assert!(names.contains(&"LC_ALL") && names.iter().all(|n| ["LC_ALL", "HOME"].contains(n) || n.starts_with("XDG_")), "{seen}");
    }

    /// Real files through the real tools: not a PDF, damaged, a page count past the limit, huge and
    /// tiny pages, several sizes in one file (runs of pages), and a 40-page deck.
    #[test]
    fn poppler_renders_and_refuses_real_files() {
        if !tools_here() {
            return;
        }
        let dir = scratch("real");
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let not_pdf = file("notes.pdf", b"hello, not a PDF");
        let e = pdf_pages(&not_pdf).unwrap_err();
        assert!(format!("{e:#}").contains("can't open"), "{e:#}");
        assert!(render_pdf(&not_pdf, &[(100., 100.)], &mut none).is_err());
        let mut damaged = pages_pdf(3, [0., 0., 400., 300.]);
        damaged.truncate(damaged.len() / 2);
        let damaged = file("damaged.pdf", &damaged);
        // Poppler mends what it can: whatever it makes of the file, it answers.
        if let Ok(n) = pdf_pages(&damaged) {
            assert!(n <= 3);
            _ = render_pdf(&damaged, &[(100., 100.)], &mut none);
        }
        let many = file("many.pdf", &pages_pdf(MAX_PAGES as usize + 1, [0., 0., 40., 30.]));
        let e = pdf_pages(&many).unwrap_err();
        assert!(format!("{e:#}").contains("more than the 1000"), "{e:#}");
        assert!(render_pdf(&many, &[(16., 9.)], &mut none).is_err());
        // 200 inches square and a point square both fit the box exactly, top half black.
        for (name, media_box) in [("huge.pdf", [0., 0., 14400., 14400.]), ("tiny.pdf", [0., 0., 1., 1.])] {
            let path = file(name, &pages_pdf(1, media_box));
            assert_eq!(pdf_pages(&path).unwrap(), 1);
            let mut seen = vec![];
            render_pdf(&path, &[(1920., 1080.), (480., 270.)], &mut |n, ix, page| {
                assert_eq!(page.get_pixel(page.width() / 2, 2).0, [0, 0, 0, 255], "{name}: top half black");
                assert_eq!(page.get_pixel(page.width() / 2, page.height() - 3).0, [255, 255, 255, 255], "{name}");
                seen.push((n, ix, page.dimensions()));
                Ok(())
            })
            .unwrap();
            assert_eq!(seen, [(1, 0, (1080, 1080)), (1, 1, (270, 270))], "{name}");
        }
        // Pages of two sizes, A A B A: three runs, in page order, each fit in turn.
        let sizes = [(400., 300.), (400., 300.), (300., 400.), (400., 300.)];
        let kids: Vec<String> = (0..4).map(|i| format!("{} 0 R", i + 4)).collect();
        let mut objects = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            format!("<</Type/Pages/Kids[{}]/Count 4>>", kids.join(" ")),
            "<</Length 0>>stream\n\nendstream".to_string(),
        ];
        objects.extend(sizes.iter().map(|(w, h)| format!("<</Type/Page/Parent 2 0 R/Contents 3 0 R/MediaBox[0 0 {w} {h}]>>")));
        let mixed = file("mixed.pdf", &pdf(&objects));
        let mut seen = vec![];
        let rendered = render_pdf(&mixed, &[(800., 800.), (80., 80.)], &mut |n, ix, p| {
            seen.push((n, ix, p.dimensions()));
            Ok(())
        });
        assert_eq!(rendered.unwrap(), 4);
        let (wide, tall) = (((800, 600), (80, 60)), ((600, 800), (60, 80)));
        let want: Vec<_> = [wide, wide, tall, wide].iter().enumerate().flat_map(|(i, (f, t))| [(i as u32 + 1, 0, *f), (i as u32 + 1, 1, *t)]).collect();
        assert_eq!(seen, want);
        // A 40-page deck: one pdftoppm per fit, not per page.
        let deck = file("deck.pdf", &pages_pdf(40, [0., 0., 960., 540.]));
        let started = Instant::now();
        let mut count = 0;
        let rendered = render_pdf(&deck, &[(1920., 1080.), (480., 270.)], &mut |_, _, _| {
            count += 1;
            Ok(())
        });
        assert_eq!(rendered.unwrap(), 40);
        assert_eq!(count, 80);
        eprintln!("40 pages, two fits: {:?}", started.elapsed());
    }
}

