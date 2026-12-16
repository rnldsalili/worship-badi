//! Named arrangements in the song editor, and a service song item's own arrangement, theme, lines
//! per slide and translation shown or hidden: its row menu, badges and options panel.
use super::service::Entry;
use super::songs::{MAX_SONG_LINES, copyright_line, lines_label, song_slides};
use super::*;
use gpui_kit::component::tooltip::Tooltip;

/// The item editor's state for a song item: its song (arrangement names, preview) and the item
/// as edited.
pub(super) struct SongOptions {
    pub song: Song,
    pub item: Item,
}

/// A choice in a song item's menu: its label, whether it is the current one, and the item with it.
type Choice = (SharedString, bool, Item);

impl Operator {
    // ---- song editor: named arrangements ------------------------------------------------

    /// The song editor's arrangement picker: Default and the named orders (the Order field edits
    /// the checked one), then adding, renaming and deleting named ones. All wait for Save.
    pub(super) fn render_order_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(ed) = &self.editor else { return div().into_any_element() };
        // The first is the song's own order, "Default" in the editor's data and shown translated.
        let names: Vec<SharedString> =
            ed.orders.iter().enumerate().map(|(i, o)| if i == 0 { t!("Default").into() } else { o.0.clone().into() }).collect();
        let ix = ed.order_ix;
        let entity = cx.entity().downgrade();
        Button::new("song-orders")
            .outline()
            .w_full()
            .dropdown_caret(true)
            .label(names[ix].clone())
            .dropdown_menu(move |menu, _, _| {
                let menu = names.iter().enumerate().fold(menu, |menu, (i, name)| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(name.clone()).checked(i == ix).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.select_order(i, window, cx));
                    }))
                });
                type Act = fn(&mut Operator, &mut Window, &mut Context<Operator>);
                let item = |menu: PopupMenu, label: &'static str, enabled: bool, act: Act| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(t!(label)).disabled(!enabled).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| act(this, window, cx));
                    }))
                };
                let menu = item(menu.separator(), tk!("New arrangement…"), true, Operator::new_order);
                let menu = item(menu, tk!("Rename arrangement…"), ix > 0, Operator::rename_order);
                item(menu, tk!("Delete arrangement"), ix > 0, Operator::delete_order)
            })
            .into_any_element()
    }

    /// Makes the Order field edit order `ix` (0 = Default), keeping what it held for the last one.
    fn select_order(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        let Some(order) = ed.orders.get(ix).map(|o| o.1.clone()) else { return };
        ed.orders[ed.order_ix].1 = ed.arrangement.read(cx).value().to_string();
        ed.order_ix = ix;
        ed.arrangement.update(cx, |s, cx| s.set_value(order, window, cx));
        cx.notify();
    }

    /// New arrangement…: named in a dialog, it starts from the order being edited.
    fn new_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let labels = (tk!("New arrangement"), tk!("e.g. Short"), tk!("Add"));
        self.ask_text(labels, String::new(), |this, name, window, cx| {
            let Some(ed) = &mut this.editor else { return };
            if !name_free(&ed.orders, &name, None) {
                return taken(&name, window, cx);
            }
            let order = ed.arrangement.read(cx).value().to_string();
            ed.orders.push((name, order));
            let ix = ed.orders.len() - 1;
            this.select_order(ix, window, cx);
        }, window, cx);
    }

    /// Rename arrangement…: the named order being edited.
    fn rename_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ix, name)) = self.editor.as_ref().map(|ed| (ed.order_ix, ed.orders[ed.order_ix].0.clone())) else {
            return;
        };
        if ix == 0 {
            return;
        }
        let labels = (tk!("Rename arrangement"), tk!("e.g. Short"), tk!("Rename"));
        self.ask_text(labels, name, move |this, name, window, cx| {
            let Some(ed) = this.editor.as_mut().filter(|ed| ix < ed.orders.len()) else { return };
            if !name_free(&ed.orders, &name, Some(ix)) {
                return taken(&name, window, cx);
            }
            ed.orders[ix].0 = name;
            cx.notify();
        }, window, cx);
    }

    /// Delete arrangement: the named order being edited goes, and the Order field edits Default.
    fn delete_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.as_mut().filter(|ed| ed.order_ix > 0) else { return };
        ed.orders.remove(ed.order_ix);
        ed.order_ix = 0;
        let order = ed.orders[0].1.clone();
        ed.arrangement.update(cx, |s, cx| s.set_value(order, window, cx));
        cx.notify();
    }

    // ---- service song items -------------------------------------------------------------

    /// Whether the loaded song follows a theme its service item chose; the theme menu then
    /// changes the item's theme, not the song's.
    pub(super) fn item_theme_chosen(&self) -> bool {
        self.song.is_some() && matches!(self.song_item, Some(Item::Song { theme_id: Some(_), .. }))
    }

    /// The theme menu on a song whose service item chose a theme, or a phone: the item gets the new one (None = the
    /// song's own). The song itself is never saved.
    pub(super) fn choose_song_item_theme(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut item) = self.song_item.clone() else { return };
        let Item::Song { theme_id, .. } = &mut item else { return };
        *theme_id = id;
        // Taken out of the service since: there is no item left to save.
        if let Some(loaded) = self.loaded_item {
            self.update_item(loaded, |it| it.item = item.clone(), window, cx);
        }
        self.song_item = Some(item);
        self.restyle(cx);
    }

    /// Saves `item` as song item `id`. The loaded one is rebuilt in place, as saving in the item
    /// editor does: the live slide and cue stay, and the output changes at the next slide.
    pub(super) fn save_song_item(&mut self, id: i64, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let mut was = None;
        self.update_item(id, |it| was = Some(std::mem::replace(&mut it.item, item.clone())), window, cx);
        if let Some(was) = was {
            let (was, now) = (self.item_slides(&was, cx), self.item_slides(&item, cx));
            self.places.slides_moved(id, |ix| place::same_place(&was, &now, ix));
        }
        self.choices_saved(id, &item);
        if self.loaded_item == Some(id) {
            self.song_item = Some(item);
            self.build_slides(cx);
            cx.notify();
        }
    }

    /// The item editor for a song item: its arrangement, theme, lines per slide and translation in
    /// this service, its note, and the slides they give. Save and Cancel are the item editor's.
    pub(super) fn render_song_options(
        &mut self,
        note: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(SongOptions { song, item }) = self.item_editor.as_ref().and_then(|e| e.song.as_ref()) else {
            return div();
        };
        let (song, item) = (song.clone(), item.clone());
        let prefs = self.prefs.read(cx).clone();
        let names: Vec<String> = song.arrangements.iter().map(|a| a.0.clone()).collect();
        let [arrangements, themes, lines, translation] = choices(&item, &names, &prefs.themes);
        let translated = !song.translation.trim().is_empty();
        let missing = match &item {
            Item::Song { arrangement: Some(name), .. } if song.named_arrangement(name).is_none() => Some(name.clone()),
            _ => None,
        };

        // Preview cards look like the output: the item's theme and its text sizes, copyright first.
        let shown = item.present(song.clone());
        let slides = song_slides(&shown, prefs.max_lines);
        let card = size(px(220.), px(220. / self.output_aspect(cx)));
        let group: Arc<[SharedString]> = slides.iter().map(|s| s.text.clone()).collect();
        let slide_theme = theme::pick(&prefs.themes, &[shown.theme_id, prefs.song_theme]);
        let footer: SharedString = copyright_line(&shown, &prefs.ccli_licence).into();
        let renders: Vec<Div> = slides
            .iter()
            .enumerate()
            .map(|(ix, s)| {
                let live = Live {
                    text: s.text.clone(),
                    footer: if ix == 0 { footer.clone() } else { "".into() },
                    item_footer: footer.clone(),
                    group: group.clone(),
                    theme: slide_theme.clone(),
                    ..Live::default()
                };
                render_slide(&live, card, window, cx)
            })
            .collect();

        let entity = cx.entity().downgrade();
        let select = |id: &'static str, choices: Vec<Choice>| {
            let label = choices.iter().find(|c| c.1).map_or_else(
                || missing.as_ref().map_or(SharedString::default(), |name| t!("%{name} (not found)", name = name).into()),
                |c| c.0.clone(),
            );
            let entity = entity.clone();
            Button::new(id).outline().w_full().dropdown_caret(true).label(label).dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (name, checked, item)| {
                    let (entity, item) = (entity.clone(), item.clone());
                    menu.item(PopupMenuItem::new(name.clone()).checked(*checked).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(options) = this.item_editor.as_mut().and_then(|e| e.song.as_mut()) {
                                options.item = item.clone();
                            }
                            cx.notify();
                        });
                    }))
                })
            })
        };
        let arrangement_select = select("item-arrangement", arrangements);
        let (theme_select, lines_select) = (select("item-theme", themes), select("item-lines", lines));
        let translation_select = select("item-translation", translation);

        // With larger text the preview goes under the form when the pane has no room for both.
        let pane = window.viewport_size().width - px(PREVIEW_W) - self.library_w(cx);
        let under = large_text(cx) && pane < card.width + scaled_px(560., cx);
        let theme = cx.theme();
        let labeled = |label: &'static str, input: AnyElement| {
            v_flex().gap_1().min_w_0().child(div().text_xs().font_medium().child(t!(label))).child(input)
        };
        let header = h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div().flex_1().min_w_0().font_semibold().truncate().child(t!("%{title} in this service", title = song.title)),
            )
            .child(
                Button::new("cancel")
                    .small()
                    .label(t!("Cancel"))
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
            )
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .icon(IconName::Save)
                    .label(t!("Save"))
                    .tooltip(t!("Save (%{keys})", keys = key_label("secondary-s")))
                    .on_click(cx.listener(|this, _, window, cx| this.save_item(window, cx))),
            );
        let form = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                h_flex()
                    .when(under, |d| d.flex_wrap())
                    .gap_3()
                    .child(div().w(scaled(180.)).child(labeled(tk!("Arrangement"), arrangement_select.into_any_element())))
                    .child(div().w(scaled(180.)).child(labeled(tk!("Theme"), theme_select.into_any_element())))
                    .child(div().w(scaled(160.)).child(labeled(tk!("Lines per slide"), lines_select.into_any_element())))
                    .when(translated, |d| {
                        d.child(div().w(scaled(160.)).child(labeled(tk!("Translation"), translation_select.into_any_element())))
                    }),
            )
            .when_some(missing, |d, name| {
                d.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(theme.warning)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(missing_arrangement(&name)),
                )
            })
            .child(div().text_xs().text_color(theme.muted_foreground).child(t!(
                "These apply in this service only: the song itself, and loading it from Songs, stay as they are."
            )))
            .child(labeled(tk!("Note"), Input::new(&note).into_any_element()));
        let preview = v_flex()
            .id("song-options-preview")
            .w(card.width + px(2.))
            .flex_none()
            .gap_1p5()
            .overflow_y_scroll()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.muted_foreground)
                    .child(match slides.len() {
                        1 => t!("PREVIEW · 1 slide"),
                        n => t!("PREVIEW · %{count} slides", count = n),
                    }),
            )
            .children(slides.into_iter().zip(renders).map(|(s, render)| {
                let (kind, _) = section_kind(&s.label);
                v_flex()
                    .items_start()
                    .gap_1()
                    .when(!s.label.is_empty(), |d| d.child(section_pill(&s.label, kind)))
                    .child(
                        div()
                            .w(card.width + px(2.))
                            .h(card.height + px(2.))
                            .flex_none()
                            .rounded_md()
                            .overflow_hidden()
                            .border_1()
                            .border_color(theme.border)
                            .child(render),
                    )
            }));

        let body = if under {
            v_flex().id("song-options-body").flex_1().min_h_0().overflow_y_scroll().gap_4().p_3().child(form.flex_none()).child(preview)
        } else {
            let body = h_flex().id("song-options-body").flex_1().min_h_0().items_start().gap_4().p_3();
            body.child(form.h_full()).child(preview.h_full())
        };
        div().size_full().child(v_flex().size_full().child(header).child(body))
    }
}

/// The row menu's part for song item `id`: submenus for its arrangement, theme, lines per slide and
/// (when the song has one) translation in this service, and the options panel with all of them.
/// Nothing for other items or a deleted song.
pub(super) fn song_item_menu(
    menu: PopupMenu,
    this: &WeakEntity<Operator>,
    id: i64,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(op) = this.upgrade() else { return menu };
    let found = {
        let op = op.read(cx);
        let entry = op.service.iter().find(|e| e.id == id && e.available && matches!(e.item, Item::Song { .. }));
        entry.map(|e| (choices(&e.item, &e.arrangements, &op.prefs.read(cx).themes), e.translated))
    };
    let Some(([arrangements, themes, lines, translation], translated)) = found else { return menu };
    let submenu = |menu: PopupMenu, label: &'static str, choices: Vec<Choice>, window: &mut Window, cx: &mut _| {
        let this = this.clone();
        menu.submenu(t!(label), window, cx, move |menu, _, _| {
            choices.iter().fold(menu, |menu, (name, checked, item)| {
                let (this, item) = (this.clone(), item.clone());
                menu.item(PopupMenuItem::new(name.clone()).checked(*checked).on_click(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.save_song_item(id, item.clone(), window, cx));
                }))
            })
        })
    };
    let menu = submenu(menu.separator(), tk!("Arrangement"), arrangements, window, cx);
    let menu = submenu(menu, tk!("Theme"), themes, window, cx);
    let menu = submenu(menu, tk!("Lines per slide"), lines, window, cx);
    let menu = if translated { submenu(menu, tk!("Translation"), translation, window, cx) } else { menu };
    let this = this.clone();
    menu.item(PopupMenuItem::new(t!("Options for this service…")).on_click(move |_, window, cx| {
        _ = this.update(cx, |this, cx| this.edit_entry(id, window, cx));
    }))
}

/// Badges for a song item's own choices, each with a tooltip: its arrangement (in the warning
/// colour when the song no longer has it), theme, lines per slide and a hidden translation.
pub(super) fn song_item_badges(e: &Entry, themes: &[Arc<Theme>], cx: &App) -> Vec<AnyElement> {
    let Item::Song { arrangement, theme_id, max_lines, hide_translation, .. } = &e.item else { return vec![] };
    let colors = cx.theme();
    let badge = |key: &'static str, text: String, tip: String, warn: bool| {
        div()
            .id((key, e.id as u64))
            .flex_none()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_color(colors.border)
            .text_xs()
            .text_color(if warn { colors.warning } else { colors.muted_foreground })
            .child(text)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .into_any_element()
    };
    let mut badges = vec![];
    if let Some(name) = arrangement {
        let missing = e.available && !e.arrangements.iter().any(|n| n.to_lowercase() == name.to_lowercase());
        let tip = match missing {
            true => missing_arrangement(name),
            false => t!("Arrangement \"%{name}\" in this service", name = name).into(),
        };
        badges.push(badge("arrangement-badge", name.clone(), tip, missing));
    }
    if let Some(theme) = theme_id.and_then(|id| themes.iter().find(|t| t.id == id)) {
        let tip = t!("Theme \"%{name}\" in this service", name = theme.name).into();
        badges.push(badge("theme-badge", theme.name.clone(), tip, false));
    }
    if let Some(n) = *max_lines {
        let tip = t!("Lines per slide in this service: %{lines}", lines = lines_label(n)).into();
        badges.push(badge("lines-badge", lines_label(n), tip, false));
    }
    if *hide_translation && e.translated {
        let tip = t!("Translation hidden in this service").into();
        badges.push(badge("translation-badge", t!("No translation").into(), tip, false));
    }
    badges
}

/// What a song item whose arrangement the song no longer has does instead.
pub(super) fn missing_arrangement(name: &str) -> String {
    t!("The song has no arrangement \"%{name}\" any more: it plays in its default order", name = name).into()
}

/// A song item's choices for its arrangement (`names`: the song's named ones), theme, lines per
/// slide and translation, each list starting with the song's own.
fn choices(item: &Item, names: &[String], themes: &[Arc<Theme>]) -> [Vec<Choice>; 4] {
    let Item::Song { song_id, title, arrangement, theme_id, max_lines, hide_translation } = item.clone() else {
        return Default::default();
    };
    let hide = hide_translation;
    let song = |arrangement: Option<String>, theme_id, max_lines, hide_translation| {
        Item::Song { song_id, title: title.clone(), arrangement, theme_id, max_lines, hide_translation }
    };
    let chosen = |name: &str| arrangement.as_ref().is_some_and(|a| a.to_lowercase() == name.to_lowercase());
    let arrangements =
        std::iter::once((t!("Default order").into(), arrangement.is_none(), song(None, theme_id, max_lines, hide)))
            .chain(names.iter().map(|n| (n.clone().into(), chosen(n), song(Some(n.clone()), theme_id, max_lines, hide))))
            .collect();
    let own_theme = (t!("The song's theme").into(), theme_id.is_none(), song(arrangement.clone(), None, max_lines, hide));
    let themes = std::iter::once(own_theme)
        .chain(themes.iter().map(|t| {
            (t.name.clone().into(), theme_id == Some(t.id), song(arrangement.clone(), Some(t.id), max_lines, hide))
        }))
        .collect();
    let own_lines = (t!("The song's setting").into(), max_lines.is_none(), song(arrangement.clone(), theme_id, None, hide));
    let lines = std::iter::once(own_lines)
        .chain((0..=MAX_SONG_LINES).map(|n| {
            (lines_label(n).into(), max_lines == Some(n), song(arrangement.clone(), theme_id, Some(n), hide))
        }))
        .collect();
    let translation = vec![
        (t!("Show the translation").into(), !hide, song(arrangement.clone(), theme_id, max_lines, false)),
        (t!("Hide the translation").into(), hide, song(arrangement.clone(), theme_id, max_lines, true)),
    ];
    [arrangements, themes, lines, translation]
}

/// Whether `name` can name order `except` (None = a new one): not empty, and no other order has
/// it, case ignored. "Default" is always taken.
fn name_free(orders: &[(String, String)], name: &str, except: Option<usize>) -> bool {
    let name = name.to_lowercase();
    !name.is_empty() && !orders.iter().enumerate().any(|(i, o)| Some(i) != except && o.0.to_lowercase() == name)
}

/// Says why a name wasn't taken; an empty one is just ignored, as for headers.
fn taken(name: &str, window: &mut Window, cx: &mut App) {
    if !name.is_empty() {
        let text = t!("There's already an arrangement called \"%{name}\"", name = name);
        window.push_notification(Notification::warning(text), cx);
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's `test` attribute would shadow the standard one.
    use super::{Item, choices, name_free};

    #[test]
    fn arrangement_names_are_unique_ignoring_case() {
        let orders = [("Default".to_string(), String::new()), ("Short".to_string(), "C".to_string())];
        assert!(name_free(&orders, "Christmas", None));
        assert!(!name_free(&orders, "short", None));
        assert!(!name_free(&orders, "DEFAULT", None));
        assert!(!name_free(&orders, "", None));
        // Renaming keeps its own name, in another case too.
        assert!(name_free(&orders, "SHORT", Some(1)));
        assert!(!name_free(&orders, "default", Some(1)));
    }

    #[test]
    fn choices_offer_the_songs_own_first_and_check_the_current_one() {
        let arrangement = Some("short".into());
        let item = Item::Song {
            song_id: 1,
            title: "Joy".into(),
            arrangement,
            theme_id: None,
            max_lines: Some(2),
            hide_translation: false,
        };
        let [arrangements, themes, lines, translation] = choices(&item, &["Short".into(), "Long".into()], &[]);
        let checked = |list: &[super::Choice]| list.iter().position(|c| c.1);
        assert_eq!((checked(&arrangements), checked(&themes), checked(&lines)), (Some(1), Some(0), Some(3)));
        // Shown by default; hiding it keeps the other choices.
        assert_eq!(checked(&translation), Some(0));
        let Item::Song { hide_translation, max_lines, .. } = &translation[1].2 else { panic!() };
        assert_eq!((hide_translation, max_lines), (&true, &Some(2)));
        // Each choice changes only its own field.
        let Item::Song { arrangement, max_lines, .. } = &arrangements[0].2 else { panic!() };
        assert_eq!((arrangement, max_lines), (&None, &Some(2)));
        let Item::Song { arrangement, max_lines, .. } = &lines[0].2 else { panic!() };
        assert_eq!((arrangement.as_deref(), max_lines), (Some("short"), &None));
        assert_eq!(choices(&Item::Header { title: String::new() }, &[], &[])[0].len(), 0);
    }
}
