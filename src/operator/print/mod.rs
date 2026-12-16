//! Print (⌘P): the open service's run sheet, its lyric sheets, one song's lyrics, the song index or the
//! one-page guide as a PDF, opened in Preview (which prints it) or saved. `layout` decides what goes where (pure), `pdf`
//! draws it; both run off the main thread, after the Db is read here.
mod layout;
// Core Text on macOS; everywhere else cosmic-text and krilla, which tests build on macOS too.
#[cfg_attr(not(target_os = "macos"), path = "pdf_portable.rs")]
mod pdf;
#[cfg(all(test, target_os = "macos"))]
mod pdf_portable;

use super::service::{date_label, item_numbers, planned_lengths, run_label, timing_label, today_iso};
use super::shortcuts::SHORTCUTS;
use super::songs::copyright_line;
use super::*;
use anyhow::Context as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::{Radio, RadioGroup};
use layout::{MARGINS, PAPERS, Para, RunItem, SIZES, Setup};
use crate::platform::{self, DateStyle};
use std::path::PathBuf;

actions!(operator, [Print]);

pub(super) fn bind_keys(cx: &mut App) {
    // In `Operator`, so it works while a field has focus.
    cx.bind_keys([binding("secondary-p", Print, Some("Operator"), cx)]);
}

const RUN_SHEET: usize = 0;
const SERVICE_LYRICS: usize = 1;
const THIS_SONG: usize = 2;
const SONG_INDEX: usize = 3;
const GUIDE: usize = 4;
const WHAT: [&str; 5] =
    [tk!("Run sheet"), tk!("Lyric sheets for this service"), tk!("This song"), tk!("Song index"), tk!("One-page guide")];

/// The guide's keys: the first key of their `SHORTCUTS` rows, what a volunteer needs on the day.
const GUIDE_KEYS: [&str; 10] = ["right", "left", "]", "c", "1–9", "escape", ".", "l", "secondary-shift-o", "secondary-k"];

/// Where a print goes.
enum To {
    /// A temporary file, opened in Preview (the system's PDF viewer elsewhere).
    Preview,
    /// Where the save panel says.
    Ask,
    File(PathBuf),
}

/// The Print dialog's choices: what to print (`WHAT` index) and the page setup.
struct PrintDialog {
    what: usize,
    setup: Setup,
    /// Which of `WHAT` there is something to print for.
    enabled: [bool; 5],
}

impl Render for PrintDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let row = |label: &'static str, control: AnyElement| {
            h_flex().gap_3().child(div().w(scaled(120.)).text_sm().text_color(muted).child(t!(label))).child(control)
        };
        let choice = |id: &'static str, labels: &[&'static str], selected: usize, set: fn(&mut Setup, usize)| {
            ButtonGroup::new(id)
                .small()
                .outline()
                .children(labels.iter().enumerate().map(|(ix, &l)| Button::new((id, ix)).label(t!(l)).selected(ix == selected)))
                .on_click(cx.listener(move |this, clicked: &Vec<usize>, _, cx| {
                    if let Some(&ix) = clicked.first() {
                        set(&mut this.setup, ix);
                        cx.notify();
                    }
                }))
                .into_any_element()
        };
        let s = self.setup;
        // Why a choice is greyed out.
        let why = match self.enabled {
            [false, ..] => Some(t!("No service is open.")),
            [_, false, ..] => Some(t!("The service has no songs.")),
            _ => None,
        };
        let why = why.into_iter().chain((!self.enabled[THIS_SONG]).then(|| t!("No song is loaded.")));
        let why = why.chain((!self.enabled[SONG_INDEX]).then(|| t!("The library has no songs.")));
        let why = why.collect::<Vec<_>>().join(" ");
        // Two groups, what and the page setup, spaced like the title above and the buttons below.
        let what = v_flex()
            .gap_2()
            .child(
                RadioGroup::vertical("print-what")
                    .selected_index(Some(self.what))
                    .children(WHAT.iter().zip(self.enabled).map(|(&label, on)| {
                        Radio::new(label).label(SharedString::from(t!(label))).disabled(!on)
                    }))
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.what = *ix;
                        cx.notify();
                    })),
            )
            .when(!why.is_empty(), |d| d.child(div().text_xs().text_color(muted).child(why)));
        let setup = v_flex()
            .gap_2()
            .child(row(tk!("Paper"), choice("paper", &PAPERS.map(|p| p.1), s.paper, |s, ix| s.paper = ix)))
            .child(row(tk!("Margins"), choice("margins", &MARGINS.map(|m| m.1), s.margin, |s, ix| s.margin = ix)))
            // The guide takes the largest that keeps it on one page.
            .when(self.what != GUIDE, |d| {
                d.child(row(tk!("Text size"), choice("text-size", &SIZES.map(|t| t.1), s.size, |s, ix| s.size = ix)))
            })
            .when(!matches!(self.what, RUN_SHEET | GUIDE), |d| {
                let columns = choice("columns", &[tk!("One"), tk!("Two")], s.columns - 1, |s, ix| s.columns = ix + 1);
                d.child(row(tk!("Columns"), columns))
            })
            .when(matches!(self.what, SERVICE_LYRICS | THIS_SONG), |d| {
                let label = SharedString::from(t!("Chords above the words"));
                d.child(Checkbox::new("chords").label(label).checked(s.chords).on_click(
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.setup.chords = *checked;
                        cx.notify();
                    }),
                ))
            })
            .when(self.what == SERVICE_LYRICS, |d| {
                let label = SharedString::from(t!("Each song on a new page"));
                d.child(Checkbox::new("new-page").label(label).checked(s.new_page).on_click(
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.setup.new_page = *checked;
                        cx.notify();
                    }),
                ))
            });
        v_flex().pt_2().pb_2().gap_5().child(what).child(setup)
    }
}

impl Operator {
    /// ⌘P, the services menu and the palette: the Print dialog.
    pub(super) fn open_print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !platform::PRINT {
            return window.push_notification(Notification::warning(t!("Printing isn't available on this system yet.")), cx);
        }
        let enabled = [
            self.service_id.is_some(),
            self.service.iter().any(|e| e.available && matches!(e.item, Item::Song { .. })),
            self.print_song(cx).is_some(),
            self.db.search_song_heads("", 1).is_ok_and(|songs| !songs.is_empty()),
            true,
        ];
        // The song being edited first, else the service, else the loaded song, else what needs none of them.
        let first = if self.editor.is_some() { THIS_SONG } else { RUN_SHEET };
        let what = [first, RUN_SHEET, THIS_SONG, SONG_INDEX].into_iter().find(|&w| enabled[w]).unwrap_or(GUIDE);
        let setup = self.print_setup();
        let dialog = cx.new(|_| PrintDialog { what, setup, enabled });
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |d, _, cx| {
            let go = |preview: bool| {
                let (this, dialog) = (this.clone(), dialog.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let (what, setup) = (dialog.read(cx).what, dialog.read(cx).setup);
                    let to = if preview { To::Preview } else { To::Ask };
                    _ = this.update(cx, |this, cx| this.print(what, setup, to, window, cx));
                }
            };
            // Preview is the Mac's; elsewhere the PDF opens in the system's default viewer.
            let open_label = if platform::MAC_CONVENTIONS { t!("Open in Preview") } else { t!("Open in PDF viewer") };
            // `print` closes the dialog, unless there is nothing to print.
            let enter = go(true);
            let enter = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                enter(event, window, cx);
                false
            };
            d.title(t!("Print")).w(scaled_px(480., cx)).on_ok(enter).child(dialog.clone()).footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("save-pdf").label(t!("Save PDF…")).on_click(go(false)))
                    .child(Button::new("preview").primary().label(open_label).on_click(go(true))),
            )
        });
    }

    /// The page setup as last used.
    fn print_setup(&self) -> Setup {
        Setup::load(|key| self.db.setting(key).ok().flatten(), platform::uses_metric())
    }

    /// QA channel: prints `what` (`WHAT` index) to `path` with the page setup as last used.
    pub fn qa_print(&mut self, what: usize, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.print(what, self.print_setup(), To::File(path), window, cx);
    }

    /// The song "This song" prints: the one in the editor, unsaved changes included, else the
    /// loaded one.
    fn print_song(&self, cx: &App) -> Option<Song> {
        match &self.editor {
            Some(editor) => Some(editor.value(cx)),
            // A song loaded from the service, in its item's arrangement.
            None => self.song.clone().map(|s| match &self.song_item {
                Some(item) => item.present(s),
                None => s,
            }),
        }
    }

    /// Saves the page setup, reads what to print, then lays it out and writes the PDF in the
    /// background.
    fn print(&mut self, what: usize, mut setup: Setup, to: To, window: &mut Window, cx: &mut Context<Self>) {
        // One commit for all the settings.
        let settings = setup.settings();
        let saved = self.db.in_transaction(|| settings.iter().try_for_each(|(key, value)| self.db.set_setting(key, value)));
        if self.report(saved, window, cx).is_none() {
            return;
        }
        let Some((title, paras, columns)) = self.print_document(what, &setup, cx) else {
            let note = Notification::warning(t!("There's nothing to print for that."));
            return window.push_notification(note, cx);
        };
        window.close_dialog(cx);
        let name: String = title.chars().map(|c| if matches!(c, '/' | ':') { '-' } else { c }).collect();
        let name = format!("{}.pdf", if name.trim().is_empty() { "Print" } else { name.trim() });
        let printed = printed_label();
        let preview = matches!(to, To::Preview);
        let (path, prompt) = match to {
            To::Preview => (std::env::temp_dir().join("worship-badi-print").join(&name), None),
            To::File(path) => (path, None),
            To::Ask => {
                let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
                (PathBuf::new(), Some(cx.prompt_for_new_path(&dir, Some(&name))))
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let path = match prompt {
                None => path,
                Some(prompt) => match prompt.await {
                    Ok(Ok(Some(path))) => path,
                    _ => return,
                },
            };
            let written = cx
                .background_spawn(async move {
                    if preview {
                        let dir = path.parent().unwrap_or(&path);
                        std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
                    }
                    if what == GUIDE {
                        // The largest size that keeps it on one page, found on a scratch file: `path` never holds more.
                        let trial = std::env::temp_dir().join(format!("worship-badi-guide-{}.pdf", std::process::id()));
                        setup.size = SIZES.len() - 1;
                        while pdf::write(&trial, &paras, &setup, columns, &printed)? > 1 && setup.size > 0 {
                            setup.size -= 1;
                        }
                        _ = std::fs::remove_file(&trial);
                    }
                    pdf::write(&path, &paras, &setup, columns, &printed)?;
                    let opened = preview && platform::open_print_preview(&path)?;
                    Ok((path, opened))
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| match this.report(written, window, cx) {
                Some((path, false)) if preview => cx.open_with_system(&path),
                Some((path, _)) if !preview => {
                    window.push_notification(Notification::success(t!("Saved %{path}", path = path.display())), cx)
                }
                _ => {}
            });
        })
        .detach();
    }

    /// The document's title (for its file name), paragraphs and columns; None when it has no songs.
    fn print_document(&self, what: usize, setup: &Setup, cx: &App) -> Option<(String, Vec<Para>, usize)> {
        let service = self.services.iter().find(|s| Some(s.0) == self.service_id);
        let name = service.map_or(String::new(), |s| s.1.clone());
        // The service's songs in one read.
        let ids: Vec<i64> = self
            .service
            .iter()
            .filter_map(|e| if let Item::Song { song_id, .. } = e.item { Some(song_id) } else { None })
            .collect();
        let songs = match what {
            RUN_SHEET | SERVICE_LYRICS => self.db.songs(&ids).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default(),
            _ => Default::default(),
        };
        let song = |id| songs.get(&id).cloned();
        let licence = self.prefs.read(cx).ccli_licence.clone();
        let with_copyright = |song: Song| {
            let line = copyright_line(&song, &licence);
            (song, line)
        };
        let doc = match what {
            RUN_SHEET => {
                let lengths = planned_lengths(&self.service);
                let run = run_label(service.and_then(|s| s.3), lengths.iter().flatten().sum());
                let date = service.and_then(|s| s.2.as_deref()).map(|d| date_label(d, &today_iso()));
                // The subtitle: the date, then the planned times when there are any.
                let date = [date, Some(run).filter(|r| !r.is_empty())].into_iter().flatten().collect::<Vec<_>>();
                let date = Some(date.join(" · ")).filter(|d| !d.is_empty());
                let starts = self.planned_starts();
                let numbers = item_numbers(&self.service);
                let items: Vec<RunItem> = self
                    .service
                    .iter()
                    .zip(numbers)
                    .enumerate()
                    .map(|(ix, (e, number))| {
                        let found = match e.item {
                            Item::Song { song_id, .. } => song(song_id).map(|s| e.item.present(s)),
                            _ => None,
                        };
                        let detail = layout::item_detail(&e.item, found.as_ref(), &e.detail);
                        // Planned start and length first, when set: "10:05 · 5 min · Song · …".
                        let timing = timing_label(starts.as_ref().map(|s| s[ix]), lengths[ix]);
                        let detail = [timing, detail].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
                        RunItem { number, title: e.label.to_string(), detail, note: e.note.clone() }
                    })
                    .collect();
                (format!("Run sheet - {name}"), layout::run_sheet(&name, date.as_deref(), &items), 1)
            }
            SERVICE_LYRICS => {
                let mut ids: Vec<(i64, &Item)> = vec![];
                for e in &self.service {
                    if let Item::Song { song_id, .. } = e.item
                        && !ids.iter().any(|(id, _)| *id == song_id)
                    {
                        ids.push((song_id, &e.item));
                    }
                }
                // In the arrangement the service plays (its first item's, if it is there twice).
                let songs = ids.into_iter().filter_map(|(id, item)| song(id).map(|s| item.present(s)));
                let songs: Vec<(Song, String)> = songs.map(with_copyright).collect();
                (format!("Lyrics - {name}"), layout::lyric_sheets(&songs, setup.new_page, setup.chords), setup.columns)
            }
            SONG_INDEX => {
                let songs = self.db.search_song_heads("", usize::MAX).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
                (t!("Song index").into(), layout::song_index(&songs), setup.columns)
            }
            GUIDE => (format!("Worship Badi - {}", t!("One-page guide")), guide(), 2),
            _ => {
                let song = self.print_song(cx)?;
                (song.title.clone(), layout::lyric_sheets(&[with_copyright(song)], false, setup.chords), setup.columns)
            }
        };
        (!doc.1.is_empty()).then_some(doc)
    }
}

/// The one-page guide: `GUIDE_KEYS` as the shortcuts sheet words them, then what to do when the screen is wrong.
fn guide() -> Vec<Para> {
    let keys = GUIDE_KEYS.iter().filter_map(|key| SHORTCUTS.iter().find(|s| s.keys.first() == Some(key)));
    let keys = keys.map(|s| (s.keys.iter().map(|k| key_label(k)).collect::<Vec<_>>().join("   "), t!(s.what).into_owned()));
    let (output, lock) = (key_label("secondary-shift-o"), key_label("secondary-l"));
    let help = [
        (t!("The screen is black"), t!("Press . (period) to bring the slide back.")),
        (t!("The words are gone"), t!("Press Esc to bring them back. If a logo is up, press L.")),
        (t!("The wrong words are up"), t!("Press Esc: they go at once. Then click the right slide.")),
        (
            t!("The screen shows the desktop, or nothing"),
            t!("Press %{keys} to show the output. Check the projector and its cable.", keys = output),
        ),
        (
            t!("The projector was unplugged"),
            t!("Plug it in again. The output comes back black: press . (period) to show the slide."),
        ),
        (
            t!("The keys do nothing"),
            t!("Click the slide marked LIVE: a text field has the keys. If Lock is on, press %{keys}.", keys = lock),
        ),
        (
            t!("The app has closed"),
            t!("Open it again and click Resume. Press %{keys} to show the output, then → for the slide.", keys = output),
        ),
    ];
    let help = help.map(|(what, then)| (what.into_owned(), then.into_owned()));
    let more = t!("Every key is listed under %{keys}.", keys = key_label("secondary-/"));
    layout::guide(&keys.collect::<Vec<_>>(), &help, &more)
}

/// Today as the user's locale writes it long, for the footer ("12 December 2026").
fn printed_label() -> String {
    platform::date(platform::now(), DateStyle::Long, crate::i18n::formatter_locale().as_deref())
}

#[cfg(test)]
mod tests {
    use super::{GUIDE_KEYS, SHORTCUTS, guide, layout::Style};

    #[test]
    fn the_guide_takes_its_keys_from_the_shortcuts_sheet() {
        for key in GUIDE_KEYS {
            assert!(SHORTCUTS.iter().any(|s| s.keys.first() == Some(&key) && s.shows), "{key} starts no row");
        }
        let paras = guide();
        assert_eq!(paras.iter().filter(|p| p.style == Style::Heading).count(), GUIDE_KEYS.len() + 7);
        assert!(paras.iter().any(|p| p.text == "Next slide; at an item's end, the next item"));
    }
}
