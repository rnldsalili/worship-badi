use super::samples::tell;
use super::scripture::AddedBible;
use super::*;
use crate::download::{self, BIBLES, Bible, Download, Problem};
use crate::settings::group;
use gpui_kit::component::progress::Progress;
use std::cell::Cell;

// Actions, so Settings' buttons reach the operator from their window.
actions!(operator, [CancelDownload, ShowBibleList]);

/// A place in `BIBLES`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = operator, no_json)]
pub struct DownloadBible(pub usize);

enum News {
    Percent(u8),
    Done(Result<Option<crate::bible::ParsedBible>, Problem>),
}

impl Operator {
    /// Only ever from a click on Download or Try again. The output doesn't change, locked or not.
    pub(super) fn download_bible(&mut self, place: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bible) = BIBLES.get(place) else { return };
        if cx.default_global::<Download>().under_way() {
            return;
        }
        if let Some(&(id, _)) = self.bibles.iter().find(|b| b.1 == bible.name) {
            cx.default_global::<Download>().cancel();
            self.reload_bibles(Some(id), window, cx);
            return tell(Notification::success(t!("%{name} is already in your library.", name = bible.name)), window, cx);
        }
        let Some(stop) = cx.default_global::<Download>().start(place) else { return };
        let (sender, mut news) = futures::channel::mpsc::unbounded();
        // A thread of its own: a slow connection would keep one of the few shared ones for minutes.
        std::thread::spawn({
            let stop = stop.clone();
            move || {
                let done = download::get(bible, &stop, &mut |percent| _ = sender.unbounded_send(News::Percent(percent)));
                _ = sender.unbounded_send(News::Done(done));
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            let done = loop {
                match news.next().await {
                    Some(News::Percent(percent)) => _ = cx.update(|_, cx| cx.global_mut::<Download>().got(&stop, percent)),
                    Some(News::Done(done)) => break done,
                    None => break Err(Problem::Site),
                }
            };
            if !cx.update(|_, cx| cx.global::<Download>().hears(&stop)).unwrap_or(false) {
                return;
            }
            let added = match done {
                Ok(None) => return,
                Ok(Some(parsed)) => {
                    let write = this.update(cx, |this, cx| {
                        cx.set_global(Download::Adding { bible: place });
                        this.write_bible(move || Ok(parsed), false, cx)
                    });
                    let Ok(write) = write else { return };
                    write.await.map_err(|e| {
                        log::error!("the downloaded Bible: {e:#}");
                        Problem::of_library(&e)
                    })
                }
                Err(problem) => Err(problem),
            };
            _ = this.update_in(cx, |this, window, cx| this.downloaded(place, added, window, cx));
        })
        .detach();
    }

    pub(super) fn cancel_download(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<Download>().cancel();
    }

    fn downloaded(&mut self, place: usize, added: Result<AddedBible, Problem>, window: &mut Window, cx: &mut Context<Self>) {
        match added {
            Ok(mut added) => {
                cx.set_global(Download::Idle);
                // Minutes may have passed since the click: the translation in use stays while something is on screen.
                let stay = self.bibles.get(self.bible_ix).map(|b| b.0).filter(|_| self.on_screen());
                // Its licence was shown before the download.
                added.licence.clear();
                self.bible_added(added, stay, window, cx);
            }
            Err(problem) => {
                // The Bible tab shows it itself.
                if self.tab != 1 {
                    tell(Notification::error(problem.text()), window, cx);
                }
                cx.set_global(Download::Failed { bible: place, problem });
            }
        }
    }

    /// The Bibles to download, for a library that has one: with none, the Bible tab itself lists them.
    pub(super) fn show_bible_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let operator = cx.entity();
        let list = cx.new(|cx| BibleList::new(operator, window, cx));
        let focus = list.read(cx).focus.clone();
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                window.focus(&focus, cx);
            }
            dialog.title(t!("Download a Bible")).w(scaled_px(520., cx)).child(list.clone())
        });
    }
}

/// The dialog's content: a view of its own, so that each percent draws it alone.
struct BibleList {
    operator: Entity<Operator>,
    focus: FocusHandle,
}

impl BibleList {
    fn new(operator: Entity<Operator>, window: &mut Window, cx: &mut Context<Self>) -> BibleList {
        cx.observe_global_in::<Download>(window, |this, window, cx| {
            // The pressed button is gone, and Esc and Tab work only from inside the dialog.
            if window.focused(cx).is_none_or(|focus| focus == this.operator.read(cx).focus) {
                window.focus(&this.focus, cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&operator, |_, _, cx| cx.notify()).detach();
        BibleList { operator, focus: cx.focus_handle() }
    }
}

impl Render for BibleList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = bible_rows(&self.operator.read(cx).bibles, cx);
        v_flex()
            .track_focus(&self.focus)
            .gap_3()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(download::about()))
            .child(group(rows, cx))
    }
}

/// What *Download* on a Bible's row does. One with a licence shows it first, in the window it was pressed in.
pub fn press_download(place: usize, window: &mut Window, cx: &mut App) {
    let bible = &BIBLES[place];
    let Some(terms) = bible.terms() else { return window.dispatch_action(Box::new(DownloadBible(place)), cx) };
    window.open_alert_dialog(cx, move |alert, _, cx| {
        let muted = cx.theme().muted_foreground;
        alert
            .confirm()
            .width(scaled_px(480., cx))
            .title(t!("Download %{name}?", name = bible.name))
            .description(
                v_flex()
                    .gap_2()
                    .child(t!("You may use and share this Bible under these terms:"))
                    .child(div().text_xs().text_color(muted).child(terms)),
            )
            .ok_text(t!("Download"))
            .cancel_text(t!("Cancel"))
            .on_ok(move |_, window, cx| {
                window.dispatch_action(Box::new(DownloadBible(place)), cx);
                true
            })
    });
}

/// A row for each Bible the app can download, for a `group`. `library`: the Bibles that are there.
pub fn bible_rows(library: &[(i64, String)], cx: &App) -> Vec<AnyElement> {
    let download = cx.try_global::<Download>();
    let row = |place: usize| {
        let bible = &BIBLES[place];
        let status = download.filter(|download| download.bible() == Some(place)).and_then(|_| download_status(false, cx));
        let button = || {
            Button::new(("download-bible", place))
                .small()
                .outline()
                .icon(IconName::Download)
                .label(t!("Download"))
                .accessibility_label(t!("Download %{name}", name = bible.name))
                .tooltip(download::about())
                .disabled(download.is_some_and(Download::under_way))
                .on_click(move |_, window, cx| press_download(place, window, cx))
        };
        let control = match (library.iter().any(|b| b.1 == bible.name), &status) {
            (true, _) => Some(here(cx).into_any_element()),
            // It has the buttons.
            (false, Some(_)) => None,
            (false, None) => Some(button().into_any_element()),
        };
        bible_row(bible, control, status, cx).into_any_element()
    };
    download::listed(&rust_i18n::locale()).into_iter().map(row).collect()
}

fn here(cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    h_flex().gap_1().text_xs().text_color(muted).child(Icon::new(IconName::Check).xsmall()).child(t!("In your library"))
}

fn bible_row(bible: &'static Bible, control: Option<AnyElement>, status: Option<Div>, cx: &App) -> Div {
    let line = |text: std::borrow::Cow<'static, str>| div().child(text);
    let about = v_flex()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(format!("{} · {}", t!(bible.language), bible.size()))
        .child(line(bible.about()))
        .child(line(bible.rights()));
    v_flex()
        .px_3()
        .py_2()
        .gap_1()
        .child(
            h_flex()
                .items_start()
                .gap_2()
                .child(div().flex_1().min_w_0().text_sm().font_medium().child(bible.name))
                .children(control.map(|control| div().flex_none().child(control))),
        )
        // Where the button was pressed: under the rest it could be out of sight in a small window.
        .children(status)
        .child(about)
}

/// How the download is going, or why it failed and what to do about it. None: there is nothing to say. `alone`: not in the
/// row that names the Bible.
pub fn download_status(alone: bool, cx: &App) -> Option<Div> {
    let download = cx.try_global::<Download>()?;
    let place = download.bible()?;
    let name = BIBLES[place].name;
    let muted = cx.theme().muted_foreground;
    let line = |text: std::borrow::Cow<'static, str>| div().text_xs().text_color(muted).child(text);
    let cancel = |button: Button| button.small().on_click(|_, window, cx| window.dispatch_action(Box::new(CancelDownload), cx));
    let status = v_flex().w_full().gap_2();
    Some(match download {
        Download::Idle => return None,
        Download::Running { percent, .. } => {
            let text = t!("Downloading %{name}: %{percent}%", name = name, percent = percent);
            let bar = Progress::new("bible-download").small().value(f32::from(*percent)).accessibility_label(text.clone());
            let cancel = cancel(Button::new("cancel-download").outline().label(t!("Cancel")));
            status.child(line(text)).child(h_flex().gap_2().child(div().flex_1().child(bar)).child(cancel))
        }
        Download::Adding { .. } => {
            let text = t!("Adding %{name} to your library…", name = name);
            let bar = Progress::new("bible-download").small().loading(true).accessibility_label(text.clone());
            status.child(line(text)).child(bar)
        }
        Download::Failed { problem, .. } => {
            let again = Button::new("download-again")
                .small()
                .outline()
                .label(t!("Try again"))
                .accessibility_label(t!("Download %{name}", name = name))
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(DownloadBible(place)), cx));
            let page = Button::new("download-page")
                .small()
                .outline()
                .label(t!("Open the download page"))
                .on_click(|_, _, cx| cx.open_url(download::PAGE));
            let close = cancel(Button::new("close-download").ghost().icon(IconName::X))
                .accessibility_label(t!("Dismiss"))
                .tooltip(t!("Dismiss"));
            let failed = v_flex()
                .flex_1()
                .min_w_0()
                .when(alone, |d| d.child(div().text_xs().font_medium().child(t!("%{name} wasn't downloaded.", name = name))))
                .child(line(problem.text()));
            status
                .child(h_flex().items_start().gap_2().child(failed).child(close))
                .child(h_flex().flex_wrap().gap_2().child(again).child(page))
        }
    })
}
