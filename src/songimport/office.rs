//! PowerPoint `.pptx` and Word `.docx`: text only, one song per file. Both are zip files, which
//! `/usr/bin/ditto` unpacks into a temp folder.
use super::{attr, reference, slide_lines, temp_dir};
use crate::db::Song;
use crate::songfile::lyrics;
use anyhow::{Context, Result, bail};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A Word document reads like a text file (title line, headings, blank paragraphs between
/// slides); a presentation gives a slide per slide, titled by the file name.
pub fn parse(name: &str, bytes: &[u8]) -> Result<Song> {
    let dir = temp_dir("office")?;
    let song = unpacked(name, bytes, &dir);
    _ = std::fs::remove_dir_all(&dir);
    song
}

fn unpacked(name: &str, bytes: &[u8], dir: &Path) -> Result<Song> {
    let (zip, out) = (dir.join("in.zip"), dir.join("out"));
    std::fs::write(&zip, bytes)?;
    let unzipped = Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(&zip).arg(&out).stderr(Stdio::null()).status();
    if !unzipped.context("can't run ditto")?.success() {
        bail!("not a readable zip file");
    }
    if let Ok(xml) = std::fs::read_to_string(out.join("word/document.xml")) {
        let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return crate::songfile::parse(&format!("{stem}.txt"), paragraphs(&xml).as_bytes());
    }
    let mut lines = Vec::new();
    for slide in slide_order(&out.join("ppt")) {
        let xml = std::fs::read_to_string(&slide).with_context(|| format!("can't read {}", slide.display()))?;
        lines.extend(slide_lines(&paragraphs(&xml)));
        lines.push(String::new());
    }
    if lines.is_empty() {
        bail!("not a PowerPoint or Word file");
    }
    Ok(Song { lyrics: lyrics(lines.iter().map(String::as_str)), ..Song::default() })
}

/// The slide files in show order: `presentation.xml` lists slide relationship ids, which
/// `_rels/presentation.xml.rels` maps to files.
fn slide_order(ppt: &Path) -> Vec<PathBuf> {
    let read = |part: &str| std::fs::read_to_string(ppt.join(part)).unwrap_or_default();
    let rels = elements(&read("_rels/presentation.xml.rels"), "Relationship");
    let targets: HashMap<String, String> = rels.iter().map(|e| (attr(e, "Id"), attr(e, "Target"))).collect();
    elements(&read("presentation.xml"), "sldId")
        .iter()
        .filter_map(|e| targets.get(&attr(e, "r:id")))
        // Only files inside the unpacked presentation.
        .filter(|t| !t.contains(".."))
        .map(|t| if let Some(abs) = t.strip_prefix('/') { ppt.parent().unwrap_or(ppt).join(abs) } else { ppt.join(t) })
        .collect()
}

/// Every element called `name` (local name).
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
/// the text before them, so they are skipped.
fn paragraphs(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    let (mut out, mut in_text, mut in_run, mut fallback) = (String::new(), false, false, 0);
    while let Ok(event) = reader.read_event() {
        let name = match &event {
            Event::Start(e) | Event::Empty(e) => e.local_name().as_ref().to_string(),
            Event::End(e) => e.local_name().as_ref().to_string(),
            Event::Eof => break,
            _ => String::new(),
        };
        match (&event, name.as_str()) {
            (Event::Start(_), "Fallback") => fallback += 1,
            (Event::End(_), "Fallback") => fallback -= 1,
            _ if fallback > 0 => {}
            (Event::Start(_), "t") => in_text = true,
            (Event::End(_), "t") => in_text = false,
            (Event::Start(_), "r") => in_run = true,
            (Event::End(_), "r") => in_run = false,
            (Event::Text(t), _) if in_text => out += &t.clone().into_inner(),
            (Event::GeneralRef(r), _) if in_text => out += &reference(r),
            (Event::Start(_) | Event::Empty(_), "br" | "cr") => out.push('\n'),
            (Event::Empty(_), "tab") if in_run => out.push(' '),
            (Event::End(_) | Event::Empty(_), "p") => out.push('\n'),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zips `parts` (path, XML) with ditto into a file called `name` and parses it; None without ditto.
    fn office_file(name: &str, parts: &[(&str, &str)]) -> Option<Result<Song>> {
        if !Path::new("/usr/bin/ditto").exists() {
            eprintln!("office: skipped (no /usr/bin/ditto)");
            return None;
        }
        let dir = temp_dir("office-test").unwrap();
        for (path, xml) in parts {
            let path = dir.join("src").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, xml).unwrap();
        }
        let file = dir.join(name);
        assert!(Command::new("/usr/bin/ditto").arg("-c").arg("-k").arg(dir.join("src")).arg(&file).status().unwrap().success());
        let song = crate::songfile::parse(name, &std::fs::read(&file).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
        Some(song)
    }

    #[test]
    fn powerpoint_slides_in_show_order() {
        let ns = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
        let slide = |paras: &str| format!("<p:sld {ns}><p:cSld><p:spTree><p:sp><p:txBody>{paras}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>");
        let first = slide(
            "<a:p><a:r><a:t>Verse 1</a:t></a:r></a:p><a:p><a:r><a:t>Amazing </a:t></a:r><a:r><a:t>grace</a:t></a:r>\
             <a:br><a:rPr lang=\"en-US\"/></a:br><a:r><a:t>how sweet &amp; true</a:t></a:r></a:p><a:p/>",
        );
        let second = slide("<a:p><a:r><a:t>the sound</a:t></a:r></a:p>");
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
        let Some(song) = office_file("Grace.pptx", &parts) else { return };
        let s = song.unwrap();
        assert_eq!(s.title, "Grace");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet & true\n\nthe sound");
    }

    #[test]
    fn word_document_reads_like_text() {
        let doc = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><w:body>
            <w:p><w:r><w:t>Amazing Grace</w:t></w:r></w:p><w:p/>
            <w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr><w:r><w:t>Verse 1</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Amazing </w:t></w:r><w:r><w:t>grace</w:t><w:br/><w:t>how</w:t><w:tab/><w:t>sweet</w:t></w:r></w:p>
            <w:p></w:p>
            <w:p><w:r><w:t>Chorus</w:t></w:r></w:p>
            <w:p><mc:AlternateContent><mc:Choice><w:r><w:t>My chains</w:t></w:r></mc:Choice>
            <mc:Fallback><w:r><w:t>My chains</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>
            </w:body></w:document>"#;
        let Some(song) = office_file("grace.docx", &[("word/document.xml", doc)]) else { return };
        let s = song.unwrap();
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\n[Chorus]\nMy chains");
        // A zip that is neither is refused.
        let other = office_file("x.pptx", &[("hello.txt", "hi")]).unwrap();
        assert!(other.is_err());
    }
}
