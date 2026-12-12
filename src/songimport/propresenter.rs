//! ProPresenter 6 (`.pro6`, XML) and 7 (`.pro`, protobuf) presentations.
use super::{attr, rtf, slide_lines, token};
use crate::db::Song;
use crate::songfile::tidy;
use anyhow::{Context, Result, bail};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;

// ---- ProPresenter 7 ------------------------------------------------------------------------

/// A protobuf field's value. Fixed-size fields (doubles, mostly) are skipped as nothing here
/// needs them.
#[derive(Clone, Copy)]
enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// A protobuf message read with no schema: its fields in file order.
#[derive(Clone)]
struct Message<'a>(Vec<(u64, Value<'a>)>);

impl<'a> Message<'a> {
    fn parse(mut b: &'a [u8]) -> Result<Self> {
        fn varint(b: &mut &[u8]) -> Result<u64> {
            let mut n = 0u64;
            for shift in (0..64).step_by(7) {
                let (&byte, rest) = b.split_first().context("cut short")?;
                *b = rest;
                n |= u64::from(byte & 0x7F) << shift;
                if byte < 0x80 {
                    return Ok(n);
                }
            }
            bail!("varint too long")
        }
        fn take<'a>(b: &mut &'a [u8], n: u64) -> Result<&'a [u8]> {
            let n = usize::try_from(n)?;
            if n > b.len() {
                bail!("cut short");
            }
            let (head, rest) = b.split_at(n);
            *b = rest;
            Ok(head)
        }
        let mut fields = Vec::new();
        while !b.is_empty() {
            let key = varint(&mut b)?;
            let (number, value) = match key & 7 {
                0 => (key >> 3, Value::Int(varint(&mut b)?)),
                1 => {
                    take(&mut b, 8)?;
                    continue;
                }
                2 => {
                    let n = varint(&mut b)?;
                    (key >> 3, Value::Bytes(take(&mut b, n)?))
                }
                5 => {
                    take(&mut b, 4)?;
                    continue;
                }
                wire => bail!("wire type {wire}"),
            };
            if number == 0 {
                bail!("field 0");
            }
            fields.push((number, value));
        }
        Ok(Message(fields))
    }

    fn bytes(&self, number: u64) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0.iter().filter_map(move |&(n, v)| match v {
            Value::Bytes(b) if n == number => Some(b),
            _ => None,
        })
    }

    /// Field `number`'s messages; one that doesn't read is left out.
    fn all(&self, number: u64) -> impl Iterator<Item = Message<'a>> + '_ {
        self.bytes(number).filter_map(|b| Message::parse(b).ok())
    }

    fn one(&self, number: u64) -> Option<Message<'a>> {
        self.all(number).next()
    }

    fn string(&self, number: u64) -> String {
        self.bytes(number).next().map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default()
    }

    fn int(&self, number: u64) -> u64 {
        let mut ints = self.0.iter().filter(|(n, _)| *n == number);
        ints.find_map(|&(_, v)| if let Value::Int(i) = v { Some(i) } else { None }).unwrap_or(0)
    }

    /// A `UUID { string string = 1; }` field as its text.
    fn uuid(&self, number: u64) -> String {
        self.one(number).map(|u| u.string(1)).unwrap_or_default()
    }
}

/// A ProPresenter 7 `rv.data.Presentation`. Field numbers come from the community's reverse
/// engineered definitions (github.com/greyshirtguy/ProPresenter7-Proto):
/// Presentation: name 3, selected_arrangement 10, arrangements 11, cue_groups 12, cues 13, ccli 14.
/// CCLI: author 1, song_title 3, publisher 4, copyright_year 5, song_number 6.
/// Arrangement: uuid 1, group_identifiers 3. CueGroup: group 1 (Group: uuid 1, name 2), cue_identifiers 2.
/// UUID: string 1. Cue: uuid 1, actions 10. A cue's text is at Action.slide 23 → SlideType.presentation 2
/// → PresentationSlide.base_slide 1 → Slide.elements 1 → Slide.Element.element 1 → Graphics.Element.text 13
/// → Graphics.Text.rtf_data 5.
pub fn pro7(bytes: &[u8]) -> Result<Song> {
    const TEXT: [u64; 7] = [10, 23, 2, 1, 1, 1, 13];
    let p = Message::parse(bytes).context("not a ProPresenter 7 presentation")?;
    let cues: HashMap<String, Vec<String>> = p
        .all(13)
        .map(|cue| {
            let mut level = vec![cue.clone()];
            for n in TEXT {
                level = level.iter().flat_map(|m| m.all(n).collect::<Vec<_>>()).collect();
            }
            let texts: Vec<String> =
                level.iter().flat_map(|t| t.bytes(5).map(|r| rtf::text(&String::from_utf8_lossy(r)))).collect();
            (cue.uuid(1), texts.iter().flat_map(|t| slide_lines(t)).collect())
        })
        .collect();
    let (mut lines, mut labels) = (Vec::new(), HashMap::new());
    for cue_group in p.all(12) {
        let group = cue_group.one(1).unwrap_or(Message(vec![]));
        let label = section(group.string(2), &lines);
        if !label.is_empty() {
            lines.push(format!("[{label}]"));
        }
        for id in cue_group.all(2).map(|u| u.string(1)) {
            lines.extend(cues.get(&id).into_iter().flatten().cloned());
            lines.push(String::new());
        }
        labels.insert(group.uuid(1), label);
    }
    if labels.is_empty() || cues.is_empty() {
        bail!("not a ProPresenter 7 presentation (no slide groups)");
    }
    let arrangements: Vec<Message> = p.all(11).collect();
    let selected = p.uuid(10);
    let order = arrangements.iter().find(|a| a.uuid(1) == selected).or(arrangements.first());
    let order: Vec<String> = order
        .into_iter()
        .flat_map(|a| a.all(3).map(|u| u.string(1)).collect::<Vec<_>>())
        .filter_map(|id| labels.get(&id).filter(|l| !l.is_empty()).map(|l| token(l)))
        .collect();
    let ccli = p.one(14).unwrap_or(Message(vec![]));
    let year = Some(ccli.int(5)).filter(|&y| y > 0).map(|y| y.to_string()).unwrap_or_default();
    let title = p.string(3);
    Ok(Song {
        title: if title.is_empty() { ccli.string(3) } else { title },
        author: ccli.string(1),
        copyright: format!("{year} {}", ccli.string(4)).trim().to_string(),
        ccli: Some(ccli.int(6)).filter(|&n| n > 0).map(|n| n.to_string()).unwrap_or_default(),
        arrangement: order.join(" "),
        lyrics: tidy(lines),
        ..Song::default()
    })
}

/// A group's name as a section label. Unnamed text only stays apart from the section above it at
/// the very top, so later unnamed groups are "Other".
fn section(name: String, lines: &[String]) -> String {
    if name.is_empty() && !lines.is_empty() { "Other".into() } else { name }
}

// ---- ProPresenter 6 ------------------------------------------------------------------------

/// A ProPresenter 6 document: CCLI attributes on the root, `RVSlideGrouping`s (name, uuid) of
/// `RVDisplaySlide`s whose `RVTextElement`s hold base64 `RTFData` (else `PlainText`, else the
/// Windows `WinFlowData`), and `RVSongArrangement`s listing group uuids; the first is the order.
pub fn pro6(bytes: &[u8]) -> Result<Song> {
    let xml = String::from_utf8_lossy(bytes);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().check_end_names = false;
    let mut song = Song::default();
    let (mut year, mut publisher, mut found) = (String::new(), String::new(), false);
    // (uuid, label, slides) for each group; a slide is its lines.
    let mut groups: Vec<(String, String, Vec<Vec<String>>)> = Vec::new();
    let (mut arrangements, mut in_arrangement): (Vec<Vec<String>>, _) = (Vec::new(), false);
    // The NSString being read (its rvXMLIvarName), its text, and the text element's RTFData,
    // PlainText and WinFlowData.
    let (mut ivar, mut value, mut texts) = (None::<String>, String::new(), [const { String::new() }; 3]);
    loop {
        let event = reader.read_event().map_err(|e| anyhow::anyhow!("invalid XML: {e}"))?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let open = matches!(event, Event::Start(_));
                match e.local_name().as_ref() {
                    "RVPresentationDocument" => {
                        found = true;
                        song.title = attr(e, "CCLISongTitle");
                        song.author = attr(e, "CCLIAuthor");
                        song.ccli = attr(e, "CCLISongNumber");
                        year = attr(e, "CCLICopyrightYear");
                        publisher = attr(e, "CCLIPublisher");
                    }
                    "RVSlideGrouping" => groups.push((attr(e, "uuid"), attr(e, "name"), vec![])),
                    "RVDisplaySlide" => match groups.last_mut() {
                        Some(group) => group.2.push(vec![]),
                        None => groups.push((String::new(), String::new(), vec![vec![]])),
                    },
                    "RVTextElement" => texts = Default::default(),
                    "RVSongArrangement" => {
                        arrangements.push(vec![]);
                        in_arrangement = open;
                    }
                    "NSString" if open => {
                        ivar = Some(attr(e, "rvXMLIvarName"));
                        value.clear();
                    }
                    _ => {}
                }
            }
            Event::Text(t) if ivar.is_some() => value.push_str(&t.clone().into_inner()),
            Event::End(e) => match e.local_name().as_ref() {
                "NSString" => match ivar.take().as_deref() {
                    Some("RTFData") => texts[0] = value.clone(),
                    Some("PlainText") => texts[1] = value.clone(),
                    Some("WinFlowData") => texts[2] = value.clone(),
                    Some("") if in_arrangement => {
                        arrangements.last_mut().into_iter().for_each(|a| a.push(value.trim().into()));
                    }
                    _ => {}
                },
                "RVTextElement" => {
                    let text = element_text(&texts);
                    if let Some(slide) = groups.last_mut().and_then(|g| g.2.last_mut()) {
                        slide.extend(slide_lines(&text));
                    }
                }
                "RVSongArrangement" => in_arrangement = false,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if !found {
        bail!("not a ProPresenter 6 document");
    }
    let (mut lines, mut labels) = (Vec::new(), HashMap::new());
    for (uuid, name, slides) in groups {
        let label = section(name, &lines);
        if !label.is_empty() {
            lines.push(format!("[{label}]"));
        }
        for slide in slides {
            lines.extend(slide);
            lines.push(String::new());
        }
        labels.insert(uuid, label);
    }
    let order = arrangements.into_iter().next().unwrap_or_default();
    let tokens: Vec<String> = order.iter().filter_map(|id| labels.get(id).filter(|l| !l.is_empty()).map(|l| token(l))).collect();
    song.arrangement = tokens.join(" ");
    song.copyright = format!("{year} {publisher}").trim().to_string();
    song.lyrics = tidy(lines);
    Ok(song)
}

/// A text element's text from the first of RTFData, PlainText, WinFlowData that decodes.
fn element_text(texts: &[String; 3]) -> String {
    let [rich, plain, flow] = texts.each_ref().map(|t| base64(t).map(|b| String::from_utf8_lossy(&b).into_owned()));
    rich.filter(|t| !t.is_empty())
        .map(|t| rtf::text(&t))
        .or(plain.filter(|t| !t.is_empty()))
        .or_else(|| flow.map(|t| flow_text(&t)))
        .unwrap_or_default()
}

/// The text of a WPF FlowDocument: a line per `<Paragraph>` and `<LineBreak/>`, words from each
/// `<Run>`'s `Text` attribute or content.
fn flow_text(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    let (mut out, mut in_run) = (String::new(), false);
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) if e.local_name().as_ref() == "Run" => {
                out += &attr(&e, "Text");
                in_run = true;
            }
            Event::Empty(e) if e.local_name().as_ref() == "Run" => out += &attr(&e, "Text"),
            Event::Empty(e) if e.local_name().as_ref() == "LineBreak" => out.push('\n'),
            Event::Text(t) if in_run => out += &t.into_inner(),
            Event::GeneralRef(r) if in_run => out += &super::reference(&r),
            Event::End(e) if e.local_name().as_ref() == "Run" => in_run = false,
            Event::End(e) if e.local_name().as_ref() == "Paragraph" => out.push('\n'),
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Standard or URL-safe base64, whitespace and padding ignored; None if it isn't base64.
fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6 | u32::from(v)) & 0xFF_FFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..4 {
                out.push(if i <= chunk.len() { char::from(ABC[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
            }
        }
        out
    }

    #[test]
    fn base64_round_trip() {
        for s in ["", "a", "ab", "abc", "Amazing grace ©"] {
            assert_eq!(base64(&b64(s.as_bytes())).unwrap(), s.as_bytes(), "{s}");
        }
        assert_eq!(base64("QW1h\nemluZw=="), Some(b"Amazing".to_vec()));
        assert_eq!(base64("not*base64"), None);
    }

    #[test]
    fn pro6_document() {
        let rtf = |s: &str| b64(format!("{{\\rtf1\\ansi{{\\fonttbl\\f0 Arial;}}\\f0 {s}}}").as_bytes());
        let flow = b64(b"<FlowDocument><Paragraph><Run Text=\"Flow &amp; one\"/><LineBreak/><Run>two</Run></Paragraph></FlowDocument>");
        let xml = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<RVPresentationDocument CCLISongTitle="Amazing Grace" CCLIAuthor="John Newton" CCLIPublisher="Public Domain"
  CCLICopyrightYear="1779" CCLISongNumber="22025" versionNumber="600">
  <array rvXMLIvarName="groups">
    <RVSlideGrouping name="Verse 1" uuid="G1">
      <array rvXMLIvarName="slides">
        <RVDisplaySlide enabled="true"><array rvXMLIvarName="displayElements">
          <RVTextElement><NSString rvXMLIvarName="PlainText">{plain}</NSString><NSString rvXMLIvarName="RTFData">{one}</NSString></RVTextElement>
        </array></RVDisplaySlide>
        <RVDisplaySlide><array rvXMLIvarName="displayElements">
          <RVTextElement><NSString rvXMLIvarName="PlainText">{plain2}</NSString></RVTextElement>
        </array></RVDisplaySlide>
      </array>
    </RVSlideGrouping>
    <RVSlideGrouping name="Chorus" uuid="G2"><array rvXMLIvarName="slides"><RVDisplaySlide><array rvXMLIvarName="displayElements">
      <RVTextElement><NSString rvXMLIvarName="WinFlowData">{flow}</NSString></RVTextElement>
    </array></RVDisplaySlide></array></RVSlideGrouping>
  </array>
  <array rvXMLIvarName="arrangements">
    <RVSongArrangement name="Main" uuid="A1"><array rvXMLIvarName="groupIDs"><NSString>G1</NSString><NSString>G2</NSString><NSString>G1</NSString><NSString>G2</NSString></array></RVSongArrangement>
    <RVSongArrangement name="Short" uuid="A2"><array rvXMLIvarName="groupIDs"><NSString>G2</NSString></array></RVSongArrangement>
  </array>
</RVPresentationDocument>"#,
            plain = b64(b"ignored"),
            one = rtf("Amazing grace\\par how sweet\\par"),
            plain2 = b64(b"the sound\n\nthat saved"),
        );
        let s = crate::songfile::parse("x.pro6", xml.as_bytes()).unwrap();
        assert_eq!((s.title.as_str(), s.author.as_str(), s.ccli.as_str()), ("Amazing Grace", "John Newton", "22025"));
        assert_eq!(s.copyright, "1779 Public Domain");
        assert_eq!(s.arrangement, "Verse1 Chorus Verse1 Chorus");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\nthe sound\nthat saved\n\n[Chorus]\nFlow & one\ntwo");
        let order: Vec<String> = crate::song::parse_slides(&s.lyrics, &s.arrangement, 0).into_iter().map(|s| s.label).collect();
        assert_eq!(order, ["Verse 1", "Verse 1", "Chorus", "Verse 1", "Verse 1", "Chorus"]);
        // Recognised by content too; no CCLI title falls back to the file name.
        let bare = xml.replace("CCLISongTitle=\"Amazing Grace\"", "");
        assert_eq!(crate::songfile::parse("Grace.xml", bare.as_bytes()).unwrap().title, "Grace");
    }

    /// Protobuf bytes: a length-delimited field.
    fn field(n: u64, body: &[u8]) -> Vec<u8> {
        let mut out = varint(n << 3 | 2);
        out.extend(varint(body.len() as u64));
        out.extend(body);
        out
    }

    fn varint(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (n & 0x7F) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }

    fn uuid(id: &str) -> Vec<u8> {
        field(1, id.as_bytes())
    }

    fn cue(id: &str, rtf: &str) -> Vec<u8> {
        // Graphics.Text { rtf_data 5 } inside Element.text 13 inside Slide.Element.element 1 inside
        // Slide.elements 1 inside PresentationSlide.base_slide 1 inside SlideType.presentation 2
        // inside Action.slide 23 inside Cue.actions 10.
        let mut text = vec![0x19, 0, 0, 0, 0, 0, 0, 0xF0, 0x3F]; // a double (field 3, wire 1) to skip
        text.extend(field(5, rtf.as_bytes()));
        let mut body = field(13, &text);
        for n in [1, 1, 1, 2, 23] {
            body = field(n, &body);
        }
        let mut action = varint(9 << 3);
        action.extend(varint(11)); // Action.type, a varint
        action.extend(body);
        [field(1, &uuid(id)), field(2, b"cue name"), field(10, &action)].concat()
    }

    fn group(id: &str, name: &str, cues: &[&str]) -> Vec<u8> {
        let mut out = field(1, &[field(1, &uuid(id)), field(2, name.as_bytes())].concat());
        for c in cues {
            out.extend(field(2, &uuid(c)));
        }
        out
    }

    #[test]
    fn pro7_presentation() {
        let ccli = [field(1, b"John Newton"), field(3, b"Amazing Grace (CCLI)"), field(4, b"Public Domain"), varint(5 << 3), varint(1779), varint(6 << 3), varint(22025)].concat();
        let arrangement = |id: &str, groups: &[&str]| {
            let mut a = [field(1, &uuid(id)), field(2, b"Main")].concat();
            for g in groups {
                a.extend(field(3, &uuid(g)));
            }
            a
        };
        let pres = [
            field(1, &field(1, b"app info")),
            field(3, b"Amazing Grace"),
            field(10, &uuid("A2")),
            field(11, &arrangement("A1", &["G2"])),
            field(11, &arrangement("A2", &["G1", "G2", "G1", "G2"])),
            field(12, &group("G1", "Verse 1", &["C1", "C2"])),
            field(12, &group("G2", "Chorus", &["C3"])),
            field(13, &cue("C1", "{\\rtf1\\ansi{\\fonttbl\\f0 Arial;}\\f0 Amazing grace\\\nhow sweet}")),
            field(13, &cue("C2", "{\\rtf1 the sound}")),
            field(13, &cue("C3", "{\\rtf1 My chains are gone\\uc0\\u8232 I\\'92ve been set free}")),
            field(14, &ccli),
        ]
        .concat();
        let s = crate::songfile::parse("grace.pro", &pres).unwrap();
        assert_eq!((s.title.as_str(), s.author.as_str(), s.ccli.as_str()), ("Amazing Grace", "John Newton", "22025"));
        assert_eq!(s.copyright, "1779 Public Domain");
        assert_eq!(s.arrangement, "Verse1 Chorus Verse1 Chorus");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\nthe sound\n\n[Chorus]\nMy chains are gone\nI’ve been set free");
        // Bytes that aren't protobuf, or protobuf with no slide groups, are refused with a reason.
        assert!(pro7(&[0x0B, 0x00]).is_err());
        let err = pro7(&field(3, b"name only")).unwrap_err();
        assert!(format!("{err:#}").contains("no slide groups"), "{err:#}");
        assert!(pro7(&[0x1A, 0x05, b'a']).is_err(), "cut short");
    }
}
