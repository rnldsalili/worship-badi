//! FreeShow `.show` files: JSON, `["<id>", {show}]`.
use super::{slide_lines, token};
use crate::db::Song;
use crate::songfile::{Refused, tidy};
use anyhow::{Result, bail};
use serde_json::Value;

/// The show object of a FreeShow file (or of the object alone); None if it isn't one.
pub fn show(bytes: &[u8]) -> Option<Value> {
    if !bytes.starts_with(b"[") && !bytes.starts_with(b"{") {
        return None;
    }
    let show = match serde_json::from_slice(bytes).ok()? {
        Value::Array(items) => items.into_iter().find(Value::is_object)?,
        other => other,
    };
    show.get("slides")?.is_object().then_some(show)
}

/// The active layout's slides in order, each a group's slide followed by its `children`. A
/// group comes once in the lyrics and as often as the layout repeats it in the arrangement;
/// groups sharing a name are numbered ("Verse 1", "Verse 2"), as FreeShow shows them.
pub fn song(show: &Value) -> Result<Song> {
    let slides = &show["slides"];
    let layouts = show["layouts"].as_object();
    let active = show["settings"]["activeLayout"].as_str().unwrap_or("");
    let layout = layouts.and_then(|l| l.get(active).or_else(|| l.values().next()));
    let order: Vec<&str> = match layout {
        Some(layout) => layout["slides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["disabled"] != true)
            .filter_map(|s| s["id"].as_str())
            .filter(|id| slides.get(id).is_some())
            .collect(),
        // shortcut: with no layout the groups come in id order, not the show's; find FreeShow's order if such files turn up.
        None => {
            let groups = slides.as_object().into_iter().flatten().filter(|(_, s)| !s["group"].is_null());
            groups.map(|(id, _)| id.as_str()).collect()
        }
    };
    let mut groups: Vec<&str> = Vec::new();
    for id in &order {
        if !groups.contains(id) {
            groups.push(id);
        }
    }
    if groups.is_empty() {
        bail!(Refused(tk!("no lyrics found")));
    }
    let names: Vec<String> = groups
        .iter()
        .map(|id| {
            let (group, global) = (text(&slides[*id]["group"]), text(&slides[*id]["globalGroup"]));
            let mut chars = global.chars();
            let global = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            [group, global].into_iter().find(|n| !n.is_empty()).unwrap_or_else(|| "Other".into())
        })
        .collect();
    let labels: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| match names.iter().filter(|n| *n == name).count() {
            1 => name.clone(),
            _ => format!("{name} {}", names[..=i].iter().filter(|n| *n == name).count()),
        })
        .collect();
    let mut lines = Vec::new();
    for (id, label) in groups.iter().zip(&labels) {
        lines.push(format!("[{label}]"));
        let children = slides[*id]["children"].as_array().into_iter().flatten().filter_map(Value::as_str);
        for slide in std::iter::once(*id).chain(children) {
            let items = slides[slide]["items"].as_array().into_iter().flatten();
            for line in items.flat_map(|i| i["lines"].as_array()).flatten() {
                let runs = line["text"].as_array().into_iter().flatten();
                let words: String = runs.filter_map(|t| t["value"].as_str()).collect();
                lines.extend(slide_lines(&words));
            }
            lines.push(String::new());
        }
    }
    let tokens: Vec<String> =
        order.iter().filter_map(|id| groups.iter().position(|g| g == id)).map(|i| token(&labels[i])).collect();
    let in_order = tokens.iter().eq(&labels.iter().map(|l| token(l)).collect::<Vec<_>>());
    let meta = &show["meta"];
    let mut authors: Vec<String> = Vec::new();
    for name in [text(&meta["author"]), text(&meta["composer"])] {
        if !name.is_empty() && !authors.contains(&name) {
            authors.push(name);
        }
    }
    let copyright = text(&meta["copyright"]);
    let title = text(&meta["title"]);
    Ok(Song {
        title: if title.is_empty() { text(&show["name"]) } else { title },
        author: if authors.is_empty() { text(&meta["artist"]) } else { authors.join(", ") },
        copyright: if copyright.is_empty() { text(&meta["publisher"]) } else { copyright },
        ccli: text(&meta["CCLI"]),
        arrangement: if in_order { String::new() } else { tokens.join(" ") },
        lyrics: tidy(lines),
        ..Song::default()
    })
}

/// A string or number field as text.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::songfile::parse;

    const SHOW: &str = r#"["show1", {
      "name": "Amazing Grace (file)",
      "settings": {"activeLayout": "L2", "template": null},
      "meta": {"title": "Amazing Grace", "author": "John Newton", "composer": "Edwin Excell", "copyright": "Public Domain", "CCLI": 22025},
      "slides": {
        "s1": {"group": "Verse", "items": [{"type": "text", "lines": [{"align": "", "text": [{"value": "Amazing ", "style": ""},
               {"value": "grace", "style": ""}]}, {"text": [{"value": "how sweet"}]}]}], "children": ["s1b"]},
        "s1b": {"group": null, "items": [{"lines": [{"text": [{"value": "the sound"}]}, {"text": [{"value": ""}]}]}]},
        "s2": {"group": "Chorus", "items": [{"lines": [{"text": [{"value": "My chains"}]}]}, {"type": "media"}]},
        "s3": {"group": "Verse", "items": [{"lines": [{"text": [{"value": "Twas grace"}]}]}]},
        "s4": {"group": "", "globalGroup": "tag", "items": [{"lines": [{"text": [{"value": "Tag line"}]}]}]}
      },
      "layouts": {
        "L1": {"name": "Default", "slides": [{"id": "s1"}, {"id": "s2"}, {"id": "s3"}, {"id": "s4"}]},
        "L2": {"name": "Sunday", "slides": [{"id": "s1"}, {"id": "s2"}, {"id": "s3"}, {"id": "s2"}, {"id": "s4", "disabled": true}]}
      }
    }]"#;

    #[test]
    fn freeshow_show() {
        let s = parse("grace.show", SHOW.as_bytes()).unwrap();
        assert_eq!((s.title.as_str(), s.author.as_str()), ("Amazing Grace", "John Newton, Edwin Excell"));
        assert_eq!((s.copyright.as_str(), s.ccli.as_str()), ("Public Domain", "22025"));
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\nthe sound\n\n[Chorus]\nMy chains\n\n[Verse 2]\nTwas grace");
        assert_eq!(s.arrangement, "Verse1 Chorus Verse2 Chorus");
        // A layout in lyrics order needs no arrangement; recognised by content whatever the name.
        let s = parse("grace.json", SHOW.replace("\"activeLayout\": \"L2\"", "\"activeLayout\": \"L1\"").as_bytes()).unwrap();
        assert_eq!(s.arrangement, "");
        assert!(s.lyrics.ends_with("[Verse 2]\nTwas grace\n\n[Tag]\nTag line"), "{}", s.lyrics);
    }
}
