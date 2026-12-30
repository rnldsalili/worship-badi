use super::*;
use crate::bible::{Reference, split_text};
use crate::db::ServiceItem;
use crate::songfile::Refused;
use std::path::PathBuf;

struct PassagesNotice;

const MAX_NAMED: usize = 5;

/// `text` with a blank line between slides: each of its slides as it is when it is short enough to read, else a slide
/// for each of its lines (a Word document has no blank lines between paragraphs), long ones cut after a sentence.
pub(super) fn split_slides(text: &str) -> String {
    let mut slides = vec![];
    for slide in service::custom_slides(text) {
        match slide.chars().count() <= scripture::MAX_SLIDE_CHARS {
            true => slides.push(slide),
            false => slides.extend(slide.lines().flat_map(|line| split_text(line.trim(), scripture::MAX_SLIDE_CHARS))),
        }
    }
    slides.join("\n\n")
}

impl Operator {
    /// Nothing is saved yet when Enter opens it as notes.
    pub(super) fn ask_office(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = commands::file_name(&path);
        if crate::songimport::is_presentation(&path) {
            return self.ask_presentation(name, path, window, cx);
        }
        let this = cx.entity().downgrade();
        dialog::open(None, window, cx, move |_, _| {
            let song = path.clone();
            let song = Button::new("song").label(t!("Song|dropped file")).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                settings::import_song_files(vec![song.clone()], None, window, cx);
            });
            let what = t!("A sermon opens as slides that you can change before you save them. A song goes into your library.");
            let body = div().typed(Type::Body).child(words(what));
            let (this, path) = (this.clone(), path.clone());
            Dialog::new(t!("What is \"%{name}\"?", name = name), body).extra(song).main(t!("Sermon|dropped file"), move |window, cx| {
                window.close_dialog(cx);
                _ = this.update(cx, |this, cx| this.open_notes(path.clone(), window, cx));
            })
        });
    }

    fn ask_presentation(&mut self, name: String, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        dialog::open(None, window, cx, move |_, _| {
            let (sermon, song, notes) = (path.clone(), path.clone(), this.clone());
            let sermon = Button::new("sermon").label(t!("Sermon text")).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                _ = notes.update(cx, |this, cx| this.open_notes(sermon.clone(), window, cx));
            });
            let song = Button::new("song").label(t!("Song|dropped file")).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                settings::import_song_files(vec![song.clone()], None, window, cx);
            });
            let slides = t!("\"Slides as they look\" adds a picture of each slide to Media. Animations, video and sound won't play.");
            let text = t!("\"Sermon text\" reads only the words, so you can edit them. \"Song\" adds only the words to your library.");
            let body = v_flex().gap_2().typed(Type::Body).child(words(slides)).child(words(text));
            let (this, path) = (this.clone(), path.clone());
            Dialog::new(t!("How do you want to add \"%{name}\"?", name = name), body)
                .width(500.)
                .extra(sermon)
                .extra(song)
                .main(t!("Slides as they look"), move |window, cx| {
                    window.close_dialog(cx);
                    _ = this.update(cx, |this, cx| this.import_media_files(vec![path.clone()], true, window, cx));
                })
        });
    }

    fn open_notes(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (path, text) = cx
                .background_spawn(async move {
                    let text = crate::songimport::notes(&path).map(|text| match crate::songimport::is_presentation(&path) {
                        true => text,
                        false => split_slides(&text),
                    });
                    (path, text)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| match text {
                Ok(text) => {
                    let title = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                    this.edit_item(0, Item::Custom { title, text, theme_id: None, advance: None }, None, window, cx);
                }
                Err(e) => {
                    log::error!("can't read {}: {e:#}", path.display());
                    let reason = e.downcast_ref::<Refused>().map_or(tk!("damaged, or not a Word or PowerPoint file"), |refused| refused.0);
                    let message = t!("%{file} couldn't be read: %{reason}", file = commands::file_name(&path), reason = t!(reason));
                    Notice::warning(message).show(window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn split_item_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.item_editor else { return };
        ed.notes = true;
        ed.text.update(cx, |state, cx| {
            let split = split_slides(&state.value());
            if split != *state.value() {
                state.replace_all(split, window, cx);
            }
        });
    }

    pub(super) fn offer_passages(&mut self, id: i64, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(file), Some(&(bible, _))) = (self.db.file(), self.bibles.get(self.bible_ix)) else { return };
        let books = self.books.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_spawn(async move { anyhow::Ok(order::passages(&Db::open_read_only(&file)?, &text, Some(bible), &books)) })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(found) = this.report(found, window, cx).filter(|found| !found.is_empty()) {
                    this.show_passages(id, found, window, cx);
                }
            });
        })
        .detach();
    }

    fn show_passages(&mut self, id: i64, found: Vec<Reference>, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<Item> = found.iter().filter_map(|r| self.passage(r)).collect();
        let labels = items.iter().filter_map(|item| if let Item::Passage { label, .. } = item { Some(label.clone()) } else { None });
        let mut named: Vec<String> = labels.take(MAX_NAMED).collect();
        named.extend((items.len() > MAX_NAMED).then(|| "…".into()));
        let message = t!("Bible passages in the notes: %{count} (%{passages})", count = items.len(), passages = named.join("; "));
        self.passages = Some((id, items));
        let this = cx.entity().downgrade();
        let note = Notice::info(message).id::<PassagesNotice>().action(t!("Add to service"), move |window, cx| {
            _ = this.update(cx, |this, cx| this.add_passages(window, cx));
        });
        note.show(window, cx);
    }

    pub fn add_passages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, items)) = self.passages.take() else { return };
        if self.ix_of(Some(id)).is_some() {
            self.service_sel = Some(id);
        }
        self.add_items(items.into_iter().map(ServiceItem::new).collect(), window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{scripture::MAX_SLIDE_CHARS, split_slides};

    #[test]
    fn notes_are_split_where_a_slide_would_be_too_long() {
        assert_eq!(split_slides("Welcome\nto church\n\n\nGrace\n"), "Welcome\nto church\n\nGrace");
        assert_eq!(split_slides(""), "");
        let sentence = "God so loved the world that he gave his only Son, and whoever believes in him shall live. ";
        let notes = format!("Grace\n{}\n2. Faith", sentence.repeat(6).trim());
        let split = split_slides(&notes);
        let slides: Vec<&str> = split.split("\n\n").collect();
        assert_eq!((slides[0], slides[slides.len() - 1], slides.len()), ("Grace", "2. Faith", 4));
        assert!(slides[1..3].iter().all(|s| s.ends_with("live.") && s.chars().count() <= MAX_SLIDE_CHARS), "{slides:?}");
        assert_eq!(split.split_whitespace().collect::<Vec<_>>(), notes.split_whitespace().collect::<Vec<_>>());
    }
}
