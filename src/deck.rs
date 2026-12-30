//! A presentation as still slides: PowerPoint or LibreOffice writes it as a PDF on this computer, and Media takes that.
mod links;

use crate::platform::{DeckConverter, PowerPointTrouble};
use crate::songimport::office;
use anyhow::{Context as _, anyhow};
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};
use zip::ZipArchive;

const ZIPPED: [&str; 3] = ["pptx", "ppsx", "odp"];
const OLD: [&str; 2] = ["ppt", "pps"];
/// With macros, or readable by its own app alone.
const ONLY_AS_PDF: [&str; 4] = ["pptm", "ppsm", "potm", "key"];

const MAX_SIZE: u64 = 512 << 20;
const MAX_PAGES: u32 = 1000;
const MAX_MANIFEST: u64 = 16 << 20;
const OPEN_DOCUMENT: &str = "application/vnd.oasis.opendocument.presentation";

fn extension(path: &Path) -> String {
    path.extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn takes(path: &Path) -> bool {
    let ext = extension(path);
    ZIPPED.iter().chain(&OLD).any(|known| *known == ext)
}

pub fn only_as_pdf(path: &Path) -> bool {
    ONLY_AS_PDF.contains(&extension(path).as_str())
}

/// Not a PowerPoint file.
pub fn is_open_document(path: &Path) -> bool {
    extension(path) == "odp"
}

/// Why there are no slides.
#[derive(Debug)]
pub enum Problem {
    Cancelled,
    /// Nothing on this computer takes the file.
    NoProgram,
    /// Only PowerPoint does, which isn't started while an output is open.
    PowerPointWaits,
    /// It is open, with a question of its own that nobody has answered.
    PowerPointAsks,
    PowerPoint(PowerPointTrouble),
    Locked,
    TooLarge,
    NoSlides,
    TooManySlides,
    TookTooLong,
    /// The file, or the copy of it, couldn't be read or written.
    Disk(anyhow::Error),
    Failed(anyhow::Error),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Disk(e) | Problem::Failed(e) => write!(f, "{e:#}"),
            other => write!(f, "{other:?}"),
        }
    }
}

impl From<anyhow::Error> for Problem {
    fn from(e: anyhow::Error) -> Self {
        Problem::Failed(e)
    }
}

type Run<'a> = dyn Fn(DeckConverter, &Path, &Path, &Path, &AtomicBool) -> anyhow::Result<()> + 'a;

/// What `slides` asks of the computer.
pub struct Computer<'a> {
    pub programs: &'a dyn Fn(&str) -> Vec<DeckConverter>,
    pub run: &'a Run<'a>,
    pub pages: &'a dyn Fn(&Path) -> anyhow::Result<u32>,
    /// Asked right before PowerPoint would start, as an output may open while the file waits its turn.
    pub live: &'a dyn Fn() -> bool,
}

/// The programs for `path`, of the QA channel's making while it is on.
pub fn programs(path: &Path) -> Vec<DeckConverter> {
    programs_for(&extension(path))
}

pub fn programs_for(ext: &str) -> Vec<DeckConverter> {
    crate::qa::deck_converters().unwrap_or_else(|| crate::platform::deck_converters(ext))
}

pub fn run(with: DeckConverter, deck: &Path, pdf: &Path, work: &Path, cancel: &AtomicBool) -> anyhow::Result<()> {
    crate::qa::convert_deck(deck, pdf, cancel).unwrap_or_else(|| crate::platform::convert_deck(with, deck, pdf, work, cancel))
}

/// The PDF of a presentation, under the presentation's own name. Its folder goes with it.
pub struct Slides {
    pub pdf: PathBuf,
    _folder: Folder,
}

/// Blocks for as long as the program takes. `folder` is `folder_of` the library.
pub fn slides(src: &Path, folder: &Path, computer: &Computer, cancel: &AtomicBool) -> Result<Slides, Problem> {
    let ext = extension(src);
    let folder = Folder::new(folder).map_err(Problem::Disk)?;
    // PowerPoint starts a slide show of the other two, which are the same inside.
    let plain = match ext.as_str() {
        "ppsx" => "pptx",
        "pps" => "ppt",
        other => other,
    };
    // Never under its own name, which a program could take for an option or fail to find. PowerPoint on a Mac tells what is
    // open in it apart by name.
    let made = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
    let deck = folder.0.join(format!("deck-{made}.{plain}"));
    copy(src, &deck)?;
    let count = check(&deck, &ext)?;
    if ZIPPED.contains(&ext.as_str()) {
        links::cut(&deck, cancel)?;
    }
    let found = (computer.programs)(&ext);
    if found.is_empty() {
        return Err(Problem::NoProgram);
    }
    let locked = locked(&deck, &ext);
    let mut problem = Problem::PowerPointWaits;
    for (n, with) in found.into_iter().enumerate() {
        // It saves nothing of a locked file, and on a Mac asks for the password in a window nobody sees.
        if with == DeckConverter::PowerPoint && (locked || (computer.live)()) {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Problem::Cancelled);
        }
        let (pdf, work) = (folder.0.join(format!("deck-{n}.pdf")), folder.0.join(format!("work-{n}")));
        std::fs::create_dir(&work).context("can't make a folder to work in").map_err(Problem::Disk)?;
        let made = (computer.run)(with, &deck, &pdf, &work, cancel).map_err(told_apart);
        if cancel.load(Ordering::Relaxed) {
            return Err(Problem::Cancelled);
        }
        match made.and_then(|()| check_pdf(&pdf, count, computer.pages)) {
            Ok(()) => {
                let own = folder.0.join(format!("{}.pdf", src.file_stem().unwrap_or_default().to_string_lossy()));
                std::fs::rename(&pdf, &own).context("can't name the PDF").map_err(Problem::Disk)?;
                return Ok(Slides { pdf: own, _folder: folder });
            }
            Err(why) => {
                log::error!("{with:?} made no slides of {}: {why}", src.display());
                // It may take the file once that is done.
                if !matches!(problem, Problem::PowerPointAsks | Problem::PowerPoint(_)) {
                    problem = why;
                }
            }
        }
    }
    match problem {
        Problem::Failed(_) | Problem::PowerPointWaits if locked => Err(Problem::Locked),
        problem => Err(problem),
    }
}

fn told_apart(e: anyhow::Error) -> Problem {
    if let Some(trouble) = e.downcast_ref::<PowerPointTrouble>() {
        Problem::PowerPoint(*trouble)
    } else if is_io(&e, ErrorKind::TimedOut) {
        Problem::TookTooLong
    } else if is_io(&e, ErrorKind::ResourceBusy) {
        Problem::PowerPointAsks
    } else {
        Problem::Failed(e)
    }
}

pub fn is_io(e: &anyhow::Error, kind: ErrorKind) -> bool {
    e.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == kind))
}

/// Its bytes alone: no flags that lock or hide the copy.
fn copy(src: &Path, to: &Path) -> Result<(), Problem> {
    let copied = || -> anyhow::Result<u64> {
        let from = File::open(src).with_context(|| format!("can't open {}", src.display()))?;
        let size = from.metadata()?.len();
        if size > MAX_SIZE {
            return Ok(size);
        }
        std::io::copy(&mut from.take(MAX_SIZE + 1), &mut File::create(to)?).with_context(|| format!("can't copy {}", src.display()))
    };
    match copied().map_err(Problem::Disk)? {
        size if size > MAX_SIZE => Err(Problem::TooLarge),
        _ => Ok(()),
    }
}

/// Shown and all slides, None for a format they aren't counted in.
type Count = Option<(u32, u32)>;

/// Whether the file is what its name says and safe to hand on.
fn check(deck: &Path, ext: &str) -> Result<Count, Problem> {
    const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
    let open = || File::open(deck).context("can't open the copy").map_err(Problem::Disk);
    let mut head = vec![];
    open()?.take(OLE.len() as u64).read_to_end(&mut head).context("can't read the copy").map_err(Problem::Disk)?;
    if OLD.contains(&ext) {
        return if head == OLE { Ok(None) } else { Err(Problem::Failed(anyhow!("not an old PowerPoint file"))) };
    }
    // Office puts a file with a password in such a file, whatever its name.
    if head == OLE && std::fs::read(deck).is_ok_and(|bytes| holds_utf16(&bytes, "EncryptedPackage")) {
        return Err(Problem::Locked);
    }
    if !head.starts_with(b"PK\x03\x04") {
        return Err(Problem::Failed(anyhow!("not a zip file")));
    }
    let mut zip = ZipArchive::new(BufReader::new(open()?)).context("not a readable zip file")?;
    // `decompressed_size` is None for a file written in one go, as LibreOffice writes its own.
    let parts = zip.len();
    let sizes = (0..parts).map(|i| zip.by_index_raw(i).map_or(u64::MAX, |part| part.size()));
    if parts > office::MAX_ENTRIES || sizes.fold(0, u64::saturating_add) > office::MAX_UNPACKED {
        return Err(Problem::TooLarge);
    }
    crate::backup::checked(&mut zip, office::MAX_UNPACKED, office::MAX_ENTRIES)?;
    if ext == "odp" {
        let mut start = |name: &str| {
            let mut text = vec![];
            let part = zip.by_name(name).ok()?;
            _ = part.take(MAX_MANIFEST).read_to_end(&mut text);
            Some(String::from_utf8_lossy(&text).into_owned())
        };
        if start("META-INF/manifest.xml").is_some_and(|manifest| manifest.contains("encryption-data")) {
            return Err(Problem::Locked);
        }
        // LibreOffice goes by what is in the file, not by its name.
        if start("content.xml").is_none() || start("mimetype").is_some_and(|kind| !kind.starts_with(OPEN_DOCUMENT)) {
            return Err(Problem::Failed(anyhow!("not an OpenDocument presentation")));
        }
        return Ok(None);
    }
    match office::count_slides(&mut zip)? {
        (_, 0) => Err(Problem::NoSlides),
        (visible, _) if visible > MAX_PAGES => Err(Problem::TooManySlides),
        count => Ok(Some(count)),
    }
}

/// Also only against changes: LibreOffice may still take such a file, but PowerPoint saves nothing of it.
fn locked(deck: &Path, ext: &str) -> bool {
    if OLD.contains(&ext) {
        return std::fs::read(deck).is_ok_and(|bytes| old_and_locked(&bytes));
    }
    let main = || -> anyhow::Result<String> {
        let mut text = String::new();
        ZipArchive::new(File::open(deck)?)?.by_name("ppt/presentation.xml")?.take(office::MAX_UNPACKED).read_to_string(&mut text)?;
        Ok(text)
    };
    main().is_ok_and(|text| text.contains(":modifyVerifier "))
}

/// Its CurrentUserAtom says so (MS-PPT 2.3.2). The parts of such a file start at whole 64 bytes.
fn old_and_locked(bytes: &[u8]) -> bool {
    let locked = |part: &[u8]| part.starts_with(b"\0\0\xf6\x0f") && part[8..].starts_with(b"\x14\0\0\0\xdf\xc4\xd1\xf3");
    bytes.as_chunks::<64>().0.iter().any(|part| locked(part))
}

fn holds_utf16(bytes: &[u8], text: &str) -> bool {
    let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes.windows(text.len()).any(|part| part == text)
}

/// A program that stops halfway may still leave a file, and say that all went well.
fn check_pdf(pdf: &Path, count: Count, pages: &dyn Fn(&Path) -> anyhow::Result<u32>) -> Result<(), Problem> {
    let mut head = vec![];
    File::open(pdf).context("no PDF was written")?.take(5).read_to_end(&mut head).context("can't read the PDF")?;
    if head != b"%PDF-" {
        return Err(Problem::Failed(anyhow!("what was written isn't a PDF")));
    }
    match (pages(pdf)?, count) {
        (0, _) => Err(Problem::NoSlides),
        (pages, Some(_)) if pages > MAX_PAGES => Err(Problem::TooManySlides),
        // LibreOffice writes the bytes of a damaged .ppt as text.
        (pages, None) if pages > MAX_PAGES => Err(Problem::Failed(anyhow!("the PDF has {pages} pages"))),
        (pages, Some((visible, all))) if pages != visible && pages != all => {
            Err(Problem::Failed(anyhow!("the PDF has {pages} pages for {visible} slides ({all} with the hidden ones)")))
        }
        _ => Ok(()),
    }
}

/// Where the presentations of one library are worked on: beside it, as private as it is.
pub fn folder_of(library: Option<PathBuf>) -> PathBuf {
    let beside = library.and_then(|library| Some(library.parent()?.to_path_buf()));
    beside.unwrap_or_else(|| std::env::temp_dir().join(format!("worship-badi-{}", std::process::id()))).join("worship-badi-decks")
}

/// What a run that crashed, or that Windows ended, left. Only one runs at a time on a library.
pub fn clear(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != ErrorKind::NotFound => log::error!("can't delete {}: {e}", folder.display()),
        _ => {}
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(within: &Path) -> anyhow::Result<Folder> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let path = within.join(format!("{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).with_context(|| format!("can't make {}", path.display()))?;
        Ok(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A program just ended may hold its files a moment longer on Windows.
        for wait in [50, 100, 200, 400, 0] {
            match std::fs::remove_dir_all(&self.0) {
                Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(wait)),
                _ => break,
            }
        }
        // Only when it is empty.
        _ = self.0.parent().map(std::fs::remove_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeckConverter::{LibreOffice, PowerPoint};
    use anyhow::bail;
    use std::cell::RefCell;

    struct Bench(crate::package::TempDir);

    impl Bench {
        fn new() -> Bench {
            Bench(crate::package::TempDir::new("deck-test").unwrap())
        }

        /// A `.pptx` with a slide for each of `shown`.
        fn deck(&self, name: &str, shown: &[bool]) -> PathBuf {
            let src = self.0.join(format!("{name}-src"));
            std::fs::create_dir_all(src.join("ppt/_rels")).unwrap();
            std::fs::create_dir_all(src.join("ppt/slides")).unwrap();
            let (mut ids, mut rels) = (String::new(), String::new());
            for (n, shown) in shown.iter().enumerate() {
                ids += &format!("<p:sldId r:id=\"r{n}\"/>");
                rels += &format!("<Relationship Id=\"r{n}\" Target=\"slides/{n}.xml\"/>");
                std::fs::write(src.join(format!("ppt/slides/{n}.xml")), format!("<p:sld show=\"{}\"/>", u8::from(*shown))).unwrap();
            }
            std::fs::write(src.join("ppt/presentation.xml"), format!("<p:presentation>{ids}</p:presentation>")).unwrap();
            std::fs::write(src.join("ppt/_rels/presentation.xml.rels"), format!("<Relationships>{rels}</Relationships>")).unwrap();
            let file = self.0.join(name);
            crate::backup::zip_dir(&src, false, &file).unwrap();
            file
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            std::fs::write(self.0.join(name), bytes).unwrap();
            self.0.join(name)
        }

        fn folder(&self) -> PathBuf {
            self.0.join("worship-badi-decks")
        }

        /// The programs tried, and the PDF's name and pages, or why there is none.
        fn slides(&self, src: &Path, found: &[DeckConverter], live: bool, run: &Run) -> (Vec<DeckConverter>, Result<(String, u32), Problem>) {
            let tried = RefCell::new(vec![]);
            let cancel = AtomicBool::new(false);
            let computer = Computer {
                programs: &|_| found.to_vec(),
                run: &|with, deck, pdf, work, cancel| {
                    tried.borrow_mut().push(with);
                    assert!(std::fs::read_dir(work)?.next().is_none(), "the folder to work in isn't empty");
                    assert!(deck.file_name().unwrap().to_str().unwrap().starts_with("deck-"));
                    run(with, deck, pdf, work, cancel)
                },
                pages: &pages,
                live: &|| live,
            };
            let made = slides(src, &self.folder(), &computer, &cancel)
                .map(|slides| (slides.pdf.file_name().unwrap().to_string_lossy().into_owned(), pages(&slides.pdf).unwrap()));
            assert!(!self.folder().exists(), "files were left behind");
            (tried.into_inner(), made)
        }
    }

    /// In these tests a PDF is its first line and its number of pages.
    fn pages(pdf: &Path) -> anyhow::Result<u32> {
        Ok(std::fs::read_to_string(pdf)?.trim_start_matches("%PDF-").parse()?)
    }

    fn writes(pages: u32) -> impl Fn(DeckConverter, &Path, &Path, &Path, &AtomicBool) -> anyhow::Result<()> {
        move |_, _, pdf, _, _| Ok(std::fs::write(pdf, format!("%PDF-{pages}"))?)
    }

    #[test]
    fn presentations_are_told_apart_by_name() {
        for name in ["a.pptx", "a.PPSX", "a.odp", "a.ppt", "A.Pps"] {
            assert!(takes(Path::new(name)) && !only_as_pdf(Path::new(name)), "{name}");
        }
        for name in ["a.pptm", "a.ppsm", "a.POTM", "a.key"] {
            assert!(only_as_pdf(Path::new(name)) && !takes(Path::new(name)), "{name}");
        }
        assert!(["a.pdf", "a.docx", "ppt", "a"].iter().all(|name| !takes(Path::new(name)) && !only_as_pdf(Path::new(name))));
    }

    #[test]
    fn a_presentation_becomes_a_pdf_of_its_own_name() {
        let bench = Bench::new();
        let deck = bench.deck("Sunday 1.pptx", &[true, true]);
        let (tried, made) = bench.slides(&deck, &[PowerPoint, LibreOffice], false, &writes(2));
        assert_eq!((tried, made.unwrap()), (vec![PowerPoint], ("Sunday 1.pdf".into(), 2)));
        let old = bench.file("Old.PPT", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1 slides");
        assert_eq!(bench.slides(&old, &[LibreOffice], false, &writes(7)).1.unwrap(), ("Old.pdf".into(), 7));
    }

    #[test]
    fn the_next_program_is_tried_when_one_fails() {
        let bench = Bench::new();
        let deck = bench.deck("a.pptx", &[true]);
        let both = [PowerPoint, LibreOffice];
        let first_fails = |with, deck: &Path, pdf: &Path, work: &Path, cancel: &AtomicBool| match with {
            PowerPoint => {
                std::fs::write(pdf, "%PDF-9")?;
                bail!("it closed")
            }
            LibreOffice => writes(1)(with, deck, pdf, work, cancel),
        };
        let (tried, made) = bench.slides(&deck, &both, false, &first_fails);
        assert_eq!((tried, made.unwrap().1), (both.to_vec(), 1));
        let (tried, made) = bench.slides(&deck, &both, false, &|_, _, _, _, _| bail!("it closed"));
        assert!(tried == both && matches!(made, Err(Problem::Failed(_))));
        let late = |_, _: &Path, _: &Path, _: &Path, _: &AtomicBool| Err(std::io::Error::from(ErrorKind::TimedOut)).context("it hangs");
        assert!(matches!(bench.slides(&deck, &both, false, &late).1, Err(Problem::TookTooLong)));
        let asks = |_, _: &Path, _: &Path, _: &Path, _: &AtomicBool| Err(std::io::Error::from(ErrorKind::ResourceBusy)).context("it asks");
        assert!(matches!(bench.slides(&deck, &[PowerPoint], false, &asks).1, Err(Problem::PowerPointAsks)));
        let (tried, made) = bench.slides(&deck, &both, false, &|with, deck, pdf, work, cancel| match with {
            PowerPoint => asks(with, deck, pdf, work, cancel),
            LibreOffice => writes(1)(with, deck, pdf, work, cancel),
        });
        assert!(tried == both && made.is_ok());
        let made = bench.slides(&deck, &both, false, &|with, deck, pdf, work, cancel| match with {
            PowerPoint => asks(with, deck, pdf, work, cancel),
            LibreOffice => bail!("it failed"),
        }).1;
        assert!(matches!(made, Err(Problem::PowerPointAsks)));
        for trouble in [PowerPointTrouble::NotAllowed, PowerPointTrouble::DidntOpen, PowerPointTrouble::Gone] {
            let made = bench.slides(&deck, &both, false, &|with, _, _, _, _| match with {
                PowerPoint => Err(anyhow!("it said no").context(trouble)),
                LibreOffice => bail!("it failed"),
            }).1;
            assert!(matches!(made, Err(Problem::PowerPoint(told)) if told == trouble));
        }
    }

    #[test]
    fn a_slide_show_is_handed_on_as_a_presentation() {
        let bench = Bench::new();
        let handed = |src: &Path| {
            let ext = RefCell::new(String::new());
            let run = |with, deck: &Path, pdf: &Path, work: &Path, cancel: &AtomicBool| {
                *ext.borrow_mut() = extension(deck);
                writes(1)(with, deck, pdf, work, cancel)
            };
            assert!(bench.slides(src, &[PowerPoint], false, &run).1.is_ok());
            ext.into_inner()
        };
        assert_eq!(handed(&bench.deck("a.PPSX", &[true])), "pptx");
        assert_eq!(handed(&bench.file("a.pps", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")), "ppt");
    }

    #[test]
    fn powerpoint_never_starts_while_live() {
        let bench = Bench::new();
        let deck = bench.deck("a.pptx", &[true]);
        let (tried, made) = bench.slides(&deck, &[PowerPoint, LibreOffice], true, &writes(1));
        assert!(tried == [LibreOffice] && made.is_ok());
        let (tried, made) = bench.slides(&deck, &[PowerPoint], true, &writes(1));
        assert!(tried.is_empty() && matches!(made, Err(Problem::PowerPointWaits)));
        assert!(matches!(bench.slides(&deck, &[LibreOffice, PowerPoint], true, &|_, _, _, _, _| bail!("no")).1, Err(Problem::Failed(_))));
        assert!(matches!(bench.slides(&deck, &[], true, &writes(1)).1, Err(Problem::NoProgram)));
    }

    #[test]
    fn cancelled_nothing_more_is_tried() {
        let bench = Bench::new();
        let deck = bench.deck("a.pptx", &[true]);
        for fails in [true, false] {
            let (tried, made) = bench.slides(&deck, &[PowerPoint, LibreOffice], false, &|_, _, pdf, _, cancel| {
                std::fs::write(pdf, "%PDF-1")?;
                cancel.store(true, Ordering::Relaxed);
                if fails { bail!("cancelled") } else { Ok(()) }
            });
            assert!(tried == [PowerPoint] && matches!(made, Err(Problem::Cancelled)), "{fails}");
        }
    }

    #[test]
    fn only_a_whole_pdf_is_a_success() {
        let bench = Bench::new();
        let deck = bench.deck("a.pptx", &[true, false, true]);
        let made = |deck: &Path, pages| bench.slides(deck, &[LibreOffice], false, &writes(pages)).1;
        // The slides that show, or the hidden one too.
        assert!(made(&deck, 2).is_ok() && made(&deck, 3).is_ok());
        assert!(matches!(made(&deck, 1), Err(Problem::Failed(_))) && matches!(made(&deck, 4), Err(Problem::Failed(_))));
        assert!(matches!(made(&deck, 0), Err(Problem::NoSlides)));
        let old = bench.file("a.pps", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
        assert!(made(&old, MAX_PAGES).is_ok() && matches!(made(&old, MAX_PAGES + 1), Err(Problem::Failed(_))));
        let wrote = |bytes: &'static [u8]| bench.slides(&deck, &[LibreOffice], false, &move |_, _, pdf, _, _| Ok(std::fs::write(pdf, bytes)?)).1;
        assert!(matches!(wrote(b""), Err(Problem::Failed(_))) && matches!(wrote(b"PK\x03\x04"), Err(Problem::Failed(_))));
        assert!(matches!(bench.slides(&deck, &[LibreOffice], false, &|_, _, _, _, _| Ok(())).1, Err(Problem::Failed(_))));
    }

    #[test]
    fn a_file_that_isnt_what_its_name_says_starts_no_program() {
        let bench = Bench::new();
        let refused = |src: &Path| {
            let (tried, made) = bench.slides(src, &[LibreOffice], false, &writes(1));
            assert!(tried.is_empty(), "{}", src.display());
            made.unwrap_err()
        };
        const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
        assert!(matches!(refused(&bench.file("a.pptx", OLE)), Problem::Failed(_)));
        let locked = [OLE, &"EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        assert!(matches!(refused(&bench.file("locked.pptx", &locked)), Problem::Locked));
        assert!(matches!(refused(&bench.file("a.ppt", b"PK\x03\x04")), Problem::Failed(_)));
        assert!(matches!(refused(&bench.file("b.odp", b"PK\x03\x04 not a zip")), Problem::Failed(_)));
        assert!(matches!(refused(&bench.file("empty.pptx", b"")), Problem::Failed(_)));
        assert!(matches!(refused(&bench.0.join("gone.pptx")), Problem::Disk(_)));
        assert!(matches!(refused(&bench.deck("none.pptx", &[])), Problem::NoSlides));
        assert!(matches!(refused(&bench.deck("many.pptx", &[true; MAX_PAGES as usize + 1])), Problem::TooManySlides));
        let huge = bench.file("huge.ppt", OLE);
        File::options().write(true).open(&huge).unwrap().set_len(MAX_SIZE + 1).unwrap();
        assert!(matches!(refused(&huge), Problem::TooLarge));
    }

    #[test]
    fn an_open_document_written_in_one_go_is_taken_and_its_outside_links_are_cut() {
        let bench = Bench::new();
        let write = |parts: &[(&str, &str)]| {
            let mut zip = zip::ZipWriter::new_stream(File::create(bench.0.join("a.odp")).unwrap());
            for (name, text) in parts {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            bench.0.join("a.odp")
        };
        let linked = write(&[("mimetype", OPEN_DOCUMENT), ("content.xml", r#"<a href="http://a"/>"#), ("META-INF/manifest.xml", "<m/>")]);
        let (_, made) = bench.slides(&linked, &[LibreOffice], false, &|with, deck, pdf, work, cancel| {
            let mut zip = ZipArchive::new(File::open(deck)?)?;
            let names: Vec<_> = (0..zip.len()).map(|i| zip.by_index_raw(i).unwrap().name().unwrap().into_owned()).collect();
            assert_eq!(names, ["mimetype", "content.xml", "META-INF/manifest.xml"]);
            assert_eq!(std::io::read_to_string(zip.by_name("content.xml")?)?, r#"<a href=""/>"#);
            writes(3)(with, deck, pdf, work, cancel)
        });
        assert_eq!(made.unwrap().1, 3);
        const OTHER: &str = "application/vnd.oasis.opendocument.text";
        for other in [&[("[Content_Types].xml", "<a/>"), ("ppt/presentation.xml", "<a/>")][..], &[("mimetype", OTHER), ("content.xml", "<a/>")]] {
            let (tried, made) = bench.slides(&write(other), &[LibreOffice], false, &writes(1));
            assert!(tried.is_empty() && matches!(made, Err(Problem::Failed(_))), "{other:?}");
        }
        let locked = write(&[("content.xml", "\u{1}"), ("META-INF/manifest.xml", "<m:encryption-data/>")]);
        let (tried, made) = bench.slides(&locked, &[LibreOffice], false, &writes(1));
        assert!(tried.is_empty() && matches!(made, Err(Problem::Locked)));
    }

    #[test]
    fn a_locked_file_no_program_takes_is_told_as_that() {
        let bench = Bench::new();
        let user = |token: &[u8]| [b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".as_slice(), &[0; 504], b"\0\0\xf6\x0f\x1d\0\0\0\x14\0\0\0", token, &[0; 48]].concat();
        let (locked, open) = (bench.file("a.ppt", &user(b"\xdf\xc4\xd1\xf3")), bench.file("b.ppt", &user(b"\x5f\xc0\x91\xe3")));
        let fails = |src: &Path| bench.slides(src, &[LibreOffice], false, &|_, _, _, _, _| bail!("it can't open it")).1.unwrap_err();
        assert!(matches!(fails(&locked), Problem::Locked) && matches!(fails(&open), Problem::Failed(_)));
        assert!(bench.slides(&locked, &[LibreOffice], false, &writes(1)).1.is_ok(), "locked against changes alone");
        for live in [true, false] {
            let (tried, made) = bench.slides(&locked, &[PowerPoint], live, &writes(1));
            assert!(tried.is_empty() && matches!(made, Err(Problem::Locked)), "PowerPoint takes none");
        }
        let deck = bench.deck("c.pptx", &[true]);
        assert!(matches!(fails(&deck), Problem::Failed(_)));
        let main = bench.0.join("c.pptx-src/ppt/presentation.xml");
        let text = std::fs::read_to_string(&main).unwrap().replace("</p:presentation>", "<p:modifyVerifier spinCount=\"1\"/></p:presentation>");
        std::fs::write(&main, text).unwrap();
        crate::backup::zip_dir(&bench.0.join("c.pptx-src"), false, &deck).unwrap();
        assert!(matches!(fails(&deck), Problem::Locked));
    }

    #[test]
    fn what_a_dead_run_left_is_cleared() {
        let bench = Bench::new();
        clear(&bench.folder());
        std::fs::create_dir_all(bench.folder().join("1-0/work-0")).unwrap();
        std::fs::write(bench.folder().join("1-0/deck.pptx"), "slides").unwrap();
        clear(&bench.folder());
        assert!(!bench.folder().exists());
    }
}
