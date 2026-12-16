//! Settings → Library → Song usage → Export…: the CCLI report. One row per song with its totals between two
//! days, or every use as recorded.
use super::{library, report, scaled_px};
use crate::db::{Db, UsageSpan};
use anyhow::Context as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState, DateRangePreset};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::{Path, PathBuf};

struct UsageDialog {
    days: Entity<DatePickerState>,
    span: UsageSpan,
    /// How many days the report covers and how many the filter leaves out.
    found: (i64, i64),
    _picked: Subscription,
}

impl UsageDialog {
    /// Reads the counts again: some thousand narrow rows at most.
    fn count(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found = report(library(cx).0.usage_days(&self.span), window, cx).unwrap_or_default();
        cx.notify();
    }
}

/// "2026-01-01" and "2026-12-31" for 2026.
fn whole_year(year: i32) -> (String, String) {
    (format!("{year}-01-01"), format!("{year}-12-31"))
}

pub(super) fn open(window: &mut Window, cx: &mut App) {
    let this_year: i32 = crate::backup::local_time("%Y").parse().unwrap_or(2000);
    let dialog = cx.new(|cx| {
        let (from, to) = whole_year(this_year);
        let days = cx.new(|cx| {
            let mut days = DatePickerState::range(window, cx).date_format("%Y-%m-%d");
            // The kit's date type (jiff's, not re-exported) parses from yyyy-mm-dd.
            if let (Ok(from), Ok(to)) = (from.parse(), to.parse()) {
                days.set_date((from, to), window, cx);
            }
            days
        });
        let _picked = cx.subscribe_in(&days, window, |this: &mut UsageDialog, _, event, window, cx| {
            let DatePickerEvent::Change(days) = event;
            // Half a range comes by between the two clicks.
            if let (Some(from), Some(to)) = (days.start(), days.end()) {
                (this.span.from, this.span.to) = (from.date().to_string(), to.date().to_string());
                this.count(window, cx);
            }
        });
        let mut this = UsageDialog { days, span: UsageSpan { from, to, service_days: false }, found: (0, 0), _picked };
        this.count(window, cx);
        this
    });
    window.open_dialog(cx, move |d, _, cx| {
        let export = || {
            let dialog = dialog.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| ask_where(Some(dialog.read(cx).span.clone()), window, cx)
        };
        // Enter exports too; the dialog closes once a file is chosen.
        let enter = export();
        let on_enter = move |e: &ClickEvent, window: &mut Window, cx: &mut App| {
            enter(e, window, cx);
            false
        };
        d.title(t!("Song usage report")).w(scaled_px(480., cx)).on_ok(on_enter).child(dialog.clone()).footer(
            h_flex()
                .gap_2()
                .child(Button::new("every-use").label(t!("Every use…")).on_click(|_, window, cx| ask_where(None, window, cx)))
                .child(div().flex_1())
                .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("export-report").primary().label(t!("Export…")).on_click(export())),
        )
    });
}

impl Render for UsageDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let this_year: i32 = crate::backup::local_time("%Y").parse().unwrap_or(2000);
        let year = |label: SharedString, year: i32| {
            let (from, to) = whole_year(year);
            Some(DateRangePreset::range(label, from.parse().ok()?, to.parse().ok()?))
        };
        let presets = [year(t!("This year").into(), this_year), year(t!("Last year").into(), this_year - 1)];
        let (days, left_out) = self.found;
        let found = match left_out {
            0 => t!("Days in the report: %{days}", days = days),
            _ => t!("Days in the report: %{days}. Left out, with no service that day: %{out}", days = days, out = left_out),
        };
        let only = SharedString::from(t!("Only days with a service dated that day"));
        v_flex()
            .pt_2()
            .pb_2()
            .gap_4()
            .child(div().text_sm().text_color(muted).child(t!(
                "One row per song, with the number of days it was shown. \"Every use…\" saves one row per song and day instead."
            )))
            .child(
                h_flex()
                    .gap_3()
                    .child(div().text_sm().text_color(muted).child(t!("From and to")))
                    .child(DatePicker::new(&self.days).presets(presets.into_iter().flatten().collect()).flex_1()),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(Checkbox::new("service-days").label(only).checked(self.span.service_days).on_click(
                        cx.listener(|this, on: &bool, window, cx| {
                            this.span.service_days = *on;
                            this.count(window, cx);
                        }),
                    ))
                    .child(div().text_xs().text_color(muted).child(found)),
            )
    }
}

/// Asks where to save the report of `span`, or every use, then writes it there.
fn ask_where(span: Option<UsageSpan>, window: &mut Window, cx: &mut App) {
    let name = match &span {
        Some(span) => format!("Song usage {} to {}.csv", span.from, span.to),
        None => "Song usage.csv".into(),
    };
    let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
    let path = cx.prompt_for_new_path(&dir, Some(&name));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = path.await else { return };
            _ = cx.update(|window, cx| {
                window.close_dialog(cx);
                export(span, path, window, cx)
            });
        })
        .detach();
}

/// Writes the report of `span`, or every use, to `path`.
pub fn export(span: Option<UsageSpan>, path: PathBuf, window: &mut Window, cx: &mut App) {
    let file = library(cx).0.file();
    window
        .spawn(cx, async move |cx| {
            // Through a connection of its own, off this thread: the outputs share it.
            let written = cx.background_spawn(async move { write(file, span, &path) }).await;
            _ = cx.update(|window, cx| {
                if report(written, window, cx).is_some() {
                    window.push_notification(Notification::success(t!("Song usage exported")), cx);
                }
            });
        })
        .detach();
}

fn write(file: Option<PathBuf>, span: Option<UsageSpan>, path: &Path) -> anyhow::Result<()> {
    let db = Db::open_read_only(&file.context("the library isn't a file")?)?;
    let csv = match span {
        Some(span) => db.song_usage_report(&span)?,
        None => db.song_usage_csv()?,
    };
    std::fs::write(path, csv).with_context(|| format!("can't write {}", path.display()))
}
