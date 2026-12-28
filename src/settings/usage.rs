use crate::look::notice::Notice;
use super::{library, report};
use crate::look::dialog::{self, Dialog};
use crate::db::{Db, UsageSpan};
use crate::look::parts::{self, Type, Typed, words};
use anyhow::Context as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState, DateRangePreset};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::{Path, PathBuf};

struct UsageDialog {
    days: Entity<DatePickerState>,
    span: UsageSpan,
    /// How many days the report covers and how many the filter leaves out.
    found: (i64, i64),
    /// A song was shown on some day.
    ever: bool,
    _picked: Subscription,
}

impl UsageDialog {
    /// Reads the counts again: some thousand narrow rows at most.
    fn count(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found = report(library(cx).0.usage_days(&self.span), window, cx).unwrap_or_default();
        cx.notify();
    }

    fn any_day() -> UsageSpan {
        UsageSpan { from: "0000-01-01".into(), to: "9999-12-31".into(), service_days: false }
    }
}

fn whole_year(year: i32) -> (String, String) {
    (format!("{year}-01-01"), format!("{year}-12-31"))
}

pub(super) fn open(window: &mut Window, cx: &mut App) {
    let this_year: i32 = crate::backup::local_time("%Y").parse().unwrap_or(2000);
    let report = cx.new(|cx| {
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
        let mut this = UsageDialog { days, span: UsageSpan { from, to, service_days: false }, found: (0, 0), ever: false, _picked };
        this.ever = library(cx).0.usage_days(&UsageDialog::any_day()).is_ok_and(|(days, _)| days > 0);
        this.count(window, cx);
        this
    });
    dialog::open(None, window, cx, move |_, cx| {
        let shown = report.clone();
        let export = move |window: &mut Window, cx: &mut App| ask_where(Some(shown.read(cx).span.clone()), window, cx);
        let by_day = Button::new("every-use")
            .label(t!("Export day by day…"))
            .disabled(!report.read(cx).ever)
            .on_click(|_, window, cx| ask_where(None, window, cx));
        Dialog::new(t!("Song usage report"), report.clone())
            .width(480.)
            .extra(by_day)
            .main(t!("Export…"), export)
            .main_off(report.read(cx).found.0 == 0)
    });
}

impl Render for UsageDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = crate::look::secondary(false, cx);
        let this_year: i32 = crate::backup::local_time("%Y").parse().unwrap_or(2000);
        let year = |label: SharedString, year: i32| {
            let (from, to) = whole_year(year);
            Some(DateRangePreset::range(label, from.parse().ok()?, to.parse().ok()?))
        };
        let presets = [year(t!("This year").into(), this_year), year(t!("Last year").into(), this_year - 1)];
        let (days, left_out) = self.found;
        let found = match left_out {
            0 if days == 0 => t!("No songs were shown on these days."),
            0 => t!("Days in the report: %{days}", days = days),
            _ => t!("Days in the report: %{days}. Left out, with no service that day: %{out}", days = days, out = left_out),
        };
        let only = SharedString::from(t!("Only days with a service dated that day"));
        v_flex()
            .pt_2()
            .pb_2()
            .gap_4()
            .child(div().typed(Type::Body).text_color(muted).child(words(t!(
                "One row per song, with the number of days it was shown. \"Export day by day…\" saves one row per song and day, whatever the dates."
            ))))
            .child(
                h_flex()
                    .gap_3()
                    .child(div().typed(Type::Body).text_color(muted).child(t!("From and to")))
                    .child(parts::date(&self.days, t!("From and to"), |days| days.presets(presets.into_iter().flatten().collect())).flex_1()),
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
                    .child(div().typed(Type::Small).text_color(muted).child(LiveRegion::new("found", found))),
            )
    }
}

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

pub fn export(span: Option<UsageSpan>, path: PathBuf, window: &mut Window, cx: &mut App) {
    let file = library(cx).0.file();
    window
        .spawn(cx, async move |cx| {
            // Through a connection of its own, off this thread: the outputs share it.
            let written = cx.background_spawn(async move { write(file, span, &path) }).await;
            _ = cx.update(|window, cx| {
                if report(written, window, cx).is_some() {
                    Notice::success(t!("Song usage exported")).show(window, cx);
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
