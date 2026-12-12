//! Song library panel and song editor.
use super::*;
use crate::song;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::base::input::{MoveDown, MoveUp};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use std::cell::Cell;
use std::rc::Rc;

pub(super) struct SongEditor {
    original: Song,
    title: Entity<InputState>,
    author: Entity<InputState>,
    copyright: Entity<InputState>,
    ccli: Entity<InputState>,
    arrangement: Entity<InputState>,
    lyrics: Entity<TextareaState>,
}

impl SongEditor {
    fn value(&self, cx: &App) -> Song {
        let text = |s: &Entity<InputState>| s.read(cx).value().to_string();
        Song {
            id: self.original.id,
            title: text(&self.title),
            author: text(&self.author),
            copyright: text(&self.copyright),
            ccli: text(&self.ccli),
            arrangement: text(&self.arrangement),
            lyrics: self.lyrics.read(cx).value().to_string(),
            theme_id: self.original.theme_id,
        }
    }
}

impl Operator {
    pub(super) fn on_song_search(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.reload_songs(cx),
            // Enter: take the highlighted (or first) song and get ready to go live.
            InputEvent::PressEnter { .. } => {
                let song = self.song.clone().or_else(|| self.songs.first().cloned());
                if let Some(song) = song {
                    self.select_song(song, window, cx);
                    self.cue = (!self.slides.is_empty()).then_some(0);
                    window.focus(&self.focus, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn reload_songs(&mut self, cx: &mut Context<Self>) {
        let query = self.song_search.read(cx).value();
        // A failing search keeps the old list; errors surface on the next action that has a window.
        if let Ok(songs) = self.db.search_songs(&query) {
            self.songs = songs;
        }
        cx.notify();
    }

    /// Up/Down in the search box walk the results.
    fn move_song(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.songs.is_empty() {
            return;
        }
        let current = self.song.as_ref().and_then(|s| self.songs.iter().position(|x| x.id == s.id));
        let ix = match current {
            Some(ix) => (ix as isize + delta).clamp(0, self.songs.len() as isize - 1) as usize,
            None => 0,
        };
        self.song_scroll.scroll_to_item(ix);
        self.select_song(self.songs[ix].clone(), window, cx);
    }

    /// Loads a song into the slide list (never changes the output).
    pub(super) fn select_song(&mut self, song: Song, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, _, cx| {
            this.editor = None;
            this.load_song(song.clone(), cx);
        });
    }

    pub(super) fn load_song(&mut self, song: Song, cx: &mut Context<Self>) {
        let slides: Vec<SlideItem> = song::parse_slides(&song.lyrics, &song.arrangement, self.max_lines)
            .into_iter()
            .map(|s| SlideItem { label: s.label.into(), text: s.text.into(), caption: "".into(), verses: None })
            .collect();
        self.group = slides.iter().map(|s| s.text.clone()).collect();
        self.footer = self.copyright_line(&song).into();
        self.item_title = song.title.clone().into();
        self.item_subtitle = song.author.clone().into();
        self.theme = theme::pick(&self.themes, &[song.theme_id, self.song_theme]);
        self.chapter = None;
        self.set_slides(slides);
        self.song = Some(song);
        cx.notify();
    }

    /// CCLI asks for title, writers, copyright and the church's licence number at least once.
    fn copyright_line(&self, song: &Song) -> String {
        if song.copyright.trim().is_empty() && song.ccli.trim().is_empty() {
            return String::new();
        }
        let copyright = (!song.copyright.trim().is_empty()).then(|| format!("© {}", song.copyright.trim()));
        let ccli = (!song.ccli.trim().is_empty()).then(|| format!("CCLI Song # {}", song.ccli.trim()));
        let licence = (!self.ccli_licence.is_empty()).then(|| format!("CCLI Licence # {}", self.ccli_licence));
        [Some(song.title.trim().to_string()), Some(song.author.trim().to_string()), copyright, ccli, licence]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(super) fn edit_song(&mut self, song: Song, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            let input = |value: &str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let value = value.to_string();
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
            };
            let lyrics = song.lyrics.clone();
            let editor = SongEditor {
                title: input(&song.title, "Song title", window, cx),
                author: input(&song.author, "Writers", window, cx),
                copyright: input(&song.copyright, "e.g. 2004 Worship Together", window, cx),
                ccli: input(&song.ccli, "e.g. 4348399", window, cx),
                arrangement: input(&song.arrangement, "Optional, e.g. V1 C V2 C B C", window, cx),
                lyrics: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder("[Verse 1]\nAmazing grace, how sweet the sound\nThat saved a wretch like me\n\n[Chorus]\n…")
                        .default_value(lyrics)
                }),
                original: song.clone(),
            };
            // Keep the preview beside the editor in step with typing.
            cx.observe(&editor.lyrics, |_, _, cx| cx.notify()).detach();
            cx.observe(&editor.arrangement, |_, _, cx| cx.notify()).detach();
            editor.title.update(cx, |s, cx| s.focus(window, cx));
            this.editor = Some(editor);
            cx.notify();
        });
    }

    pub(super) fn save_song(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let song = editor.value(cx);
        let Some(id) = self.report(self.db.save_song(&song), window, cx) else { return };
        self.editor = None;
        self.reload_songs(cx);
        self.load_song(Song { id, title: song.title.trim().into(), ..song }, cx);
        window.focus(&self.focus, cx);
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, |this, window, cx| {
            this.editor = None;
            window.focus(&this.focus, cx);
            cx.notify();
        });
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let (id, title) = (editor.original.id, editor.original.title.clone());
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let title = title.clone();
            alert
                .confirm()
                .title(format!("Delete \"{title}\"?"))
                .description("The song is removed from the library. This can't be undone.")
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        if this.report(this.db.delete_song(id), window, cx).is_some() {
                            this.editor = None;
                            this.song = None;
                            this.item_title = "".into();
                            this.item_subtitle = "".into();
                            this.set_slides(vec![]);
                            this.reload_songs(cx);
                            window.push_notification(format!("Deleted \"{title}\""), cx);
                        }
                    });
                    true
                })
        });
    }

    /// Runs `then` now, or after the operator agrees to throw away unsaved editor changes.
    pub(super) fn unless_unsaved(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let dirty = self.editor.as_ref().is_some_and(|e| e.value(cx) != e.original);
        if !dirty {
            return then(self, window, cx);
        }
        let title = self.editor.as_ref().map(|e| e.value(cx).title).unwrap_or_default();
        let then = Rc::new(Cell::new(Some(then)));
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, then) = (this.clone(), then.clone());
            let name = if title.trim().is_empty() { "this song".to_string() } else { format!("\"{}\"", title.trim()) };
            alert
                .confirm()
                .title(format!("Discard changes to {name}?"))
                .description("Your edits haven't been saved.")
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Keep editing")
                .on_ok(move |_, window, cx| {
                    if let Some(then) = then.take() {
                        _ = this.update(cx, |this, cx| {
                            this.editor = None;
                            then(this, window, cx);
                        });
                    }
                    true
                })
        });
    }

    // ---- rendering ---------------------------------------------------------------------

    pub(super) fn render_songs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.song.as_ref().map(|s| s.id);
        let query_empty = self.song_search.read(cx).value().trim().is_empty();
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                                this.move_song(-1, window, cx);
                                cx.stop_propagation();
                            }))
                            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                                this.move_song(1, window, cx);
                                cx.stop_propagation();
                            }))
                            .child(
                                Input::new(&self.song_search)
                                    .small()
                                    .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))
                                    .cleanable(true),
                            ),
                    )
                    .child(
                        Button::new("new-song")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .tooltip("New song (⌘N)")
                            .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                    ),
            )
            .child(
                v_flex()
                    .id("song-list")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.song_scroll)
                    .children(self.songs.iter().map(|song| {
                        let s = song.clone();
                        let is_selected = Some(song.id) == selected;
                        v_flex()
                            .id(("song", song.id as u64))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .when(is_selected, |d| d.bg(theme.list_active))
                            .when(!is_selected, |d| d.hover(|d| d.bg(theme.list_hover)))
                            .child(div().text_sm().truncate().child(song.title.clone()))
                            .when(!song.author.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme.muted_foreground)
                                        .child(song.author.clone()),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| this.select_song(s.clone(), window, cx)))
                    }))
                    .when(self.songs.is_empty() && query_empty, |d| {
                        d.child(
                            empty_state(IconName::Music, "No songs yet", "Add your first song to get started.", cx)
                                .child(
                                    Button::new("first-song")
                                        .small()
                                        .icon(IconName::Plus)
                                        .label("New song")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.edit_song(Song::default(), window, cx)
                                        })),
                                ),
                        )
                    })
                    .when(self.songs.is_empty() && !query_empty, |d| {
                        d.child(
                            div()
                                .p_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("No songs match your search"),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .border_t_1()
                    .border_color(theme.border)
                    .child(match self.songs.len() {
                        1 => "1 song".to_string(),
                        n => format!("{n} songs"),
                    }),
            )
    }

    pub(super) fn render_editor(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ed) = &self.editor else { return div() };
        let song = ed.value(cx);
        let slides = song::parse_slides(&song.lyrics, &song.arrangement, self.max_lines);
        let problems = song::arrangement_problems(&song.lyrics, &song.arrangement);
        let theme = cx.theme();
        let labeled = |label: &'static str, input: AnyElement| {
            v_flex().gap_1().min_w_0().child(div().text_xs().font_medium().child(label)).child(input)
        };

        let header = h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().font_semibold().child(if ed.original.id == 0 { "New song" } else { "Edit song" }))
            .when(ed.original.id != 0, |d| {
                d.child(
                    Button::new("delete")
                        .small()
                        .ghost()
                        .danger()
                        .icon(IconName::Trash)
                        .label("Delete…")
                        .on_click(cx.listener(|this, _, window, cx| this.confirm_delete(window, cx))),
                )
            })
            .child(
                Button::new("cancel")
                    .small()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
            )
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .icon(IconName::Save)
                    .label("Save")
                    .tooltip("Save (⌘S)")
                    .on_click(cx.listener(|this, _, window, cx| this.save_song(window, cx))),
            );

        let form = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(labeled("Title", Input::new(&ed.title).into_any_element()).flex_1())
                    .child(labeled("Writers", Input::new(&ed.author).into_any_element()).flex_1()),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(labeled("Copyright", Input::new(&ed.copyright).into_any_element()).flex_1())
                    .child(
                        div()
                            .w(px(160.))
                            .child(labeled("CCLI song number", Input::new(&ed.ccli).into_any_element())),
                    ),
            )
            .child(labeled("Order", Input::new(&ed.arrangement).into_any_element()))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().text_xs().font_medium().child("Lyrics"))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("[Chorus] on its own line starts a section · blank line starts a slide"),
                            ),
                    )
                    .child(div().flex_1().min_h_0().child(Textarea::new(&ed.lyrics).h_full())),
            );

        let preview = v_flex()
            .id("editor-preview")
            .w(px(260.))
            .flex_none()
            .gap_1p5()
            .overflow_y_scroll()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.muted_foreground)
                    .child(format!("PREVIEW · {} slides", slides.len())),
            )
            .children(problems.into_iter().map(|p| {
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.warning)
                    .child(Icon::new(IconName::CircleAlert).xsmall())
                    .child(p)
            }))
            .children(slides.into_iter().map(|s| {
                let (kind, _) = section_kind(&s.label);
                let label: SharedString = s.label.into();
                v_flex()
                    .items_start()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(theme.secondary)
                    .when(!label.is_empty(), |d| d.child(section_pill(&label, kind)))
                    .child(div().text_xs().child(s.text))
            }));

        div().size_full().child(
            v_flex()
                .size_full()
                .child(header)
                .child(h_flex().flex_1().min_h_0().items_start().gap_4().p_3().child(form.h_full()).child(preview.h_full())),
        )
    }
}
