//! PowerPoint `.pptx` and Word `.docx`: text only, one song per file. Both are zip files, read
//! from memory: only the parts holding the text are inflated.
use super::{attr, reference, slide_lines};
use crate::db::Song;
use crate::songfile::lyrics;
use anyhow::{Context, Result, bail};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use zip::ZipArchive;
use zip::result::ZipError;

/// Most a file may unpack to, and most entries: its images unpack too.
pub const MAX_UNPACKED: u64 = 1 << 30;
pub const MAX_ENTRIES: usize = 10_000;
/// Most its words may unpack to, as they are read whole.
const MAX_TEXT: u64 = 64 << 20;

pub fn parse(name: &str, bytes: &[u8]) -> Result<Song> {
    parse_within(name, bytes, MAX_UNPACKED)
}

fn parse_within(name: &str, bytes: &[u8], max: u64) -> Result<Song> {
    let lines: Vec<String> = match read(bytes, max)? {
        Words::Document(text) => {
            let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            return crate::songfile::parse(&format!("{stem}.txt"), text.as_bytes());
        }
        Words::Slides(slides) => slides.into_iter().flat_map(|slide| slide_lines(&slide).chain([String::new()]).collect::<Vec<_>>()).collect(),
    };
    Ok(Song { lyrics: lyrics(lines.iter().map(String::as_str)), ..Song::default() })
}

pub fn text(bytes: &[u8]) -> Result<String> {
    Ok(match read(bytes, MAX_UNPACKED)? {
        Words::Document(text) => text,
        Words::Slides(slides) => {
            let slides = slides.iter().map(|slide| slide_lines(slide).collect::<Vec<_>>().join("\n"));
            slides.filter(|slide| !slide.is_empty()).collect::<Vec<_>>().join("\n\n")
        }
    })
}

enum Words {
    Document(String),
    Slides(Vec<String>),
}

fn read(bytes: &[u8], max: u64) -> Result<Words> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("not a readable zip file")?;
    // The checks `backup::unzip` makes, though nothing is written: names, links, entry count, declared size.
    crate::backup::checked(&mut zip, max, MAX_ENTRIES).context("not a readable zip file")?;
    let mut left = max.min(MAX_TEXT);
    // A part's bytes, None if the zip has no such file; never more than that in all, whatever the
    // headers say.
    let mut part = |name: &str| -> Result<Option<Vec<u8>>> {
        let mut entry = match zip.by_name(name) {
            Ok(entry) => entry,
            Err(ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(e).context("not a readable zip file"),
        };
        let mut bytes = Vec::new();
        (&mut entry).take(left.saturating_add(1)).read_to_end(&mut bytes).with_context(|| format!("can't read {name}"))?;
        left = left.checked_sub(bytes.len() as u64).ok_or_else(|| crate::backup::too_big(max, MAX_ENTRIES))?;
        Ok(Some(bytes))
    };
    if let Some(xml) = part("word/document.xml")?.and_then(|b| String::from_utf8(b).ok()) {
        return Ok(Words::Document(paragraphs(&xml)));
    }
    let mut text = |name: &str| part(name).map(|b| b.and_then(|b| String::from_utf8(b).ok()).unwrap_or_default());
    let order = slide_order(&text("ppt/_rels/presentation.xml.rels")?, &text("ppt/presentation.xml")?);
    let mut slides = Vec::new();
    for slide in order {
        let xml = part(&slide)?.with_context(|| format!("can't read {slide}"))?;
        let xml = String::from_utf8(xml).with_context(|| format!("can't read {slide}"))?;
        slides.push(paragraphs(&xml));
    }
    if slides.is_empty() {
        bail!("not a PowerPoint or Word file");
    }
    Ok(Words::Slides(slides))
}

/// The slides of a presentation that show, and all of them with the hidden ones. `zip` has passed `backup::checked`.
pub fn count_slides<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<(u32, u32)> {
    let mut start = |name: &str, most: u64| -> Result<String> {
        let mut bytes = Vec::new();
        let entry = zip.by_name(name).with_context(|| format!("can't read {name}"))?;
        entry.take(most).read_to_end(&mut bytes).with_context(|| format!("can't read {name}"))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let order = slide_order(&start("ppt/_rels/presentation.xml.rels", MAX_TEXT)?, &start("ppt/presentation.xml", MAX_TEXT)?);
    let mut visible = 0;
    for slide in &order {
        visible += u32::from(!is_hidden(&start(slide, SLIDE_START)?));
    }
    Ok((visible, order.len() as u32))
}

/// Enough of a slide's XML for its first element.
const SLIDE_START: u64 = 64 << 10;

fn is_hidden(slide: &str) -> bool {
    let mut reader = Reader::from_str(slide);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) => return matches!(attr(&e, "show").as_str(), "0" | "false"),
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

/// The slide parts in show order: `presentation.xml` lists slide relationship ids, which
/// `_rels/presentation.xml.rels` maps to parts.
fn slide_order(rels: &str, presentation: &str) -> Vec<String> {
    let rels = elements(rels, "Relationship");
    let targets: HashMap<String, String> = rels.iter().map(|e| (attr(e, "Id"), attr(e, "Target"))).collect();
    elements(presentation, "sldId")
        .iter()
        .filter_map(|e| targets.get(&attr(e, "r:id")))
        // Only parts inside the presentation.
        .filter(|t| !t.contains(".."))
        .map(|t| t.strip_prefix('/').map_or_else(|| format!("ppt/{t}"), str::to_owned))
        .collect()
}

fn elements(xml: &str, name: &str) -> Vec<BytesStart<'static>> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == name => out.push(e.into_owned()),
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// A Word document's or a slide's text: a line per paragraph (`w:p`, `a:p`), words from the
/// `t` runs, `br` breaking lines and a run's `tab` as a space. AlternateContent fallbacks repeat
/// the text before them, and a slide's fields (`fld`) are its number and the date, so both are skipped.
fn paragraphs(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    let (mut out, mut in_text, mut in_run, mut skipped) = (String::new(), false, false, 0);
    while let Ok(event) = reader.read_event() {
        let name: &str = match &event {
            Event::Start(e) | Event::Empty(e) => e.local_name().into_inner(),
            Event::End(e) => e.local_name().into_inner(),
            Event::Eof => break,
            _ => "",
        };
        match (&event, name) {
            (Event::Start(_), "Fallback" | "fld") => skipped += 1,
            (Event::End(_), "Fallback" | "fld") => skipped -= 1,
            _ if skipped > 0 => {}
            (Event::Start(_), "t") => in_text = true,
            (Event::End(_), "t") => in_text = false,
            (Event::Start(_), "r") => in_run = true,
            (Event::End(_), "r") => in_run = false,
            (Event::Text(t), _) if in_text => out += &t.clone().into_inner(),
            (Event::GeneralRef(r), _) if in_text => out += &reference(r),
            (Event::Start(_) | Event::Empty(_), "br" | "cr") => out.push('\n'),
            (Event::Empty(_), "tab") if in_run => out.push(' '),
            (Event::Empty(_), "noBreakHyphen") => out.push('-'),
            (Event::End(_) | Event::Empty(_), "p") => out.push('\n'),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::songimport::temp_dir;

    fn office_bytes(parts: &[(&str, &str)]) -> Vec<u8> {
        let dir = temp_dir("office-test").unwrap();
        for (path, xml) in parts {
            let path = dir.join("src").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, xml).unwrap();
        }
        let file = dir.join("file.zip");
        crate::backup::zip_dir(&dir.join("src"), false, &file).unwrap();
        std::fs::read(&file).unwrap()
    }

    fn office_file(name: &str, parts: &[(&str, &str)]) -> Result<Song> {
        crate::songfile::parse(name, &office_bytes(parts))
    }

    #[test]
    fn a_file_unpacking_to_more_than_its_headers_say_is_cut_off() {
        let slide = |text: &str| format!("<p:sld xmlns:a=\"a\" xmlns:p=\"p\"><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>");
        let presentation = "<p:presentation xmlns:p=\"p\" xmlns:r=\"r\"><p:sldIdLst><p:sldId r:id=\"rId1\"/>\
            <p:sldId r:id=\"rId2\"/></p:sldIdLst></p:presentation>";
        let rels = "<Relationships><Relationship Id=\"rId1\" Target=\"slides/slide1.xml\"/>\
            <Relationship Id=\"rId2\" Target=\"slides/slide2.xml\"/></Relationships>";
        let (one, two) = (slide(&"la ".repeat(100)), slide(&"lo ".repeat(100)));
        let parts = [("ppt/presentation.xml", presentation), ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", one.as_str()), ("ppt/slides/slide2.xml", two.as_str())];
        let total: usize = parts.iter().map(|(_, xml)| xml.len()).sum();
        let mut bytes = office_bytes(&parts);
        assert!(parse_within("x.pptx", &bytes, total as u64).is_ok());
        // Every central directory entry claims 1 byte unpacked: the declared total passes, but zip stops reading past it.
        let mut at = 0;
        while let Some(i) = bytes[at..].windows(4).position(|w| w == b"PK\x01\x02") {
            bytes[at + i + 24..at + i + 28].copy_from_slice(&1u32.to_le_bytes());
            at += i + 4;
        }
        let e = parse_within("x.pptx", &bytes, total as u64 - 1).unwrap_err();
        assert!(format!("{e:#}").contains("larger than its declared"), "{e:#}");
    }

    #[test]
    fn powerpoint_slides_in_show_order() {
        let ns = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
        let slide = |paras: &str| format!("<p:sld {ns}><p:cSld><p:spTree><p:sp><p:txBody>{paras}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>");
        let first = slide(
            "<a:p><a:r><a:t>Verse 1</a:t></a:r></a:p><a:p><a:r><a:t>Amazing </a:t></a:r><a:r><a:t>grace</a:t></a:r>\
             <a:br><a:rPr lang=\"en-US\"/></a:br><a:r><a:t>how sweet &amp; true</a:t></a:r></a:p><a:p/>",
        );
        // Its number and the date are no words of the song.
        let second = slide(
            "<a:p><a:r><a:t>the sound</a:t></a:r></a:p><a:p><a:fld id=\"{1}\" type=\"datetime1\"><a:rPr/><a:t>12/17/2026</a:t></a:fld></a:p>\
             <a:p><a:fld id=\"{2}\" type=\"slidenum\"><a:rPr/><a:t>2</a:t></a:fld></a:p>",
        );
        let presentation = format!(
            "<p:presentation {ns} xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
             <p:sldIdLst><p:sldId id=\"257\" r:id=\"rId3\"/><p:sldId id=\"256\" r:id=\"rId2\"/><p:sldId id=\"258\" r:id=\"rId9\"/></p:sldIdLst></p:presentation>"
        );
        let rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                    <Relationship Id=\"rId2\" Target=\"slides/slide1.xml\"/><Relationship Id=\"rId3\" Target=\"/ppt/slides/slide2.xml\"/>\
                    <Relationship Id=\"rId9\" Target=\"../../outside.xml\"/></Relationships>";
        let parts = [
            ("ppt/presentation.xml", presentation.as_str()),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", second.as_str()),
            ("ppt/slides/slide2.xml", first.as_str()),
        ];
        let s = office_file("Grace.pptx", &parts).unwrap();
        assert_eq!(s.title, "Grace");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet & true\n\nthe sound");
        assert_eq!(text(&office_bytes(&parts)).unwrap(), "Verse 1\nAmazing grace\nhow sweet & true\n\nthe sound");
    }

    #[test]
    fn hidden_slides_are_counted_apart() {
        let entries: String = (1..=4).map(|n| format!("<p:sldId r:id=\"rId{n}\"/>")).collect();
        let rels: String = (1..=4).map(|n| format!("<Relationship Id=\"rId{n}\" Target=\"slides/slide{n}.xml\"/>")).collect();
        let presentation = format!("<p:presentation xmlns:p=\"p\" xmlns:r=\"r\"><p:sldIdLst>{entries}</p:sldIdLst></p:presentation>");
        let rels = format!("<Relationships>{rels}</Relationships>");
        // Longer than what is read of a slide, and cut in the middle of a letter.
        let long = format!("<?xml version=\"1.0\"?><p:sld xmlns:p=\"p\" show=\"0\">{}</p:sld>", "é".repeat(SLIDE_START as usize));
        let parts = [("ppt/presentation.xml", presentation.as_str()), ("ppt/_rels/presentation.xml.rels", rels.as_str()),
            ("ppt/slides/slide1.xml", "<p:sld xmlns:p=\"p\"><p:show show=\"0\"/></p:sld>"), ("ppt/slides/slide2.xml", long.as_str()),
            ("ppt/slides/slide3.xml", "<p:sld xmlns:p=\"p\" show=\"1\"/>"), ("ppt/slides/slide4.xml", "<p:sld show='false'/>")];
        let count = |parts: &[(&str, &str)]| count_slides(&mut ZipArchive::new(Cursor::new(office_bytes(parts))).unwrap());
        assert_eq!(count(&parts).unwrap(), (2, 4));
        assert!(count(&parts[..5]).is_err() && count(&[("word/document.xml", "<w:document/>")]).is_err());
    }

    #[test]
    fn word_document_reads_like_text() {
        let doc = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><w:body>
            <w:p><w:r><w:t>Amazing Grace</w:t></w:r></w:p><w:p/>
            <w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr><w:r><w:t>Verse 1</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Amazing </w:t></w:r><w:r><w:t>grace</w:t><w:br/><w:t>3</w:t><w:noBreakHyphen/><w:t>4</w:t><w:tab/><w:t>sweet</w:t></w:r></w:p>
            <w:p></w:p>
            <w:p><w:r><w:t>Chorus</w:t></w:r></w:p>
            <w:p><mc:AlternateContent><mc:Choice><w:r><w:t>My chains</w:t></w:r></mc:Choice>
            <mc:Fallback><w:r><w:t>My chains</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>
            </w:body></w:document>"#;
        let s = office_file("grace.docx", &[("word/document.xml", doc)]).unwrap();
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\n3-4 sweet\n\n[Chorus]\nMy chains");
        let notes = text(&office_bytes(&[("word/document.xml", doc)])).unwrap();
        assert_eq!(notes, "Amazing Grace\n\nVerse 1\nAmazing grace\n3-4 sweet\n\nChorus\nMy chains\n");
        assert!(office_file("x.pptx", &[("hello.txt", "hi")]).is_err());
    }
}
