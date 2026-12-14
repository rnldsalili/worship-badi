//! Settings → Library → Find duplicates: groups of songs that are probably one song
//! ([crate::duplicates]), each to merge into the song kept or to mark as not duplicates.
use super::{library, report};
use crate::db::{Db, MergeReport, Song};
use crate::duplicates::{self, Group};
use crate::library::MergedSongs;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use anyhow::Context as _;
use std::collections::{HashMap, HashSet};

/// The `duplicates_dismissed` setting: JSON list of id sets marked not duplicates.
const DISMISSED: &str = "duplicates_dismissed";
// shortcut: only the most likely groups are drawn (the list isn't virtualized); merging or
// dismissing brings the next ones up. Upgrade to a uniform list if libraries show hundreds.
const SHOWN: usize = 40;

pub(super) fn open(window: &mut Window, cx: &mut App) {
    let panel = cx.new(|_| Panel { loading: true, ..Panel::default() });
    panel.update(cx, |panel, cx| panel.reload(window, cx));
    // Inside the Settings window even at its smallest.
    let width = (window.viewport_size().width - px(64.)).min(px(860.));
    window.open_dialog(cx, move |dialog, _, _| {
        let done = Button::new("duplicates-done").label(t!("Done")).on_click(|_, window, cx| window.close_dialog(cx));
        dialog.title(t!("Duplicate songs")).w(width).child(panel.clone()).footer(h_flex().justify_end().child(done))
    });
}

/// One group as offered: which song to keep, songs left out of the merge, lyrics side by side,
/// and the merge preview while confirming.
struct Card {
    group: Group,
    keep: i64,
    left_out: HashSet<i64>,
    compare: bool,
    preview: Option<MergeReport>,
}

impl Card {
    /// The songs merged into `keep`.
    fn merged(&self) -> Vec<i64> {
        self.group.ids.iter().copied().filter(|id| *id != self.keep && !self.left_out.contains(id)).collect()
    }
}

#[derive(Default)]
struct Panel {
    /// Reading the library on another thread; the cards shown, if any, are the last read's.
    loading: bool,
    /// Reloads started; a read that lands after a later one started is dropped, being older.
    reloads: u64,
    songs: HashMap<i64, Song>,
    uses: HashMap<i64, i64>,
    services: HashMap<i64, Vec<String>>,
    cards: Vec<Card>,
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
        Ok(Panel { loading: false, reloads: 0, songs: all.into_iter().map(|s| (s.id, s)).collect(), uses, services, cards })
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
                    // Nothing read yet: no dialog, as before it opened only once the library was read.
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

    /// Merge…: a dry run of the merge, shown in the card to confirm.
    fn preview(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let card = &self.cards[ix];
        let preview = report(library(cx).0.merge_songs(card.keep, &card.merged(), false), window, cx);
        self.cards[ix].preview = preview;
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
        let theme = cx.theme();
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
                            .child(div().text_sm().font_medium().truncate().child(song.title.clone()))
                            .when(keep, |d| d.child(div().text_xs().text_color(theme.success).child(t!("Keep")))),
                    )
                    .when(!details.is_empty(), |d| {
                        d.child(div().text_xs().text_color(theme.muted_foreground).truncate().child(details.join(" · ")))
                    })
                    .child(div().text_xs().italic().truncate().child(first))
                    .child(
                        div().text_xs().text_color(theme.muted_foreground).truncate().child(format!("{uses} · {services}")),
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

    fn render_card(&self, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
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
                    .p_2()
                    .rounded_md()
                    .bg(theme.secondary)
                    .child(div().text_xs().font_semibold().pb_1().child(song.title.clone()))
                    .child(div().text_xs().whitespace_normal().child(song.lyrics.clone()))
            }))
        });
        let actions = match &card.preview {
            Some(preview) => {
                let title = self.songs.get(&card.keep).map_or_else(String::new, |s| s.title.clone());
                v_flex()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .bg(theme.warning.opacity(0.12))
                    .child(div().text_xs().child(summary(&title, preview, false)))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new(("cancel", ix)).label(t!("Cancel")).small().outline().on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.cards[ix].preview = None;
                                    cx.notify();
                                },
                            )))
                            .child(
                                Button::new(("merge", ix))
                                    .label(t!("Merge"))
                                    .small()
                                    .with_variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(move |this, _, window, cx| this.merge(ix, window, cx))),
                            ),
                    )
            }
            None => v_flex().child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new(("compare", ix))
                            .label(if card.compare { t!("Hide lyrics") } else { t!("Compare lyrics") })
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cards[ix].compare ^= true;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(("not-duplicates", ix))
                            .label(t!("Not duplicates"))
                            .small()
                            .outline()
                            .on_click(cx.listener(move |this, _, window, cx| this.not_duplicates(ix, window, cx))),
                    )
                    .child(
                        Button::new(("merge-preview", ix))
                            .label(t!("Merge…"))
                            .small()
                            .primary()
                            .disabled(card.merged().is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| this.preview(ix, window, cx))),
                    ),
            ),
        };
        v_flex()
            .id(("duplicate-group", ix))
            .gap_1()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child(header))
            .children(card.group.ids.iter().map(|&id| self.render_song(ix, id, cx)))
            .children(compare)
            .child(actions)
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let intro = match self.cards.len() {
            0 if self.loading => t!("Looking for duplicates…"),
            0 => t!("No likely duplicates. Groups marked Not duplicates aren't offered again."),
            n if n > SHOWN => t!("%{count} groups of likely duplicates; the %{shown} most likely are shown.", count = n, shown = SHOWN),
            1 => t!("1 group of likely duplicates."),
            n => t!("%{count} groups of likely duplicates.", count = n),
        };
        let help = t!("Pick the song to keep. Merging moves the others' service items, song usage and named \
                       arrangements to it, fills its empty details from them, then deletes them.");
        v_flex()
            .gap_3()
            .child(div().text_sm().child(intro))
            .when(!self.cards.is_empty(), |d| d.child(div().text_xs().text_color(muted).child(help)))
            .child(
                v_flex()
                    .id("duplicate-groups")
                    .max_h(px(560.))
                    .overflow_y_scroll()
                    .gap_3()
                    .children((0..self.cards.len().min(SHOWN)).map(|ix| self.render_card(ix, cx))),
            )
    }
}

/// The first lyric line, without chords.
fn first_line(lyrics: &str) -> String {
    let text = crate::chords::strip_lyrics(lyrics);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !crate::chords::is_section(l));
    line.map_or_else(|| t!("(no lyrics)").into_owned(), str::to_string)
}

/// What merging into `title` does (`done` false: will do), in a sentence or two.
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
