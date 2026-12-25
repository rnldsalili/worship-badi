use super::samples::tell;
use super::scripture::AddedBible;
use super::*;
use crate::download::{self, Download, Problem};
use gpui_kit::component::progress::Progress;

// Actions, so Settings' buttons reach the operator from their window.
actions!(operator, [DownloadBible, CancelDownload]);

enum News {
    Percent(u8),
    Done(Result<Option<crate::bible::ParsedBible>, Problem>),
}

impl Operator {
    /// Only ever from a click on Download or Try again. The output doesn't change, locked or not.
    pub(super) fn download_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&(id, _)) = self.bibles.iter().find(|b| b.1 == download::BIBLE) {
            cx.default_global::<Download>().cancel();
            self.reload_bibles(Some(id), window, cx);
            return tell(Notification::success(t!("%{name} is already in your library.", name = download::BIBLE)), window, cx);
        }
        let Some(stop) = cx.default_global::<Download>().start() else { return };
        let (sender, mut news) = futures::channel::mpsc::unbounded();
        // A thread of its own: a slow connection would keep one of the few shared ones for minutes.
        std::thread::spawn({
            let stop = stop.clone();
            move || {
                let done = download::get(&stop, &mut |percent| _ = sender.unbounded_send(News::Percent(percent)));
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
                Ok(Some(bible)) => {
                    let write = this.update(cx, |this, cx| {
                        cx.set_global(Download::Adding);
                        this.write_bible(move || Ok(bible), false, cx)
                    });
                    let Ok(write) = write else { return };
                    write.await.map_err(|e| {
                        log::error!("the downloaded Bible: {e:#}");
                        Problem::of_library(&e)
                    })
                }
                Err(problem) => Err(problem),
            };
            _ = this.update_in(cx, |this, window, cx| this.downloaded(added, window, cx));
        })
        .detach();
    }

    pub(super) fn cancel_download(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<Download>().cancel();
    }

    fn downloaded(&mut self, added: Result<AddedBible, Problem>, window: &mut Window, cx: &mut Context<Self>) {
        match added {
            Ok(added) => {
                cx.set_global(Download::Idle);
                // Minutes may have passed since the click: the translation in use stays while something is on screen.
                let stay = self.bibles.get(self.bible_ix).map(|b| b.0).filter(|_| self.on_screen());
                self.bible_added(added, stay, window, cx);
            }
            Err(problem) => {
                // The Bible tab shows it itself.
                if self.tab != 1 {
                    tell(Notification::error(problem.text()), window, cx);
                }
                cx.set_global(Download::Failed(problem));
            }
        }
    }

    /// For a library that has another Bible: there the click on Download comes after what it does.
    pub(super) fn ask_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.open_alert_dialog(cx, move |alert, _, cx| {
            alert
                .confirm()
                .title(t!("Download the %{name}?", name = download::BIBLE))
                .description(v_flex().gap_2().child(download::about()).child(rights(cx)))
                .ok_text(t!("Download"))
                .on_ok(|_, window, cx| {
                    window.dispatch_action(Box::new(DownloadBible), cx);
                    true
                })
        });
    }
}

pub(super) fn rights(cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(download::rights())
}

/// How the download is going, or why it failed and what to do about it. None: there is nothing to say.
pub fn download_status(cx: &App) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let line = |text: std::borrow::Cow<'static, str>| div().text_xs().text_color(muted).child(text);
    let cancel = |button: Button| button.small().on_click(|_, window, cx| window.dispatch_action(Box::new(CancelDownload), cx));
    let status = v_flex().w_full().gap_2();
    Some(match cx.try_global::<Download>()? {
        Download::Idle => return None,
        Download::Running { percent, .. } => {
            let text = t!("Downloading the %{name}: %{percent}%", name = download::BIBLE, percent = percent);
            let bar = Progress::new("bible-download").small().value(f32::from(*percent)).accessibility_label(text.clone());
            let cancel = cancel(Button::new("cancel-download").outline().label(t!("Cancel")));
            status.child(line(text)).child(h_flex().gap_2().child(div().flex_1().child(bar)).child(cancel))
        }
        Download::Adding => {
            let text = t!("Adding the %{name} to your library…", name = download::BIBLE);
            let bar = Progress::new("bible-download").small().loading(true).accessibility_label(text.clone());
            status.child(line(text)).child(bar)
        }
        Download::Failed(problem) => {
            let again = Button::new("download-again")
                .small()
                .outline()
                .label(t!("Try again"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(DownloadBible), cx));
            let page = Button::new("download-page")
                .small()
                .outline()
                .label(t!("Open the download page"))
                .on_click(|_, _, cx| cx.open_url(download::PAGE));
            let close = cancel(Button::new("close-download").ghost().icon(IconName::X))
                .accessibility_label(t!("Dismiss"))
                .tooltip(t!("Dismiss"));
            status
                .child(h_flex().items_start().gap_2().child(line(problem.text()).flex_1().min_w_0()).child(close))
                .child(h_flex().flex_wrap().gap_2().child(again).child(page))
        }
    })
}
