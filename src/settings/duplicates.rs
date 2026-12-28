use super::{library, report};
use crate::look::double_click::repeated;
use crate::look::parts::{Tag, pill, tag};
use crate::db::{Db, MergeReport, Song};
use crate::duplicates::{self, Group};
use crate::library::MergedSongs;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use anyhow::Context as _;
use std::collections::{HashMap, HashSet};

const DISMISSED: &str = "duplicates_dismissed";
/// Only the most likely groups are drawn (the list isn't virtualized); merging or dismissing brings the next ones up.
const SHOWN: usize = 40;

pub(super) fn open(window: &mut Window, cx: &mut App) {
    let panel = cx.new(|_| Panel { loading: true, ..Panel::default() });
    panel.update(cx, |panel, cx| panel.reload(window, cx));
    // Inside the Settings window even at its smallest.
    let width = (window.viewport_size().width - px(64.)).min(px(860.));
    window.open_dialog(cx, move |dialog, _, _| {
        let done = pill(Button::new("duplicates-done"), true).label(t!("Done")).on_click(|_, window, cx| window.close_dialog(cx));
        let panel = panel.clone();
        dialog
            .title(t!("Duplicate songs"))
            .w(width)
            .content(move |content, _, _| content.overflow_hidden().child(panel.clone()))
            .footer(h_flex().justify_end().child(done))
    });
}

struct Card {
    group: Group,
    keep: i64,
    left_out: HashSet<i64>,
    compare: bool,
    preview: Option<MergeReport>,
}

impl Card {
    fn merged(&self) -> Vec<i64> {
        self.group.ids.iter().copied().filter(|id| *id != self.keep && !self.left_out.contains(id)).collect()
    }
}

#[derive(Default)]
struct Panel {
    loading: bool,
    /// Reloads started; a read that lands after a later one started is dropped, being older.
    reloads: u64,
    songs: HashMap<i64, Song>,
    uses: HashMap<i64, i64>,
    services: HashMap<i64, Vec<String>>,
    cards: Vec<Card>,
    /// The card whose question about the merge is brought into view.
    reveal: Option<usize>,
}

impl Panel {
    fn load(db: &Db) -> anyhow::Result<Panel> {
        let all = db.all_songs()?;
        let dismissed = duplicates::parse_dismissed(db.setting(DISMISSED)?.as_deref());
        let groups = duplicates::find(&all).into_iter().filter(|g| !duplicates::is_dismissed(g, &dismissed));
        let uses = db.song_use_counts()?;
        let services = db.song_services()?;
        // Keep the song used most, then the one in most services, then the oldest.
        let rank = |id: &i64| (uses.get(id).copied().unwrap_or(0), services.get(id).map_or(0, Vec::len), -id);
        let cards = groups
            .map(|group| Card {
                keep: group.ids.iter().copied().max_by_key(rank).unwrap_or_default(),
                group,
                left_out: HashSet::new(),
                compare: false,
                preview: None,
            })
            .collect();
        Ok(Panel { loading: false, reloads: 0, songs: all.into_iter().map(|s| (s.id, s)).collect(), uses, services, cards, reveal: None })
    }

    /// Reads the library again through a connection of its own, off this thread: the outputs share it.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.reloads += 1;
        let (file, reload) = (library(cx).0.file(), self.reloads);
        cx.spawn_in(window, async move |this, cx| {
            let panel = cx
                .background_spawn(async move { Panel::load(&Db::open_read_only(&file.context("the library isn't a file")?)?) })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                if this.reloads != reload {
                    return;
                }
                this.loading = false;
                match report(panel, window, cx) {
                    Some(panel) => *this = Panel { reloads: reload, ..panel },
                    None if this.songs.is_empty() => window.close_dialog(cx),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn not_duplicates(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let db = library(cx).0;
        let saved = db.setting(DISMISSED).and_then(|value| {
            let value = duplicates::dismiss(&duplicates::parse_dismissed(value.as_deref()), &self.cards[ix].group);
            db.set_setting(DISMISSED, &value)
        });
        if report(saved, window, cx).is_some() {
            self.cards.remove(ix);
            // A read under way may predate the save, and would bring the group back.
            if self.loading {
                self.reload(window, cx);
            }
            cx.notify();
        }
    }

    fn preview(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let card = &self.cards[ix];
        let preview = report(library(cx).0.merge_songs(card.keep, &card.merged(), false), window, cx);
        self.cards[ix].preview = preview;
        self.reveal = Some(ix);
        cx.notify();
    }

    fn merge(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (db, prefs) = library(cx);
        let (keep, merged) = (self.cards[ix].keep, self.cards[ix].merged());
        let Some(done) = report(db.merge_songs(keep, &merged, true), window, cx) else { return };
        let title = self.songs.get(&keep).map_or_else(String::new, |s| s.title.clone());
        cx.default_global::<MergedSongs>().0.extend(merged.iter().map(|&id| (id, keep)));
        // The operator reloads songs and follows the merge whenever the prefs change.
        prefs.update(cx, |_, cx| cx.notify());
        window.push_notification(Notification::success(summary(&title, &done, true)), cx);
        // Gone at once, not when the library is read again.
        self.cards.remove(ix);
        self.reload(window, cx);
    }

    fn render_song(&self, ix: usize, id: i64, cx: &mut Context<Self>) -> Div {
        let card = &self.cards[ix];
        let Some(song) = self.songs.get(&id) else { return div() };
        let keep = card.keep == id;
        let first = first_line(&song.lyrics);
        let details: Vec<String> = [
            (!song.author.is_empty()).then(|| song.author.clone()),
            (!song.key.is_empty()).then(|| t!("Key %{key}", key = song.key).into_owned()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let uses = match self.uses.get(&id).copied().unwrap_or(0) {
            0 => t!("Never shown"),
            1 => t!("Shown on 1 day"),
            n => t!("Shown on %{count} days", count = n),
        };
        let services = match self.services.get(&id) {
            Some(names) => t!("In %{services}", services = names.join(", ")),
            None => t!("In no service"),
        };
        h_flex()
            .gap_3()
            .py_1p5()
            .items_start()
            .child(
                Radio::new(("keep", id as u64))
                    // Level with the title's first line.
                    .mt(px(2.))
                    .checked(keep)
                    .accessibility_label(t!("Keep %{song}", song = song.title))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let card = &mut this.cards[ix];
                        card.keep = id;
                        card.left_out.remove(&id);
                        card.preview = None;
                        cx.notify();
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().text_sm().font_bold().truncate().child(song.title.clone()))
                            .when(keep, |d| d.child(tag(t!("Keep"), Tag::Strong, cx))),
                    )
                    .when(!details.is_empty(), |d| {
                        d.child(div().text_xs().text_color(crate::look::secondary(false, cx)).truncate().child(details.join(" · ")))
                    })
                    .child(div().text_xs().italic().truncate().child(first))
                    .child(
                        div().text_xs().text_color(crate::look::secondary(false, cx)).truncate().child(format!("{uses} · {services}")),
                    ),
            )
            .when(!keep, |d| {
                d.child(
                    Checkbox::new(("merge", id as u64)).label(SharedString::from(t!("Merge"))).checked(!card.left_out.contains(&id)).on_click(
                        cx.listener(move |this, checked: &bool, _, cx| {
                            let card = &mut this.cards[ix];
                            if *checked { card.left_out.remove(&id) } else { card.left_out.insert(id) };
                            card.preview = None;
                            cx.notify();
                        }),
                    ),
                )
            })
    }

    fn render_card(&self, ix: usize, scroll: &ScrollHandle, reveal: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let card = &self.cards[ix];
        let header = format!("{} · {}", t!("%{percent}% likely", percent = card.group.confidence), card.group.reason);
        let compare = card.compare.then(|| {
            let songs = card.group.ids.iter().filter_map(|id| self.songs.get(id));
            h_flex().gap_2().items_start().children(songs.map(|song| {
                v_flex()
                    .id(("lyrics", song.id as u64))
                    .flex_1()
                    .min_w_0()
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded(px(14.))
                    .bg(theme.secondary)
                    .child(div().text_xs().font_semibold().pb_1().child(song.title.clone()))
                    .child(div().text_xs().whitespace_normal().child(song.lyrics.clone()))
            }))
        });
        let actions = match &card.preview {
            Some(preview) => {
                let title = self.songs.get(&card.keep).map_or_else(String::new, |s| s.title.clone());
                let question = v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(px(14.))
                    .bg(theme.warning.opacity(0.1))
                    .child(div().text_xs().child(summary(&title, preview, false)))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(pill(Button::new(("cancel", ix)), true).label(t!("Cancel")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.cards[ix].preview = None;
                                    cx.notify();
                                },
                            )))
                            .child(
                                pill(Button::new(("merge", ix)), true)
                                    .label(t!("Merge"))
                                    .with_variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(move |this, _, window, cx| this.merge(ix, window, cx))),
                            ),
                    );
                let scroll = scroll.clone();
                v_flex().child(question).on_children_prepainted(move |question, window, cx| {
                    let below = question[0].bottom() - scroll.bounds().bottom();
                    crate::qa::settings_fit(|fit| fit.question_below = Some(f32::from(below).max(0.)));
                    if reveal && below > px(0.) {
                        scroll.set_offset(scroll.offset() - point(px(0.), below));
                        window.defer(cx, |window, _| window.refresh());
                    }
                })
            }
            None => v_flex().child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        pill(Button::new(("compare", ix)), true)
                            .label(if card.compare { t!("Hide lyrics") } else { t!("Compare lyrics") })
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cards[ix].compare ^= true;
                                cx.notify();
                            })),
                    )
                    .child(
                        pill(Button::new(("not-duplicates", ix)), true)
                            .label(t!("Not duplicates"))
                            .on_click(cx.listener(move |this, click, window, cx| {
                                // The next songs have moved up under it.
                                if !repeated(click) {
                                    this.not_duplicates(ix, window, cx);
                                }
                            })),
                    )
                    .child(
                        pill(Button::new(("merge-preview", ix)), true)
                            .label(t!("Merge…"))
                            .primary()
                            .disabled(card.merged().is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| this.preview(ix, window, cx))),
                    ),
            ),
        };
        v_flex()
            .id(("duplicate-group", ix))
            .gap_1()
            .p_4()
            .rounded(px(18.))
            .border_1()
            .border_color(theme.border)
            .child(div().text_xs().font_semibold().text_color(crate::look::secondary(false, cx)).child(header))
            .children(card.group.ids.iter().map(|&id| self.render_song(ix, id, cx)))
            .children(compare)
            .child(actions)
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = window.use_keyed_state("duplicate-groups-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let reveal = self.reveal.take();
        let muted = crate::look::secondary(false, cx);
        let intro = match self.cards.len() {
            0 if self.loading => t!("Looking for duplicates…"),
            0 => t!("No likely duplicates. Groups marked Not duplicates aren't offered again."),
            n if n > SHOWN => t!("%{count} groups of likely duplicates; the %{shown} most likely are shown.", count = n, shown = SHOWN),
            1 => t!("1 group of likely duplicates."),
            n => t!("%{count} groups of likely duplicates.", count = n),
        };
        let help = t!("Pick the song to keep. Merging moves the others' service items, song usage and named \
                       arrangements to it, fills its empty details from them, then deletes them.");
        let content = v_flex()
            .flex_none()
            .gap_3()
            .child(div().text_sm().child(intro))
            .when(!self.cards.is_empty(), |d| d.child(div().text_xs().text_color(muted).child(help)))
            .children((0..self.cards.len().min(SHOWN)).map(|ix| self.render_card(ix, &scroll, reveal == Some(ix), cx)));
        v_flex()
            .relative()
            .flex_1()
            .overflow_hidden()
            // The scrollbar is in the dialog's margin, not over the cards.
            .mr(px(-12.))
            .child(v_flex().id("duplicate-groups").size_full().overflow_y_scroll().track_scroll(&scroll).pr(px(12.)).child(content))
            .vertical_scrollbar(&scroll)
    }
}

fn first_line(lyrics: &str) -> String {
    let text = crate::chords::strip_lyrics(lyrics);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !crate::chords::is_section(l));
    line.map_or_else(|| t!("(no lyrics)").into_owned(), str::to_string)
}

/// `done` false: what merging will do.
fn summary(title: &str, report: &MergeReport, done: bool) -> String {
    let removed = report.removed.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(", ");
    let mut parts = vec![
        match report.items {
            1 => t!("1 service item moved"),
            n => t!("%{count} service items moved", count = n),
        },
        match report.usage {
            1 => t!("1 day of song usage moved"),
            n => t!("%{count} days of song usage moved", count = n),
        },
    ];
    if !report.arrangements.is_empty() {
        parts.push(t!("arrangements copied: %{names}", names = report.arrangements.join(", ")));
    }
    let mut filled: Vec<&str> = vec![];
    for f in &report.filled {
        if !filled.contains(f) {
            filled.push(f);
        }
    }
    if !filled.is_empty() {
        let fields: Vec<_> = filled.into_iter().map(|f| t!(f)).collect();
        parts.push(t!("filled in: %{fields}", fields = fields.join(", ")));
    }
    let changes = parts.join("; ");
    if done {
        t!("Merged %{removed} into \"%{title}\": %{changes}. %{removed} deleted.", removed = removed, title = title, changes = changes)
    } else {
        t!(
            "Merge %{removed} into \"%{title}\": %{changes}. %{removed} will be deleted.",
            removed = removed,
            title = title,
            changes = changes
        )
    }
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::{MergeReport, first_line, summary};

    #[test]
    fn summary_reads_as_a_sentence() {
        let report = MergeReport {
            items: 1,
            usage: 3,
            arrangements: vec!["Long".into()],
            filled: vec!["key", "key"],
            removed: vec!["Grace (Live)".into()],
        };
        assert_eq!(
            summary("Grace", &report, true),
            "Merged \"Grace (Live)\" into \"Grace\": 1 service item moved; 3 days of song usage moved; \
             arrangements copied: Long; filled in: key. \"Grace (Live)\" deleted."
        );
        assert_eq!(first_line("[Verse]\n\n[G]Amazing [C]grace\nhow sweet"), "Amazing grace");
    }
}
