//! What a presentation links to outside itself (pictures, sheets, videos on the web or a server) is cut before a program
//! opens it, which would fetch it. What a reader would click stays.
use super::Problem;
use anyhow::{Context as _, Result, bail};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, ResolveResult};
use quick_xml::{NsReader, XmlVersion};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Nowhere. PowerPoint writes it too, for a sound or video it has no file outside for.
const NOWHERE: &str = "NULL";
/// The most one part with links may unpack to, as it is read whole.
const MAX_PART: u64 = 64 << 20;

/// `deck` has passed `backup::checked`; it is written again only when there is something to cut.
pub fn cut(deck: &Path, open_document: bool) -> Result<(), Problem> {
    let from = File::open(deck).context("can't open the copy").map_err(Problem::Disk)?;
    let mut zip = ZipArchive::new(BufReader::new(from)).context("not a readable zip file")?;
    if zip.has_duplicate_names() {
        return Err(anyhow::anyhow!("two of its parts have the same name").into());
    }
    let cut = match open_document {
        true => open_document_parts(&mut zip)?,
        false => powerpoint_parts(&mut zip)?,
    };
    if cut.is_empty() {
        return Ok(());
    }
    let new = deck.with_extension("cut");
    write(&mut zip, &cut, &new).context("can't write the copy without its links").map_err(Problem::Disk)?;
    drop(zip);
    std::fs::rename(&new, deck).context("can't replace the copy").map_err(Problem::Disk)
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

fn names<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Vec<String>> {
    (0..zip.len()).map(|i| Ok(zip.by_index_raw(i)?.name()?.to_lowercase().replace('\\', "/"))).collect()
}

fn part<R: Read + Seek>(zip: &mut ZipArchive<R>, i: usize) -> Result<String> {
    let mut bytes = vec![];
    zip.by_index(i)?.take(MAX_PART + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PART {
        bail!("one of its parts is too large");
    }
    if bytes.starts_with("\u{feff}".as_bytes()) {
        bytes.drain(..3);
    }
    String::from_utf8(bytes).context("one of its parts isn't UTF-8")
}

fn powerpoint_parts<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<HashMap<usize, String>> {
    let (names, mut cut) = (names(zip)?, HashMap::new());
    if names.iter().any(|name| name.ends_with(".piece")) {
        bail!("its parts are in pieces");
    }
    for (i, name) in names.iter().enumerate().filter(|(_, name)| name.ends_with(".rels")) {
        let rels = part(zip, i)?;
        let links = |loaded: &dyn Fn(&str) -> bool| relationships(&rels, loaded).with_context(|| format!("can't read {name}"));
        // Whatever a hyperlink says it is, a picture may use it too.
        let clickable = links(&|_| false)? != links(&|_| true)?;
        let owner = name.strip_suffix(".rels").map(|name| name.replacen("_rels/", "", 1));
        let owner = owner.filter(|_| clickable).and_then(|owner| names.iter().position(|name| *name == owner));
        let loaded = match owner {
            Some(owner) => loaded_ids(&part(zip, owner)?).ok(),
            None => None,
        };
        if let Some(xml) = links(&|id| loaded.as_ref().is_none_or(|ids| ids.contains(id)))? {
            cut.insert(i, xml);
        }
    }
    Ok(cut)
}

fn relationships(rels: &str, loaded: &dyn Fn(&str) -> bool) -> Result<Option<String>> {
    rewrite(rels, |_, tag| {
        if tag.local_name().as_ref() != "Relationship" {
            return Ok(None);
        }
        let of = |name: &str| -> Result<String> {
            Ok(tag.try_get_attribute(name)?.map(|a| value(&a).map(|v| v.trim().to_owned())).transpose()?.unwrap_or_default())
        };
        let (target, external) = (of("Target")?, of("TargetMode")?.eq_ignore_ascii_case("external"));
        let clicked = of("Type")?.ends_with("/hyperlink") && !loaded(&of("Id")?);
        if clicked || target == NOWHERE || !external && !leaves(&target, "/") {
            return Ok(None);
        }
        with(tag, &[("Target", NOWHERE), ("TargetMode", "External")]).map(Some)
    })
}

/// The relationships a part uses for anything but a click.
fn loaded_ids(xml: &str) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    rewrite(xml, |_, tag| {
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

fn open_document_parts<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<HashMap<usize, String>> {
    let (names, mut cut) = (names(zip)?, HashMap::new());
    for (i, name) in names.iter().enumerate() {
        // Those of the charts and other objects in it too.
        let new = match name.rsplit('/').next().unwrap_or_default() {
            "content.xml" | "styles.xml" | "meta.xml" => hrefs(&part(zip, i)?),
            "settings.xml" => colour_tables(&part(zip, i)?),
            _ => continue,
        };
        if let Some(xml) = new.with_context(|| format!("can't read {name}"))? {
            cut.insert(i, xml);
        }
    }
    Ok(cut)
}

fn hrefs(xml: &str) -> Result<Option<String>> {
    const CLICKED: [(&str, &str); 3] = [
        ("urn:oasis:names:tc:opendocument:xmlns:text:1.0", "a"),
        ("urn:oasis:names:tc:opendocument:xmlns:drawing:1.0", "a"),
        ("urn:oasis:names:tc:opendocument:xmlns:presentation:1.0", "event-listener"),
    ];
    rewrite(xml, |reader, tag| {
        let (space, name) = reader.resolver().resolve_element(tag.name());
        if CLICKED.iter().any(|(uri, clicked)| space == ResolveResult::Bound(Namespace(uri)) && name.as_ref() == *clicked) {
            return Ok(None);
        }
        let mut out = vec![];
        for attribute in tag.attributes() {
            let attribute = attribute?;
            if matches!(attribute.key.local_name().as_ref(), "href" | "image-data") && leaves_package(&value(&attribute)?) {
                // A name that isn't in the file makes LibreOffice refuse all of it.
                out.push((attribute.key.into_inner(), ""));
            }
        }
        if out.is_empty() { Ok(None) } else { with(tag, &out).map(Some) }
    })
}

/// LibreOffice loads the lists of colours and patterns a presentation names, from wherever they are.
fn colour_tables(xml: &str) -> Result<Option<String>> {
    let mut reader = NsReader::from_str(xml);
    let (mut out, mut kept) = (String::new(), 0);
    while let Some((_, event)) = next(&mut reader)? {
        let Event::Start(tag) = event else { continue };
        let mut names = tag.attributes().filter_map(Result::ok).filter(|a| a.key.local_name().as_ref() == "name");
        if !names.any(|a| value(&a).map_or(true, |name| name.ends_with("TableURL"))) {
            continue;
        }
        let from = reader.buffer_position() as usize;
        let to = from + reader.read_to_end(tag.name())?.end as usize - from;
        let text = &xml[from..to];
        if text.contains(['<', '&']) || leaves_package(text) {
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
    for attribute in tag.attributes() {
        let attribute = attribute?;
        if !new.iter().any(|(name, _)| *name == attribute.key.as_ref()) {
            out.push_attribute((attribute.key.as_ref(), value(&attribute)?.as_ref()));
        }
    }
    out.extend_attributes(new.iter().copied());
    Ok(out)
}

/// The next event and where it starts. An entity a file defines, or an encoding of its own, could hide an address.
fn next<'a>(reader: &mut NsReader<&'a [u8]>) -> Result<Option<(usize, Event<'a>)>> {
    let from = reader.buffer_position() as usize;
    let event = reader.read_event()?;
    match &event {
        Event::Eof => return Ok(None),
        Event::DocType(kind) if kind.contains('[') => bail!("it defines entities"),
        Event::Decl(declaration) => match declaration.encoding().transpose()? {
            Some(name) if !name.eq_ignore_ascii_case("utf-8") && !name.eq_ignore_ascii_case("us-ascii") => bail!("it is in {name}"),
            _ => {}
        },
        _ => {}
    }
    Ok(Some((from, event)))
}

/// `xml` with the tags `change` gives for its own, all else as it was; None when it gives none.
fn rewrite(xml: &str, mut change: impl FnMut(&NsReader<&[u8]>, &BytesStart) -> Result<Option<BytesStart<'static>>>) -> Result<Option<String>> {
    let mut reader = NsReader::from_str(xml);
    let (mut out, mut kept) = (String::new(), 0);
    while let Some((from, event)) = next(&mut reader)? {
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

fn leaves_package(address: &str) -> bool {
    let address = address.trim();
    let after = |scheme: &str| address.get(..scheme.len()).filter(|s| s.eq_ignore_ascii_case(scheme)).map(|s| &address[s.len()..]);
    after("data:").is_none() && leaves(after("vnd.sun.star.Package:").unwrap_or(address), "/a/deck/")
}

/// Whether `address`, in a part of the folder `within`, is outside it, also when what reads it undoes `%2F` first.
fn leaves(address: &str, within: &str) -> bool {
    // A scheme no address has, of the kind whose `\` is a `/`.
    let deck = url::Url::parse("wss://deck").and_then(|deck| deck.join(within));
    let mut address = address.to_owned();
    loop {
        let inside = deck.as_ref().is_ok_and(|deck| {
            deck.join(&address).is_ok_and(|url| url.origin() == deck.origin() && url.path().starts_with(deck.path()))
        });
        let undone = undo_percents(&address);
        if !inside || undone == address {
            return !inside;
        }
        address = undone;
    }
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
        let folder = crate::package::TempDir::new("links-test").unwrap();
        let file = folder.join("deck.pptx");
        let mut zip = ZipWriter::new(File::create(&file).unwrap());
        for (n, (name, text)) in parts.iter().enumerate() {
            let method = if n == 0 { CompressionMethod::Stored } else { CompressionMethod::Deflated };
            zip.start_file(*name, SimpleFileOptions::default().compression_method(method)).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        (folder, file)
    }

    /// The parts of a deck after its links are cut.
    fn after(parts: &[(&str, &str)], open_document: bool) -> Result<Vec<(String, String)>, Problem> {
        let (_folder, file) = deck(parts);
        cut(&file, open_document)?;
        let mut zip = ZipArchive::new(File::open(&file).unwrap()).unwrap();
        let name = |zip: &mut ZipArchive<File>, i| zip.by_index_raw(i).unwrap().name().unwrap().into_owned();
        Ok((0..zip.len()).map(|i| (name(&mut zip, i), part(&mut zip, i).unwrap())).collect())
    }

    fn relationship(kind: &str, target: &str, more: &str) -> String {
        format!(r#"<Relationships><Relationship Id="r1" Type="{RELS}/{kind}" Target="{target}"{more}/></Relationships>"#)
    }

    const EXTERNAL: &str = r#" TargetMode="External""#;

    /// A slide's relationships after the cut, with the slide that uses them.
    fn slide(rels: &str, slide: &str) -> String {
        let parts = [("ppt/slides/slide1.xml", slide), ("ppt/slides/_rels/slide1.xml.rels", rels)];
        after(&parts, false).unwrap().remove(1).1
    }

    /// `body` of an `.odp` after the cut.
    fn content(body: &str) -> String {
        let xml = format!(
            r#"<o xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"
            xmlns:l="http://www.w3.org/1999/xlink">{body}</o>"#
        );
        let new = after(&[("content.xml", &xml)], true).unwrap().remove(0).1;
        new[new.find("xlink\">").unwrap() + 7..].strip_suffix("</o>").unwrap().to_owned()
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
            r#"<draw:image xlink:href="data:image/png;base64,AA=="/>"#,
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
        let new = after(&parts.map(|name| (name, picture)), true).unwrap();
        let cut: Vec<_> = new.iter().map(|(_, text)| text != picture).collect();
        assert_eq!(new.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), parts);
        assert_eq!(cut, [false, true, true, true, true, true, false]);
        let picture = relationship("image", "http://a", EXTERNAL);
        let parts = ["a.xml", "_rels/.rels", "ppt/slideMasters/_rels/slideMaster1.xml.RELS", "ppt/charts/_rels/chart1.xml.rels"];
        let new = after(&parts.map(|name| (name, picture.as_str())), false).unwrap();
        assert_eq!(new.iter().map(|(_, text)| *text != picture).collect::<Vec<_>>(), [false, true, true, true]);
    }

    #[test]
    fn lists_of_colours_come_from_the_presentation() {
        let settings = |table: &str| {
            format!(r#"<s xmlns:c="a"><c:config-item c:name="ColorTableURL">{table}</c:config-item><c:config-item c:name="b">http://a</c:config-item></s>"#)
        };
        let new = |table: &str| after(&[("settings.xml", &settings(table))], true).unwrap().remove(0).1;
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
        cut(&file, false).unwrap();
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
        cut(&file, false).unwrap();
        assert_eq!([raw(0), raw(2)], before);
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
    }

    #[test]
    fn what_cant_be_read_safely_is_damaged() {
        let picture = r#"<a href="http://a"/>"#;
        for xml in [
            format!(r#"<!DOCTYPE a [<!ENTITY b "http://a">]>{picture}"#),
            format!(r#"<?xml version="1.0" encoding="UTF-7"?>{picture}"#),
            r#"<a href="&b;"/>"#.into(),
            r#"<a href="http://a" href="b"/>"#.into(),
            "<a><b></a>".into(),
            "<a".into(),
        ] {
            assert!(matches!(after(&[("content.xml", &xml)], true), Err(Problem::Failed(_))), "{xml}");
        }
        assert!(matches!(after(&[("_rels/.rels/[0].piece", "<a/>")], false), Err(Problem::Failed(_))));
        let (_folder, file) = deck(&[("content.xml", "<a/>"), ("contenu.xml", picture)]);
        let bytes = std::fs::read(&file).unwrap();
        let twice = bytes.windows(11).enumerate().filter(|(_, name)| *name == b"contenu.xml").map(|(at, _)| at + 6).collect::<Vec<_>>();
        let mut bytes = bytes;
        twice.iter().for_each(|at| bytes[*at] = b't');
        std::fs::write(&file, bytes).unwrap();
        assert!(matches!(cut(&file, true), Err(Problem::Failed(_))));
    }
}
