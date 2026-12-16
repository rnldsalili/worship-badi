//! A dropped Word or PowerPoint file: a song, or a sermon's notes, which open as a new custom slide split into slides.
//! Once those are saved, the passages they name are offered for the service.
use super::*;
use crate::bible::{Reference, split_text};
use crate::db::ServiceItem;
use crate::songfile::Refused;
use gpui_kit::base::actions::Confirm;
use std::path::PathBuf;

/// The notice with the passages of the notes saved last: a newer one takes its place.
struct PassagesNotice;

/// Passages the notice names.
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
    /// Asks once what the dropped Word or PowerPoint file `path` is. Enter opens it as notes: nothing is saved yet.
    pub(super) fn ask_office(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = commands::file_name(&path);
        let slides = crate::songimport::is_presentation(&path);
        let this = cx.entity().downgrade();
        let focus = cx.focus_handle();
        let sermon = focus.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let notes = {
                let (this, path) = (this.clone(), path.clone());
                move |window: &mut Window, cx: &mut App| {
                    _ = this.update(cx, |this, cx| this.open_notes(path.clone(), window, cx));
                }
            };
            let song = {
                let path = path.clone();
                move |window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    settings::import_song_files(vec![path.clone()], window, cx);
                }
            };
            let (confirm, song_key) = (notes.clone(), song.clone());
            let body = v_flex()
                .gap_2()
                .text_sm()
                .child(t!("A sermon opens as slides that you can change before you save them. A song goes into your library."))
                .when(slides, |d| {
                    d.child(div().text_color(cx.theme().muted_foreground).child(t!(
                        "Only the words are read. To show these slides as they look, save them as PDF and drop the PDF here."
                    )))
                });
            dialog
                .title(t!("What is \"%{name}\"?", name = name))
                .w(px(440.))
                .child(body)
                .on_ok(move |_, window, cx| {
                    confirm(window, cx);
                    true
                })
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                        // The dialog takes Enter before its buttons do, and would open the sermon.
                        .child(div().on_action(move |_: &Confirm, window, cx| song_key(window, cx)).child(
                            Button::new("song").label(t!("Song|dropped file")).on_click(move |_, window, cx| song(window, cx)),
                        ))
                        .child(Button::new("sermon").primary().track_focus(&sermon).label(t!("Sermon|dropped file")).on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                notes(window, cx);
                            },
                        )),
                )
        });
        // What Enter does.
        focus.focus(window, cx);
    }

    /// Opens the words of `path` in the custom slide editor, as a new slide item named after the file.
    fn open_notes(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (path, text) = cx
                .background_spawn(async move {
                    let text = crate::songimport::notes(&path).map(|text| match crate::songimport::is_presentation(&path) {
                        // Its own slides.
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
                    window.push_notification(Notification::warning(message), cx);
                }
            });
        })
        .detach();
    }

    /// *Split into slides* in the custom slide editor. ⌘Z in the text undoes it.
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

    /// Names the passages in the notes just saved as service item `id`, and offers to add them after it.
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
        let note = Notification::info(message).id::<PassagesNotice>().action(move |_, _, cx| {
            let this = this.clone();
            Button::new("add-passages").small().label(t!("Add to service")).on_click(cx.listener(move |note, _, window, cx| {
                _ = this.update(cx, |this, cx| this.add_passages(window, cx));
                note.dismiss(window, cx);
            }))
        });
        window.push_notification(note, cx);
    }

    /// *Add to service* in that notice: after the notes, or where any new item goes once they are gone.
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
        // Short: as it is, whatever its lines.
        assert_eq!(split_slides("Welcome\nto church\n\n\nGrace\n"), "Welcome\nto church\n\nGrace");
        assert_eq!(split_slides(""), "");
        // Paragraphs without blank lines between them: a slide each, and a long one cut after a sentence.
        let sentence = "God so loved the world that he gave his only Son, and whoever believes in him shall live. ";
        let notes = format!("Grace\n{}\n2. Faith", sentence.repeat(6).trim());
        let split = split_slides(&notes);
        let slides: Vec<&str> = split.split("\n\n").collect();
        assert_eq!((slides[0], slides[slides.len() - 1], slides.len()), ("Grace", "2. Faith", 4));
        assert!(slides[1..3].iter().all(|s| s.ends_with("live.") && s.chars().count() <= MAX_SLIDE_CHARS), "{slides:?}");
        // Every word is still there.
        assert_eq!(split.split_whitespace().collect::<Vec<_>>(), notes.split_whitespace().collect::<Vec<_>>());
    }
}
