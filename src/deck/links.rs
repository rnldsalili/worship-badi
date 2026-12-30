//! What a presentation links to outside itself (pictures, sheets, videos on the web or a server) is cut before a program
//! opens it, which would fetch it. What a reader would click stays. A slide show is made a presentation on the way.
use super::Problem;
use anyhow::{Context as _, Result, bail};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, ResolveResult};
use quick_xml::{NsReader, XmlVersion};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Nowhere. PowerPoint writes it too, for a sound or video it has no file outside for.
const NOWHERE: &str = "NULL";
/// Instead of a drawing or video that names something outside.
const NOTHING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#;
/// In the list of what each part is. PowerPoint on a Mac shows a slide show at once, and won't open one named otherwise.
const SHOW: &str = "presentationml.slideshow.main+xml";
const PRESENTATION: &str = "presentationml.presentation.main+xml";
/// The most one part with links may unpack to, as it is read whole.
const MAX_PART: u64 = 64 << 20;
/// How far LibreOffice looks into a file for what tells that it is an SVG.
const HEAD: u64 = 2048;

/// `deck` has passed `backup::checked`; it is written again only when there is something to cut. Its name doesn't tell
/// what a program takes it for, so the links of both kinds of presentation are cut.
pub fn cut(deck: &Path, cancel: &AtomicBool) -> Result<(), Problem> {
    let new = deck.with_extension("cut");
    let written = Parts::open(deck, cancel).and_then(|mut parts| {
        let cut = parts.cut()?;
        if cut.is_empty() && parts.has_one_list(deck)? {
            return Ok(false);
        }
        write(&mut parts.zip, &cut, &new).context("can't write the copy without its links")?;
        Ok(true)
    });
    match written {
        _ if cancel.load(Ordering::Relaxed) => Err(Problem::Cancelled),
        Ok(true) => std::fs::rename(&new, deck).context("can't replace the copy").map_err(Problem::Disk),
        Ok(false) => Ok(()),
        Err(e) if e.chain().any(|e| e.downcast_ref::<std::io::Error>().is_some_and(|e| e.raw_os_error().is_some())) => Err(Problem::Disk(e)),
        Err(e) => Err(Problem::Failed(e)),
    }
}

fn write<R: Read + Seek>(zip: &mut ZipArchive<R>, cut: &HashMap<usize, String>, to: &Path) -> Result<()> {
    let mut out = ZipWriter::new(BufWriter::new(File::create(to)?));
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        match cut.get(&i) {
            Some(xml) => {
                out.start_file(entry.name()?, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated))?;
                std::io::Write::write_all(&mut out, xml.as_bytes())?;
            }
            None => out.raw_copy_file(entry)?,
        }
    }
    out.finish()?.into_inner().map_err(|e| e.into_error())?;
    Ok(())
}

struct Parts<'a> {
    zip: ZipArchive<BufReader<File>>,
    /// In small letters, as Windows doesn't tell `A` from `a`.
    names: Vec<String>,
    at: HashMap<String, usize>,
    cancel: &'a AtomicBool,
}

impl<'a> Parts<'a> {
    fn open(deck: &Path, cancel: &'a AtomicBool) -> Result<Self> {
        let mut zip = ZipArchive::new(BufReader::new(File::open(deck)?)).context("not a readable zip file")?;
        let mut names = vec![];
        for i in 0..zip.len() {
            names.push(zip.by_index_raw(i)?.name()?.to_lowercase().replace('\\', "/"));
        }
        let at: HashMap<_, _> = names.iter().cloned().zip(0..).collect();
        if zip.has_duplicate_names() || at.len() < names.len() {
            bail!("two of its parts have the same name");
        }
        if names.iter().any(|name| name.ends_with(".piece")) {
            bail!("its parts are in pieces");
        }
        Ok(Self { zip, names, at, cancel })
    }

    /// Whether the end of the file is the end of the one list of parts read here: a program could find another.
    fn has_one_list(&self, deck: &Path) -> Result<bool> {
        let mut file = File::open(deck)?;
        let size = file.seek(SeekFrom::End(-22))? + 22;
        let mut end = [0; 22];
        file.read_exact(&mut end)?;
        let number = |at: usize| u64::from(u32::from_le_bytes([end[at], end[at + 1], end[at + 2], end[at + 3]]));
        let (parts, length, start) = (u16::from_le_bytes([end[10], end[11]]), number(12), number(16));
        Ok(end.starts_with(b"PK\x05\x06")
            && end.ends_with(&[0, 0])
            && usize::from(parts) == self.zip.len()
            && start == self.zip.central_directory_start()
            && start + length + 22 == size)
    }

    fn cut(&mut self) -> Result<HashMap<usize, String>> {
        let (mut cut, mut gone) = (HashMap::new(), HashSet::new());
        for i in 0..self.names.len() {
            if self.loads_from_outside(i)? {
                cut.insert(i, NOTHING.to_owned());
                gone.insert(self.names[i].clone());
            }
        }
        for i in 0..self.names.len() {
            let new = if self.names[i].ends_with(".rels") { self.relationships(i, &gone) } else { self.open_document(i) };
            if let Some(xml) = new.with_context(|| format!("can't read {}", self.names[i]))? {
                cut.insert(i, xml);
            }
        }
        if let Some(&i) = self.at.get("[content_types].xml")
            && !cut.contains_key(&i)
            && let Ok(kinds) = self.text(i)
            && kinds.contains(SHOW)
        {
            cut.insert(i, kinds.replace(SHOW, PRESENTATION));
        }
        Ok(cut)
    }

    fn bytes(&mut self, i: usize, most: u64) -> Result<Vec<u8>> {
        let mut bytes = vec![];
        self.zip.by_index(i)?.take(most).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn text(&mut self, i: usize) -> Result<String> {
        let mut bytes = self.bytes(i, MAX_PART + 1)?;
        if bytes.len() as u64 > MAX_PART {
            bail!("one of its parts is too large");
        }
        if bytes.starts_with("\u{feff}".as_bytes()) {
            bytes.drain(..3);
        }
        String::from_utf8(bytes).context("one of its parts isn't UTF-8")
    }

    /// Whether a part is an SVG, or a list of videos to play, that names something outside. What it is called doesn't tell.
    fn loads_from_outside(&mut self, i: usize) -> Result<bool> {
        let name = &self.names[i];
        if open_document_part(name) || name.ends_with('/') {
            return Ok(false);
        }
        let (svg, rels) = (name.ends_with(".svg") || name.ends_with(".svgz"), name.ends_with(".rels"));
        let packed = self.bytes(i, HEAD)?;
        let zipped = packed.starts_with(b"\x1f\x8b");
        let head = if zipped { unzipped(&packed, HEAD) } else { packed };
        let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
        let head = head.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        if !head.starts_with('<') {
            return Ok(["#extm3u", "[playlist]", "[reference]", "rtsptext", "v=0"].iter().any(|list| head.starts_with(list)));
        }
        if ["<mpd", "<smoothstreamingmedia", "<smil", "<asx"].iter().any(|list| head.contains(list)) {
            return Ok(true);
        }
        if !svg && !head.contains("<svg") {
            return Ok(false);
        }
        if rels {
            bail!("its relationships are a drawing");
        }
        let mut all = self.bytes(i, MAX_PART + 1)?;
        if zipped {
            all = unzipped(&all, MAX_PART + 1);
        }
        if all.len() as u64 > MAX_PART {
            return Ok(true);
        }
        let outside = drawing_names_outside(&String::from_utf8_lossy(&all), self.cancel);
        if self.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        Ok(outside.unwrap_or(true))
    }

    /// Those to what is cut are cut too: PowerPoint keeps a PNG beside each SVG, which is shown instead.
    fn relationships(&mut self, i: usize, gone: &HashSet<String>) -> Result<Option<String>> {
        let rels = self.text(i)?;
        let (names, cancel) = (self.names[i].clone(), self.cancel);
        let (folder, file) = names.rsplit_once("_rels/").unwrap_or(("", ""));
        let gone = |target: &str| {
            let part = deck_url(&format!("/{folder}")).and_then(|url| Ok(undo_percents(url.join(target)?.path())));
            part.is_ok_and(|part| gone.contains(&part.to_lowercase()[1..]))
        };
        // Whatever a hyperlink says it is, a picture may use it too.
        let clickable = relationships(&rels, &|_| false, &gone, cancel)? != relationships(&rels, &|_| true, &gone, cancel)?;
        let owner = file.strip_suffix(".rels").filter(|_| clickable).and_then(|file| self.at.get(&format!("{folder}{file}")).copied());
        let loaded = owner.and_then(|owner| loaded_ids(&self.text(owner).ok()?, cancel).ok());
        relationships(&rels, &|id| loaded.as_ref().is_none_or(|ids| ids.contains(id)), &gone, cancel)
    }

    fn open_document(&mut self, i: usize) -> Result<Option<String>> {
        if !open_document_part(&self.names[i]) {
            return Ok(None);
        }
        let xml = self.text(i)?;
        if self.names[i].ends_with("settings.xml") {
            // LibreOffice loads the lists of colours and patterns a presentation names, from wherever they are.
            return emptied(&xml, self.cancel, |tag, text| {
                let mut names = tag.attributes().filter_map(Result::ok).filter(|a| a.key.local_name().as_ref() == "name");
                let table = names.any(|a| value(&a).map_or(true, |name| name.ends_with("TableURL")));
                table && (text.contains(['<', '&']) || leaves_package(text))
            });
        }
        let new = hrefs(&xml, self.cancel)?;
        let written = |tag: &BytesStart, text: &str| tag.local_name().as_ref() == "binary-data" && !is_picture(text);
        Ok(emptied(new.as_ref().unwrap_or(&xml), self.cancel, written)?.or(new))
    }
}

/// Those of the charts and other objects in it too.
fn open_document_part(name: &str) -> bool {
    matches!(name.rsplit('/').next().unwrap_or_default(), "content.xml" | "styles.xml" | "meta.xml" | "settings.xml")
}

fn unzipped(bytes: &[u8], most: u64) -> Vec<u8> {
    let mut out = vec![];
    // As far as it goes: a start alone always ends early.
    _ = flate2::read::MultiGzDecoder::new(bytes).take(most).read_to_end(&mut out);
    out
}

fn relationships(rels: &str, loaded: &dyn Fn(&str) -> bool, gone: &dyn Fn(&str) -> bool, cancel: &AtomicBool) -> Result<Option<String>> {
    rewrite(rels, cancel, |_, tag| {
        if tag.local_name().as_ref() != "Relationship" {
            return Ok(None);
        }
        let of = |name: &str| -> Result<String> {
            Ok(tag.try_get_attribute(name)?.map(|a| value(&a).map(|v| v.trim().to_owned())).transpose()?.unwrap_or_default())
        };
        let (target, external) = (of("Target")?, of("TargetMode")?.eq_ignore_ascii_case("external"));
        let clicked = of("Type")?.ends_with("/hyperlink") && !loaded(&of("Id")?);
        if clicked || target == NOWHERE || !external && !leaves(&target, "/") && !gone(&target) {
            return Ok(None);
        }
        with(tag, &[("Target", NOWHERE), ("TargetMode", "External")]).map(Some)
    })
}

/// The relationships a part uses for anything but a click.
fn loaded_ids(xml: &str, cancel: &AtomicBool) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    rewrite(xml, cancel, |_, tag| {
        if !matches!(tag.local_name().as_ref(), "hlinkClick" | "hlinkHover" | "hlinkMouseOver") {
            for attribute in tag.attributes() {
                let attribute = attribute?;
                if attribute.key.prefix().is_some() {
                    ids.insert(value(&attribute)?.trim().to_owned());
                }
            }
        }
        Ok(None)
    })?;
    Ok(ids)
}

fn hrefs(xml: &str, cancel: &AtomicBool) -> Result<Option<String>> {
    const CLICKED: [(&str, &str); 3] = [
        ("urn:oasis:names:tc:opendocument:xmlns:text:1.0", "a"),
        ("urn:oasis:names:tc:opendocument:xmlns:drawing:1.0", "a"),
        ("urn:oasis:names:tc:opendocument:xmlns:presentation:1.0", "event-listener"),
    ];
    rewrite(xml, cancel, |reader, tag| {
        let (space, name) = reader.resolver().resolve_element(tag.name());
        if CLICKED.iter().any(|(uri, clicked)| space == ResolveResult::Bound(Namespace(uri)) && name.as_ref() == *clicked) {
            return Ok(None);
        }
        let mut out = vec![];
        for attribute in tag.attributes() {
            let attribute = attribute?;
            if matches!(attribute.key.local_name().as_ref(), "href" | "image-data" | "src") && leaves_package(&value(&attribute)?) {
                // A name that isn't in the file makes LibreOffice refuse all of it.
                out.push((attribute.key.into_inner(), ""));
            }
        }
        if out.is_empty() { Ok(None) } else { with(tag, &out).map(Some) }
    })
}

/// Whether an SVG would load anything but itself. An error when that can't be told.
fn drawing_names_outside(xml: &str, cancel: &AtomicBool) -> Result<bool> {
    let small = xml.to_ascii_lowercase();
    let quoted = |mut text: &str| loop {
        text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
        match ["&quot;", "&apos;", "&#34;", "&#39;"].iter().find_map(|quote| text.strip_prefix(quote)) {
            Some(rest) => text = rest,
            None => return text.starts_with(['#', ')']) || text.starts_with("data:"),
        }
    };
    if small.contains("@import") || !small.split("url(").skip(1).all(quoted) {
        return Ok(true);
    }
    let (mut reader, mut drawn) = (NsReader::from_str(xml.trim_start_matches('\u{feff}')), false);
    while let Some((_, event)) = next(&mut reader, cancel)? {
        let (Event::Start(tag) | Event::Empty(tag)) = event else {
            if matches!(&event, Event::PI(what) if what.target().eq_ignore_ascii_case("xml-stylesheet")) {
                return Ok(true);
            }
            continue;
        };
        drawn |= tag.local_name().as_ref() == "svg";
        for attribute in tag.attributes().filter(|_| tag.local_name().as_ref() != "a") {
            let attribute = attribute?;
            if ["href", "src"].iter().any(|name| attribute.key.local_name().as_ref().eq_ignore_ascii_case(name)) {
                let address = value(&attribute)?;
                let address = address.trim();
                if !address.is_empty() && !address.starts_with('#') && !holds_picture(address) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(!drawn)
}

/// `xml` without the text of the elements `without` says so of.
fn emptied(xml: &str, cancel: &AtomicBool, without: impl Fn(&BytesStart, &str) -> bool) -> Result<Option<String>> {
    let mut reader = NsReader::from_str(xml);
    let (mut out, mut kept) = (String::new(), 0);
    while let Some((_, event)) = next(&mut reader, cancel)? {
        let Event::Start(tag) = event else { continue };
        if !matches!(tag.local_name().as_ref(), "config-item" | "binary-data") {
            continue;
        }
        let from = reader.buffer_position() as usize;
        let to = reader.read_to_end(tag.name())?.end as usize;
        if without(&tag, &xml[from..to]) {
            out += &xml[kept..from];
            kept = to;
        }
    }
    Ok((kept > 0).then(|| out + &xml[kept..]))
}

fn value<'a>(attribute: &Attribute<'a>) -> Result<Cow<'a, str>> {
    Ok(attribute.normalized_value(XmlVersion::Implicit1_0)?)
}

/// `tag` with these attributes instead of its own.
fn with(tag: &BytesStart, new: &[(&str, &str)]) -> Result<BytesStart<'static>> {
    let mut out = BytesStart::new(tag.name().as_ref().to_owned());
    let names: HashSet<_> = new.iter().map(|(name, _)| *name).collect();
    for attribute in tag.attributes() {
        let attribute = attribute?;
        if !names.contains(attribute.key.as_ref()) {
            out.push_attribute((attribute.key.as_ref(), value(&attribute)?.as_ref()));
        }
    }
    out.extend_attributes(new.iter().copied());
    Ok(out)
}

/// The next event and where it starts. Entities that hold more than text, or an encoding of its own, could hide an address.
fn next<'a>(reader: &mut NsReader<&'a [u8]>, cancel: &AtomicBool) -> Result<Option<(usize, Event<'a>)>> {
    if cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    let from = reader.buffer_position() as usize;
    let event = reader.read_event()?;
    match &event {
        Event::Eof => return Ok(None),
        Event::DocType(kind) => {
            let hides = |own: &str| own.contains("SYSTEM") || own.contains("PUBLIC") || own.replace("<!ENTITY", "").contains(['<', '&', '%']);
            if kind.split_once('[').is_some_and(|(_, own)| hides(own)) {
                bail!("it defines what can't be read");
            }
        }
        Event::Decl(declaration) => {
            if let Some(name) = declaration.encoding().transpose()? {
                let name = name.to_ascii_lowercase();
                if !["utf-8", "us-ascii"].contains(&&*name) && !name.starts_with("iso-8859-") && !name.starts_with("windows-125") {
                    bail!("it is in {name}");
                }
            }
        }
        _ => {}
    }
    Ok(Some((from, event)))
}

/// `xml` with the tags `change` gives for its own, all else as it was; None when it gives none.
fn rewrite(
    xml: &str,
    cancel: &AtomicBool,
    mut change: impl FnMut(&NsReader<&[u8]>, &BytesStart) -> Result<Option<BytesStart<'static>>>,
) -> Result<Option<String>> {
    let mut reader = NsReader::from_str(xml);
    let (mut out, mut kept) = (String::new(), 0);
    while let Some((from, event)) = next(&mut reader, cancel)? {
        let (tag, close) = match &event {
            Event::Start(tag) => (tag, ">"),
            Event::Empty(tag) => (tag, "/>"),
            _ => continue,
        };
        if let Some(new) = change(&reader, tag)? {
            out += &xml[kept..from];
            out += &format!("<{}{close}", &*new);
            kept = reader.buffer_position() as usize;
        }
    }
    Ok((kept > 0).then(|| out + &xml[kept..]))
}

/// Whether a `data:` address holds a picture that can't name others, as an SVG in it would.
fn holds_picture(address: &str) -> bool {
    let data = address.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("data:")).and_then(|_| address.split_once(';'));
    data.and_then(|(_, data)| data.trim_start().strip_prefix("base64")).is_some_and(|data| is_picture(data.trim_start().trim_start_matches(',')))
}

/// Base64 of a PNG, JPEG, GIF or WebP.
fn is_picture(base64: &str) -> bool {
    let start: String = base64.chars().filter(|c| !c.is_whitespace()).take(8).collect();
    ["iVBORw0K", "/9j/", "R0lGOD", "UklGR"].iter().any(|picture| start.starts_with(picture))
}

fn leaves_package(address: &str) -> bool {
    let address = address.trim();
    let own = address.get(..21).filter(|scheme| scheme.eq_ignore_ascii_case("vnd.sun.star.Package:")).map(|_| &address[21..]);
    !holds_picture(address) && leaves(own.unwrap_or(address), "/a/deck/")
}

/// Whether `address`, in a part of the folder `within`, is outside it, also when what reads it undoes `%2F` first. One
/// that hides behind more `%25` than anyone writes is.
fn leaves(address: &str, within: &str) -> bool {
    let deck = deck_url(within);
    let mut address = Cow::Borrowed(address);
    for _ in 0..4 {
        let inside = deck.as_ref().is_ok_and(|deck| {
            deck.join(&address).is_ok_and(|url| url.origin() == deck.origin() && url.path().starts_with(deck.path()))
        });
        let undone = undo_percents(&address);
        if !inside || undone == address {
            return !inside;
        }
        address = Cow::Owned(undone);
    }
    true
}

/// A scheme no address has, of the kind whose `\` is a `/`.
fn deck_url(folder: &str) -> Result<url::Url, url::ParseError> {
    url::Url::parse("wss://deck")?.join(folder)
}

fn undo_percents(text: &str) -> String {
    let (mut out, mut rest) = (vec![], text.as_bytes());
    while let [first, after @ ..] = rest {
        let byte = after.get(..2).filter(|_| *first == b'%').and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        out.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    fn deck(parts: &[(&str, &str)]) -> (crate::package::TempDir, std::path::PathBuf) {
        deck_of(&parts.iter().map(|(name, text)| (*name, text.as_bytes())).collect::<Vec<_>>())
    }

    fn deck_of(parts: &[(&str, &[u8])]) -> (crate::package::TempDir, std::path::PathBuf) {
        let folder = crate::package::TempDir::new("links-test").unwrap();
        let file = folder.join("deck.pptx");
        let mut zip = ZipWriter::new(File::create(&file).unwrap());
        for (n, (name, text)) in parts.iter().enumerate() {
            let method = if n == 0 { CompressionMethod::Stored } else { CompressionMethod::Deflated };
            zip.start_file(*name, SimpleFileOptions::default().compression_method(method)).unwrap();
            zip.write_all(text).unwrap();
        }
        zip.finish().unwrap();
        (folder, file)
    }

    fn cut_file(deck: &Path) -> Result<(), Problem> {
        cut(deck, &AtomicBool::new(false))
    }

    /// The parts of a deck after its links are cut.
    fn after(parts: &[(&str, &str)]) -> Result<Vec<(String, String)>, Problem> {
        let (_folder, file) = deck(parts);
        cut_file(&file)?;
        let mut zip = ZipArchive::new(File::open(&file).unwrap()).unwrap();
        let name = |zip: &mut ZipArchive<File>, i| zip.by_index_raw(i).unwrap().name().unwrap().into_owned();
        Ok((0..zip.len()).map(|i| (name(&mut zip, i), std::io::read_to_string(zip.by_index(i).unwrap()).unwrap())).collect())
    }

    fn relationship(kind: &str, target: &str, more: &str) -> String {
        format!(r#"<Relationships><Relationship Id="r1" Type="{RELS}/{kind}" Target="{target}"{more}/></Relationships>"#)
    }

    const EXTERNAL: &str = r#" TargetMode="External""#;

    /// A slide's relationships after the cut, with the slide that uses them.
    fn slide(rels: &str, slide: &str) -> String {
        let parts = [("ppt/slides/slide1.xml", slide), ("ppt/slides/_rels/slide1.xml.rels", rels)];
        after(&parts).unwrap().remove(1).1
    }

    /// `body` of an `.odp` after the cut.
    fn content(body: &str) -> String {
        let xml = format!(
            r#"<o xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"
            xmlns:l="http://www.w3.org/1999/xlink">{body}</o>"#
        );
        let new = after(&[("content.xml", &xml)]).unwrap().remove(0).1;
        new[new.find("xlink\">").unwrap() + 7..].strip_suffix("</o>").unwrap().to_owned()
    }

    #[test]
    fn a_slide_show_becomes_a_presentation() {
        let kinds = |kind: &str| format!(r#"<Types><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.{kind}"/></Types>"#);
        let (show, plain) = (kinds(SHOW), kinds(PRESENTATION));
        let parts = after(&[("[Content_Types].xml", &show), ("ppt/presentation.xml", "<a/>")]).unwrap();
        assert_eq!((parts[0].1.as_str(), parts[1].1.as_str()), (plain.as_str(), "<a/>"));
    }

    #[test]
    fn what_a_slide_loads_from_outside_is_cut() {
        for kind in ["image", "video", "audio", "oleObject", "slideMaster", "attachedTemplate", "unheardOf"] {
            let new = slide(&relationship(kind, "http://example.org/a.png?b=1&amp;c", EXTERNAL), "<p/>");
            assert_eq!(new, relationship(kind, "NULL", EXTERNAL), "{kind}");
        }
        for (target, more) in [
            ("a.png", r#" TargetMode=" external ""#),
            ("FILE:///srv/a.png", ""),
            ("&#104;ttp://example.org/a.png", ""),
            ("//server/a.png", ""),
            (r"\\server\a.png", r#" TargetMode="Internal""#),
            ("%2F%2Fserver/a.png", ""),
            ("%255C%255Cserver/a.png", ""),
            (r"C:\a.png", ""),
        ] {
            assert_eq!(slide(&relationship("image", target, more), "<p/>"), relationship("image", "NULL", EXTERNAL), "{target}");
        }
        let prefixed = r#"<r:Relationships xmlns:r="a"><r:Relationship TargetMode='External' Target='http://a' Type='image' Id='r1'></r:Relationship></r:Relationships>"#;
        assert!(slide(prefixed, "<p/>").contains(r#"<r:Relationship Type="image" Id="r1" Target="NULL" TargetMode="External"></r:Relationship>"#));
    }

    #[test]
    fn what_a_slide_has_itself_and_what_is_clicked_stays() {
        for target in ["../media/a.png", "/ppt/media/a.png", "a b%20c.png", "NULL", "", "slide2.xml#a:b"] {
            let rels = relationship("image", target, "");
            assert_eq!(slide(&rels, "<p/>"), rels, "{target}");
        }
        let link = relationship("hyperlink", "https://example.org/", EXTERNAL);
        for used in [r#"<a:hlinkClick r:id="r1"/>"#, r#"<a:hlinkHover r:id="r1"/>"#, "<a:t>r1</a:t>"] {
            assert_eq!(slide(&link, used), link, "{used}");
        }
        // A picture, whatever its relationship says it is.
        for used in [r#"<a:blip r:link="r1"/>"#, r#"<a:hlinkClick r:id="r1"/><a:videoFile x:link="r1"/>"#, "<a:blip"] {
            assert_eq!(slide(&link, used), relationship("hyperlink", "NULL", EXTERNAL), "{used}");
        }
    }

    #[test]
    fn an_open_document_loads_nothing_from_outside() {
        for address in [
            "http://example.org/a.png",
            "hTTps:a.png",
            "file:///srv/a.png",
            "smb://server/a.png",
            "//server/a.png",
            r"\\server\a.png",
            r"\/server/a.png",
            "/srv/a.png",
            "../a.png",
            "./../a.png",
            "Pictures/../../a.png",
            r"..\a.png",
            "%2e%2e/a.png",
            "%2E%2E%2Fa.png",
            "%252e%252e/a.png",
            "%68ttp://example.org",
            "&#x2e;&#46;/a.png",
            " http://example.org",
            "h&#9;ttp://example.org",
            r"C:\a.png",
            "vnd.sun.star.Package:../a.png",
            "vnd.sun.star.expand:$HOME/a.png",
            "macro:///a.b",
        ] {
            assert_eq!(content(&format!(r#"<draw:image xlink:href="{address}"/>"#)), r#"<draw:image xlink:href=""/>"#, "{address}");
        }
        for name in ["draw:object", "draw:fill-image", "draw:plugin", "text:section-source", "presentation:sound", "text:A", "l:a"] {
            assert_eq!(content(&format!(r#"<{name} l:href="http://a">b</{name}>"#)), format!(r#"<{name} l:href="">b</{name}>"#));
        }
        assert_eq!(content(r#"<a xmlns:text="b"><text:a l:href="http://a"/></a>"#), r#"<a xmlns:text="b"><text:a l:href=""/></a>"#);
    }

    #[test]
    fn an_open_document_keeps_its_own_and_what_is_clicked() {
        for body in [
            r#"<draw:image xlink:href="Pictures/a b.png"/>"#,
            r#"<draw:object xlink:href="./Object 1"/>"#,
            r##"<draw:image xlink:href="#a"/><draw:image xlink:href=""/>"##,
            r#"<draw:image xlink:href="data:image/png;base64,iVBORw0KGgo="/>"#,
            r#"<draw:image xlink:href="vnd.sun.star.Package:Pictures/a.png"/>"#,
            r#"<draw:image xlink:href="Pictures/100%.png"/>"#,
            r#"<text:a xlink:href="https://example.org/">a &amp; b</text:a><draw:a l:href="../a"><draw:g/></draw:a>"#,
            r#"<x:a xmlns:x="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xlink:href="https://example.org/"/>"#,
            r#"<presentation:event-listener xlink:href="https://example.org/"/>"#,
        ] {
            assert_eq!(content(body), body);
        }
    }

    #[test]
    fn every_part_that_links_is_read() {
        let picture = r#"<a href="http://a"/>"#;
        let parts = ["mimetype", "content.xml", "styles.xml", "meta.xml", "Object 1/content.xml", "Object 1/Object 2/styles.xml", "b.xml"];
        let new = after(&parts.map(|name| (name, picture))).unwrap();
        let cut: Vec<_> = new.iter().map(|(_, text)| text != picture).collect();
        assert_eq!(new.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), parts);
        assert_eq!(cut, [false, true, true, true, true, true, false]);
        let picture = relationship("image", "http://a", EXTERNAL);
        let parts = ["a.xml", "_rels/.rels", "ppt/slideMasters/_rels/slideMaster1.xml.RELS", "ppt/charts/_rels/chart1.xml.rels"];
        let new = after(&parts.map(|name| (name, picture.as_str()))).unwrap();
        assert_eq!(new.iter().map(|(_, text)| *text != picture).collect::<Vec<_>>(), [false, true, true, true]);
    }

    #[test]
    fn lists_of_colours_come_from_the_presentation() {
        let settings = |table: &str| {
            format!(r#"<s xmlns:c="a"><c:config-item c:name="ColorTableURL">{table}</c:config-item><c:config-item c:name="b">http://a</c:config-item></s>"#)
        };
        let new = |table: &str| after(&[("settings.xml", &settings(table))]).unwrap().remove(0).1;
        for table in ["http://a/b.soc", "file:///a.soc", "&#104;ttp://a", "<![CDATA[http://a]]>"] {
            assert_eq!(new(table), settings(""), "{table}");
        }
        assert_eq!(new("$(inst)/share/palette/standard.soc"), settings("$(inst)/share/palette/standard.soc"));
    }

    #[test]
    fn a_deck_without_outside_links_is_left_alone_and_the_rest_is_copied_as_it_is() {
        let (own, linked) = (relationship("image", "../media/a.png", ""), relationship("image", "http://a", EXTERNAL));
        let parts = |rels| [("[Content_Types].xml", "<a/>"), ("ppt/slides/_rels/slide1.xml.rels", rels), ("ppt/media/a.png", "a picture")];
        let (_folder, file) = deck(&parts(&own));
        let before = std::fs::read(&file).unwrap();
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        cut_file(&file).unwrap();
        assert_eq!((std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap()), (before, written));
        let (folder, file) = deck(&parts(&linked));
        let raw = |i: usize| {
            let mut zip = ZipArchive::new(File::open(&file).unwrap()).unwrap();
            let mut entry = zip.by_index_raw(i).unwrap();
            let mut bytes = vec![];
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), entry.compression(), entry.crc32(), bytes)
        };
        let before = [raw(0), raw(2)];
        cut_file(&file).unwrap();
        assert_eq!([raw(0), raw(2)], before);
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
    }

    #[test]
    fn what_cant_be_read_safely_is_damaged() {
        let picture = r#"<a href="http://a"/>"#;
        for xml in [
            format!(r#"<!DOCTYPE a [<!ENTITY b "<c/>">]>{picture}"#),
            r#"<!DOCTYPE a [<!ENTITY b "http://a">]><a href="&b;"/>"#.into(),
            format!(r#"<?xml version="1.0" encoding="UTF-7"?>{picture}"#),
            r#"<a href="&b;"/>"#.into(),
            r#"<a href="http://a" href="b"/>"#.into(),
            "<a><b></a>".into(),
            "<a".into(),
        ] {
            assert!(matches!(after(&[("content.xml", &xml)]), Err(Problem::Failed(_))), "{xml}");
        }
        assert!(matches!(after(&[("_rels/.rels/[0].piece", "<a/>")]), Err(Problem::Failed(_))));
        let (_folder, file) = deck(&[("content.xml", "<a/>"), ("contenu.xml", picture)]);
        let bytes = std::fs::read(&file).unwrap();
        let twice = bytes.windows(11).enumerate().filter(|(_, name)| *name == b"contenu.xml").map(|(at, _)| at + 6).collect::<Vec<_>>();
        let mut bytes = bytes;
        twice.iter().for_each(|at| bytes[*at] = b't');
        std::fs::write(&file, bytes).unwrap();
        assert!(matches!(cut_file(&file), Err(Problem::Failed(_))));
    }

    fn svg(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">{body}</svg>"#)
    }

    const FILE: &str = "file://server/share/a.png";

    #[test]
    fn a_name_in_other_letters_doesnt_hide_a_part() {
        let rels = relationship("image", FILE, EXTERNAL);
        for (one, two) in [("ppt/slides/_rels/a.xml.rels", "ppt/slides/_rels/a.xml.RELS"), ("content.xml", "Content.xml"), ("É.xml", "é.xml")] {
            assert!(matches!(after(&[(one, "<a/>"), (two, &rels)]), Err(Problem::Failed(_))), "{two}");
        }
    }

    #[test]
    fn the_owner_of_relationships_is_found_in_any_folder() {
        let link = relationship("hyperlink", FILE, EXTERNAL);
        for (rels, owner) in [("a_rels/b/_rels/c.xml.rels", "a_rels/b/c.xml"), ("_rels/_rels/c.xml.rels", "_rels/c.xml")] {
            let new = after(&[(owner, r#"<a:blip r:link="r1"/>"#), (rels, &link)]).unwrap().remove(1).1;
            assert_eq!(new, relationship("hyperlink", "NULL", EXTERNAL), "{rels}");
            let new = after(&[(owner, r#"<a:hlinkClick r:id="r1"/>"#), (rels, &link)]).unwrap().remove(1).1;
            assert_eq!(new, link, "{rels}");
        }
    }

    #[test]
    fn both_kinds_are_cut_whatever_the_files_name() {
        let rels = relationship("image", FILE, EXTERNAL);
        let content = format!(r#"<a href="{FILE}"/>"#);
        let new = after(&[("content.xml", &content), ("_rels/a.xml.rels", &rels)]).unwrap();
        assert!(new.iter().all(|(_, text)| !text.contains("server")), "{new:?}");
    }

    #[test]
    fn a_drawing_that_names_something_outside_is_left_out() {
        for drawing in [
            svg(&format!(r#"<image xlink:href="{FILE}"/>"#)),
            svg(&format!(r#"<g><IMAGE HREF="{FILE}"/></g>"#)),
            svg(r#"<image href="a.png"/>"#),
            svg(r##"<use href="b.svg#a"/>"##),
            svg("<style>@import 'b.css';</style>"),
            svg("<style><![CDATA[a { fill: URL( 'http://a/b.svg#c' ) }]]></style>"),
            svg(r##"<g style="fill:url(&quot;//server/b.svg#c&quot;)"/>"##),
            // Another drawing.
            svg(r#"<image href="data:image/png;base64, PHN2 Zz48L3N2Zz4="/>"#),
            format!("<?xml-stylesheet href=\"{FILE}\"?>{}", svg("")),
            format!(r#"<!DOCTYPE svg [<!ENTITY a "{FILE}">]>{}"#, svg(r#"<image href="&a;"/>"#)),
            format!(r#"<!DOCTYPE svg [<!ENTITY a "<image href='{FILE}'/>">]>{}"#, svg("&a;")),
            format!(r#"<!DOCTYPE svg [<!ENTITY a SYSTEM "{FILE}">]>{}"#, svg("&a;")),
            format!("<!--{}-->{}", "x".repeat(1500), svg(&format!(r#"<image href="{FILE}"/>"#))),
            svg("<g>"),
        ] {
            for name in ["Pictures/a.svg", "ppt/media/a.png", "ObjectReplacements/Object 1"] {
                let new = after(&[("mimetype", "a"), (name, &drawing)]).unwrap().remove(1).1;
                assert_eq!(new, NOTHING, "{name} {drawing}");
            }
        }
    }

    #[test]
    fn a_drawing_of_its_own_stays() {
        for drawing in [
            svg(r##"<use xlink:href="#a"/><g fill="url(#b)" style="mask: url('#c')"/><a href="https://example.org/"><g/></a>"##),
            svg(r#"<image href="data:image/png;base64, iVBORw0KGgo="/><image href="data:image/jpeg;base64,/9j/4AAQ"/>"#),
            svg("<style>@font-face { src: url(data:font/woff;base64,AA==) } a { fill: url(#b) }</style>"),
            format!(r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">{}"#, svg("")),
            format!(
                "<!DOCTYPE svg PUBLIC \"a\" \"b\" [\n\t<!ENTITY ns_ai \"http://ns.adobe.com/a/10.0/\">\n]>{}",
                svg(r##"<g xmlns:i="&ns_ai;" i:layer="yes"/><use href="#a"/>"##)
            ),
        ] {
            assert_eq!(after(&[("Pictures/a.svg", &drawing)]).unwrap().remove(0).1, drawing);
        }
    }

    #[test]
    fn the_picture_beside_a_drawing_is_shown_for_it() {
        let rels = |svg: &str, more: &str| {
            format!(r#"<Relationships><Relationship Id="r1" Type="image" Target="../media/a.png"/><Relationship Id="r2" Type="image" Target="{svg}"{more}/></Relationships>"#)
        };
        let (bad, good) = (svg(&format!(r#"<image href="{FILE}"/>"#)), svg("<g/>"));
        for (drawing, cut) in [(&bad, true), (&good, false)] {
            let parts = [("ppt/slides/_rels/a.xml.rels", rels("../media/A%20b.svg", "")), ("ppt/media/a b.svg", drawing.clone())];
            let new = after(&parts.each_ref().map(|(name, text)| (*name, text.as_str()))).unwrap().remove(0).1;
            assert_eq!(new, if cut { rels("NULL", EXTERNAL) } else { parts[0].1.clone() });
        }
    }

    #[test]
    fn a_zipped_drawing_is_read_too() {
        let zipped = |text: &str| {
            let mut out = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
            out.write_all(text.as_bytes()).unwrap();
            out.finish().unwrap()
        };
        let emf = zipped("\u{1} an EMF picture");
        for (bytes, cut) in [(zipped(&svg(&format!(r#"<image href="{FILE}"/>"#))), true), (zipped(&svg("<g/>")), false), (emf, false)] {
            let (_folder, file) = deck_of(&[("Pictures/a.svgz", &bytes)]);
            cut_file(&file).unwrap();
            let mut new = vec![];
            ZipArchive::new(File::open(&file).unwrap()).unwrap().by_index(0).unwrap().read_to_end(&mut new).unwrap();
            assert_eq!(new, if cut { NOTHING.as_bytes() } else { &bytes[..] });
        }
    }

    #[test]
    fn a_picture_written_into_the_text_is_read_too() {
        let written = |picture: &str| format!("<a><b:binary-data>{picture}</b:binary-data></a>");
        let new = |picture: &str| after(&[("content.xml", &written(picture))]).unwrap().remove(0).1;
        // A drawing, and the start of a PNG.
        assert_eq!(new("\n PHN2Zz48L3N2Zz4="), written(""));
        assert_eq!(new("\n iVBO\nRw0KGgo="), written("\n iVBO\nRw0KGgo="));
    }

    #[test]
    fn a_video_that_is_a_list_of_addresses_is_left_out() {
        for list in [
            "#EXTM3U\n#EXTINF:9,\nhttp://a/b.ts",
            "\u{feff}\n#EXTM3U\nhttp://a",
            r#"<?xml version="1.0"?><MPD xmlns="a"><BaseURL>http://a</BaseURL></MPD>"#,
            "<SmoothStreamingMedia/>",
            "<smil/>",
            "<ASX version='3'/>",
            "[playlist]\nFile1=http://a",
            "[Reference]\nRef1=http://a",
            "RTSPtext\nrtsp://a",
            "v=0\no=- 0 0 IN IP4 a",
        ] {
            let new = after(&[("mimetype", "a"), ("ppt/media/media1.mp4", list)]).unwrap().remove(1).1;
            assert_eq!(new, NOTHING, "{list}");
        }
        let video = "\0\0\0\u{18}ftypmp42 v=0";
        assert_eq!(after(&[("ppt/media/media1.mp4", video)]).unwrap().remove(0).1, video);
    }

    #[test]
    fn a_file_with_two_lists_of_its_parts_is_written_anew() {
        let (_one, plain) = deck(&[("a.xml", "<a/>")]);
        let (_two, other) = deck(&[("b.xml", "<b/>")]);
        let (plain, other) = (std::fs::read(plain).unwrap(), std::fs::read(other).unwrap());
        let mut noted = plain.clone();
        let end = noted.len();
        noted[end - 2] = other.len() as u8;
        for both in [[&noted[..], &other].concat(), [&b"MZ"[..], &plain].concat()] {
            let folder = crate::package::TempDir::new("links-test").unwrap();
            let file = folder.join("deck.pptx");
            std::fs::write(&file, &both).unwrap();
            cut_file(&file).unwrap();
            let new = std::fs::read(&file).unwrap();
            assert_eq!(new.windows(4).filter(|bytes| bytes == b"PK\x05\x06").count(), 1);
            assert!(new.starts_with(b"PK\x03\x04"));
        }
    }

    #[test]
    fn an_address_within_an_address_is_undone_a_few_times_only() {
        let started = std::time::Instant::now();
        for address in ["%25".repeat(350_000), format!("%{}41", "25".repeat(500_000)), "a/../".repeat(200_000), "%".repeat(1_000_000)] {
            leaves(&address, "/a/deck/");
        }
        assert!(leaves(&format!("%{}41", "25".repeat(50)), "/a/deck/"));
        assert!(!leaves("100%25%20sure.png", "/a/deck/"));
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn the_work_grows_with_the_file_and_no_faster() {
        let many = |n: usize, one: &dyn Fn(usize) -> String| (0..n).map(one).collect::<String>();
        let shapes: [&dyn Fn(usize) -> String; 5] = [
            &|n| format!("<a {}/>", many(n, &|i| format!("a{i}:href=\"/b\" "))),
            &|n| format!("<a {}>{}</a>", many(n, &|i| format!("xmlns:a{i}=\"b\" ")), many(n, &|_| "<a href=\"/b\"/>".into())),
            &|n| format!("{}{}", many(n, &|i| format!("<a{i} xmlns:a{i}=\"b\" href=\"/b\">")), (0..n).rev().map(|i| format!("</a{i}>")).collect::<String>()),
            &|n| format!("<a>{}</a>", many(n, &|_| "<c name=\"aTableURL\">http://a</c>".into())),
            &|n| format!("<a>{}</a>", "&#65;".repeat(n)),
        ];
        for (which, shape) in shapes.iter().enumerate() {
            for name in ["content.xml", "settings.xml", "_rels/a.rels", "Pictures/a.svg"] {
                let started = std::time::Instant::now();
                _ = after(&[(name, &shape(60_000))]);
                assert!(started.elapsed() < std::time::Duration::from_secs(30), "{name} {which}: {:?}", started.elapsed());
            }
        }
    }

    #[test]
    fn a_cancel_stops_it() {
        let (_folder, file) = deck(&[("content.xml", "<a/>")]);
        assert!(matches!(cut(&file, &AtomicBool::new(true)), Err(Problem::Cancelled)));
    }
}
