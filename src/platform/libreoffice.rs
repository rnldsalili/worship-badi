//! LibreOffice, run without a window and with a profile of its own, so it works beside one the operator has open.
use super::job::Job;
use anyhow::{Context as _, Result, bail};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(120);
const FLATPAK_APP: &str = "org.libreoffice.LibreOffice";

/// The private profile's. LibreOffice fetches what a deck links to on the web, and `BlockUntrustedRefererLinks` misses some
/// (7.4: slide backgrounds, linked sheets, OpenDocument pictures), so web addresses also go to a proxy that isn't there.
/// `DisableActiveContent` stays off: it takes the charts away.
const SETTINGS: [(&str, &str, &str); 8] = [
    ("org.openoffice.Office.Common/Security/Scripting", "BlockUntrustedRefererLinks", "true"),
    ("org.openoffice.Office.Common/Security/Scripting", "DisableMacrosExecution", "true"),
    ("org.openoffice.Inet/Settings", "ooInetProxyType", "2"),
    ("org.openoffice.Inet/Settings", "ooInetHTTPProxyName", "127.0.0.1"),
    ("org.openoffice.Inet/Settings", "ooInetHTTPProxyPort", "9"),
    ("org.openoffice.Inet/Settings", "ooInetHTTPSProxyName", "127.0.0.1"),
    ("org.openoffice.Inet/Settings", "ooInetHTTPSProxyPort", "9"),
    ("org.openoffice.Inet/Settings", "ooInetNoProxy", ""),
];

/// `soffice`, or `flatpak` where LibreOffice is a Flatpak.
pub fn find() -> Option<PathBuf> {
    super::find_office()
}

/// `work` is an empty private folder; what is left in it is the caller's to delete. `deck` is a private copy already.
pub fn convert(deck: &Path, pdf: &Path, work: &Path, cancel: &AtomicBool) -> Result<()> {
    let office = find().context("LibreOffice isn't installed on this computer")?;
    convert_with(&office, deck, pdf, work, cancel, LIMIT)
}

fn convert_with(office: &Path, deck: &Path, pdf: &Path, work: &Path, cancel: &AtomicBool, limit: Duration) -> Result<()> {
    let until = Instant::now() + limit;
    let work = std::path::absolute(work)?;
    let extension = deck.extension().and_then(|e| e.to_str()).context("the file's name has no extension")?;
    let copy = format!("deck.{}", extension.to_ascii_lowercase());
    for dir in ["profile/user", "out", "tmp"] {
        std::fs::create_dir_all(work.join(dir))?;
    }
    std::fs::write(work.join("profile/user/registrymodifications.xcu"), settings())?;
    // A Flatpak sees nothing but `work`. Not every drive can give a file a second name.
    std::fs::hard_link(deck, work.join(&copy))
        .or_else(|e| match e.kind() {
            // Copying a file onto its other name would empty it.
            std::io::ErrorKind::AlreadyExists => Err(e),
            _ => std::fs::copy(deck, work.join(&copy)).map(drop),
        })
        .with_context(|| format!("can't copy {}", deck.display()))?;
    let tmp = work.join("tmp");
    let mut env: Vec<_> = ["TMPDIR", "TMP", "TEMP"].map(|name| (name, tmp.as_os_str())).into();
    // Without a window it would draw as on Linux, and find none of the Mac's fonts.
    if cfg!(target_os = "macos") {
        env.push(("SAL_USE_VCLPLUGIN", "osx".as_ref()));
    }
    // Without one it hangs on a path with letters its fallback lacks.
    if cfg!(target_os = "linux") && !utf8_locale(|name| std::env::var(name).ok()) {
        env.push(("LC_ALL", "C.UTF-8".as_ref()));
    }
    let (status, errors) = Job::start(office, &args(office, &work, &copy)?, &work, &env)?.wait(until, cancel)?;
    let made = work.join("out/deck.pdf");
    // It also ends with 0 when it wrote nothing.
    if !status.success() || !made.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        bail!("LibreOffice made no PDF ({status}): {}", said(&errors));
    }
    if std::fs::rename(&made, pdf).is_err() {
        std::fs::copy(&made, pdf).with_context(|| format!("can't write {}", pdf.display()))?;
    }
    Ok(())
}

fn args(office: &Path, work: &Path, copy: &str) -> Result<Vec<OsString>> {
    let mut args: Vec<OsString> = vec![];
    if office.ends_with("flatpak") {
        args.extend(["run", "--die-with-parent", "--sandbox", "--unshare=network"].map(OsString::from));
        // With it every copy is one, whatever its profile: this one would take over the operator's and close it.
        args.push("--unset-env=LIBO_FLATPAK".into());
        for option in ["--filesystem=", "--cwd="] {
            let mut option = OsString::from(option);
            option.push(work);
            args.push(option);
        }
        args.push(FLATPAK_APP.into());
    }
    args.push(format!("-env:UserInstallation={}", file_url(&work.join("profile"))?).into());
    args.extend(["--headless", "--norestore", "--nologo", "--nodefault", "--nolockcheck"].map(OsString::from));
    args.extend(["--convert-to", "pdf:impress_pdf_Export", "--outdir", "out", copy].map(OsString::from));
    Ok(args)
}

fn utf8_locale(var: impl Fn(&str) -> Option<String>) -> bool {
    let set = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| var(name).filter(|value| !value.is_empty()));
    set.is_some_and(|value| value.to_ascii_lowercase().replace('-', "").contains("utf8"))
}

fn file_url(path: &Path) -> Result<String> {
    let url = url::Url::from_file_path(path).ok().with_context(|| format!("{} isn't a whole path", path.display()))?;
    // LibreOffice would read `$` as the start of a variable.
    Ok(url.as_str().replace('$', "%24"))
}

fn settings() -> String {
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<oor:items xmlns:oor=\"http://openoffice.org/2001/registry\" ",
        "xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n",
    ));
    for (path, name, value) in SETTINGS {
        xml += &format!("<item oor:path=\"/{path}\"><prop oor:name=\"{name}\" oor:op=\"fuse\"><value>{value}</value></prop></item>\n");
    }
    xml + "</oor:items>\n"
}

/// Its own words for what went wrong, without the warnings of the libraries it uses.
fn said(errors: &str) -> String {
    let lines = || errors.lines().map(str::trim).filter(|l| !l.is_empty());
    let line = lines().find(|l| l.starts_with("Error")).or_else(|| lines().next_back()).unwrap_or("it gave no reason");
    line.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::super::job::LAST_BREATH;
    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("wb-office-{}-{name}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("work")).unwrap();
        Scratch(dir)
    }

    #[cfg(unix)]
    const ROOT: &str = "/";
    #[cfg(windows)]
    const ROOT: &str = "C:\\";

    #[test]
    fn the_profile_is_a_whole_file_url() {
        let url = |path: &str| file_url(&Path::new(ROOT).join(path)).unwrap();
        let root = if ROOT == "/" { "file:///" } else { "file:///C:/" };
        assert_eq!(url("a b/Señor 한"), format!("{root}a%20b/Se%C3%B1or%20%ED%95%9C"));
        assert_eq!(url("100%/$HOME/#1?"), format!("{root}100%25/%24HOME/%231%3F"));
        assert!(file_url(Path::new("work/profile")).is_err());
    }

    #[test]
    fn the_command_keeps_the_profile_private_and_names_no_other_path() {
        let work = Path::new(ROOT).join("Señor");
        let own = args(Path::new("soffice"), &work, "deck.pptx").unwrap();
        assert!(own[0].to_str().unwrap().starts_with("-env:UserInstallation=file:///") && own[0].to_str().unwrap().ends_with("/profile"));
        let rest = "--headless --norestore --nologo --nodefault --nolockcheck --convert-to pdf:impress_pdf_Export --outdir out deck.pptx";
        assert_eq!(own[1..], rest.split(' ').map(OsString::from).collect::<Vec<_>>());
        let flatpak = args(Path::new("/usr/bin/flatpak"), &work, "deck.pptx").unwrap();
        let (before, after) = flatpak.split_at(flatpak.len() - own.len());
        assert_eq!(after, own);
        assert_eq!((before[0].to_str(), before.last().unwrap().to_str()), (Some("run"), Some(FLATPAK_APP)));
        assert!(["--sandbox", "--unshare=network", "--unset-env=LIBO_FLATPAK"].iter().all(|o| before.contains(&o.into())));
        assert!(before.contains(&format!("--filesystem={}", work.display()).into()));
    }

    #[test]
    fn the_settings_block_links_macros_and_the_web() {
        let xml = settings();
        let mut reader = quick_xml::Reader::from_str(&xml);
        while !matches!(reader.read_event().unwrap(), quick_xml::events::Event::Eof) {}
        let set = |path: &str, name: &str, value: &str| {
            xml.contains(&format!(r#"oor:path="/{path}"><prop oor:name="{name}" oor:op="fuse"><value>{value}</value>"#))
        };
        assert!(set("org.openoffice.Office.Common/Security/Scripting", "BlockUntrustedRefererLinks", "true"));
        assert!(set("org.openoffice.Office.Common/Security/Scripting", "DisableMacrosExecution", "true"));
        assert!(set("org.openoffice.Inet/Settings", "ooInetProxyType", "2"));
        assert!(set("org.openoffice.Inet/Settings", "ooInetNoProxy", ""));
        assert!(!xml.contains("DisableActiveContent"), "it takes charts off the slides");
    }

    #[test]
    fn a_locale_without_utf8_is_noticed() {
        let seen = |set: &[(&str, &str)]| utf8_locale(|name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()));
        assert!(seen(&[("LANG", "es_PH.UTF-8")]) && seen(&[("LC_ALL", ""), ("LC_CTYPE", "C.utf8"), ("LANG", "C")]));
        assert!(!seen(&[]) && !seen(&[("LANG", "C")]) && !seen(&[("LC_ALL", "POSIX"), ("LANG", "en_US.UTF-8")]));
    }

    #[test]
    fn its_own_words_come_before_a_librarys() {
        assert_eq!(said("Warning: failed to launch javaldx\nError: source file could not be loaded\nmore\n"), "Error: source file could not be loaded");
        assert_eq!(said("one\n two \n\n"), "two");
        assert_eq!(said(" \n"), "it gave no reason");
    }

    #[cfg(unix)]
    fn stand_in(dir: &Scratch, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.0.join("soffice");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_deck_goes_in_without_a_second_copy_and_its_pdf_comes_out() {
        let dir = scratch("made");
        let (deck, pdf, work) = (dir.0.join("Señor's $deck 한.PPTX"), dir.0.join("made.pdf"), dir.0.join("work"));
        std::fs::write(&deck, "slides").unwrap();
        let convert = |office: &Path| convert_with(office, &deck, &pdf, &work, &AtomicBool::new(false), LIMIT);
        let good = stand_in(&dir, r#"for deck; do :; done; { cat "$deck"; pwd; echo "$TMPDIR"; } > "out/${deck%.*}.pdf""#);
        convert(&good).unwrap();
        let real = work.canonicalize().unwrap();
        let seen = std::fs::read_to_string(&pdf).unwrap();
        assert!(seen.starts_with("slides") && seen.contains(&format!("{}\n", real.display())), "{seen}");
        assert!(seen.trim_end().ends_with("work/tmp"), "{seen}");
        assert_eq!(std::os::unix::fs::MetadataExt::nlink(&deck.metadata().unwrap()), 2);
        assert!(work.join("profile/user/registrymodifications.xcu").is_file());
        for body in ["echo 'Error: source file could not be loaded' >&2", "echo 'Error: source file could not be loaded' >&2; exit 1"] {
            _ = (std::fs::remove_file(&pdf), std::fs::remove_file(work.join("deck.pptx")));
            let e = convert(&stand_in(&dir, body)).unwrap_err();
            assert!(format!("{e:#}").contains("source file could not be loaded"), "{e:#}");
            assert!(!pdf.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn nothing_runs_on_after_a_cancel_the_time_limit_or_the_end() {
        let dir = scratch("stop");
        let (deck, pdf, work) = (dir.0.join("deck.odp"), dir.0.join("made.pdf"), dir.0.join("work"));
        std::fs::write(&deck, "slides").unwrap();
        // As LibreOffice does: the launcher waits for the program itself, which wouldn't notice it die.
        let hang = stand_in(&dir, "sleep 60 & wait");
        let started = Instant::now();
        let again = || std::fs::remove_file(work.join("deck.odp")).unwrap();
        let e = convert_with(&hang, &deck, &pdf, &work, &AtomicBool::new(false), Duration::from_millis(500)).unwrap_err();
        assert!(crate::deck::is_io(&e, std::io::ErrorKind::TimedOut), "{e:#}");
        again();
        let cancel = AtomicBool::new(false);
        let e = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            convert_with(&hang, &deck, &pdf, &work, &cancel, LIMIT).unwrap_err()
        });
        assert!(format!("{e:#}").contains("cancelled"), "{e:#}");
        again();
        let leaves = stand_in(&dir, "sleep 60 & echo pdf > out/deck.pdf");
        convert_with(&leaves, &deck, &pdf, &work, &AtomicBool::new(false), LIMIT).unwrap();
        assert!(started.elapsed() < LAST_BREATH, "one of them ran on");
    }

    #[cfg(windows)]
    #[test]
    fn nothing_runs_on_after_the_time_limit_or_the_end() {
        let dir = scratch("stop");
        let shell = std::env::var_os("ComSpec").map(PathBuf::from).unwrap();
        for (line, ends, limit) in [("ping -n 60 127.0.0.1", false, 1), ("start /b ping -n 60 127.0.0.1", true, 30)] {
            let job = Job::start(&shell, &["/c".into(), line.into()], &dir.0, &[]).unwrap();
            let started = Instant::now();
            let ended = job.wait(started + Duration::from_secs(limit), &AtomicBool::new(false));
            assert_eq!(ended.is_ok(), ends, "{line}");
            assert!(started.elapsed() < LAST_BREATH, "one of them ran on: {line}");
        }
    }

    /// `cargo test --bin worship-badi libreoffice_converts -- --ignored`, with `SOFFICE=<path>` when it isn't installed.
    #[test]
    #[ignore = "needs LibreOffice"]
    fn libreoffice_converts_a_real_deck_and_stops_when_told() {
        let office = std::env::var_os("SOFFICE").map(PathBuf::from).or_else(find).expect("LibreOffice isn't installed and SOFFICE isn't set");
        let dir = scratch("Señor's real 한");
        let deck = dir.0.join("deck.odp");
        let kind = "application/vnd.oasis.opendocument.presentation";
        let names = concat!(
            r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
            r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
            r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
            r#"xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" "#,
            r#"xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
            r#"xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0""#,
        );
        let style = concat!(
            r#"<office:automatic-styles><style:style style:name="T" style:family="text">"#,
            r#"<style:text-properties fo:font-family="Georgia"/></style:style></office:automatic-styles>"#,
        );
        let pages = concat!(
            r#"<draw:page draw:name="p" draw:master-page-name="D"><draw:frame svg:width="9cm" svg:height="3cm"><draw:text-box>"#,
            r#"<text:p><text:span text:style-name="T">Grace</text:span></text:p></draw:text-box></draw:frame></draw:page>"#,
        )
        .repeat(3);
        let body = format!("<office:body><office:presentation>{pages}</office:presentation></office:body>");
        let content = format!(r#"<office:document-content {names} office:version="1.3">{style}{body}</office:document-content>"#);
        let entry = |path: &str, kind: &str| format!(r#"<m:file-entry m:full-path="{path}" m:media-type="{kind}"/>"#);
        let manifest = format!(
            r#"<m:manifest xmlns:m="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0">{}{}</m:manifest>"#,
            entry("/", kind),
            entry("content.xml", "text/xml")
        );
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&deck).unwrap());
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, text) in [("mimetype", kind), ("content.xml", &content), ("META-INF/manifest.xml", &manifest)] {
            zip.start_file(name, stored).unwrap();
            std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let (pdf, work, before) = (dir.0.join("made.pdf"), dir.0.join("work"), std::fs::read(&deck).unwrap());
        for turn in ["first", "second"] {
            let started = Instant::now();
            convert_with(&office, &deck, &pdf, &work, &AtomicBool::new(false), LIMIT).unwrap();
            eprintln!("{turn}: {:?}", started.elapsed());
            std::fs::remove_file(work.join("deck.odp")).unwrap();
        }
        assert_eq!(std::fs::read(&deck).unwrap(), before);
        let made = std::fs::read(&pdf).unwrap();
        assert!(made.starts_with(b"%PDF"));
        assert!(!cfg!(target_os = "macos") || made.windows(7).any(|w| w == b"Georgia"), "the Mac's fonts are missing");
        _ = std::fs::remove_dir_all(&work);
        for wait in [50, 150] {
            let started = Instant::now();
            let e = convert_with(&office, &deck, &pdf, &work, &AtomicBool::new(false), Duration::from_millis(wait)).unwrap_err();
            assert!(crate::deck::is_io(&e, std::io::ErrorKind::TimedOut), "{e:#}");
            assert!(started.elapsed() < Duration::from_secs(3), "stopped only after {:?}", started.elapsed());
            std::fs::remove_dir_all(&work).unwrap();
        }
    }}
