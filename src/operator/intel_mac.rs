use super::*;

/// The version whose notice was dismissed.
const DISMISSED: &str = "intel_notice";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How the file to download instead ends, as scripts/bundle.sh names it.
const APPLE_SILICON_FILE: &str = "macos-apple-silicon.dmg";

struct IntelNotice;

fn due(translated: bool, dismissed: Option<&str>, busy: bool) -> bool {
    translated && !busy && dismissed != Some(VERSION)
}

impl Operator {
    /// Says that this is the Intel version on a Mac with Apple silicon (`translated`), at each launch until it is dismissed.
    pub fn offer_apple_silicon(&mut self, translated: bool, window: &mut Window, cx: &mut Context<Self>) {
        let dismissed = self.db.setting(DISMISSED).ok().flatten();
        // Started again in the middle of a service: *Resume* is what matters then.
        let busy = self.in_service(cx) || self.places.offer.is_some();
        if !due(translated, dismissed.as_deref(), busy) || self.intel_notice.is_some() {
            return;
        }
        let message = t!(
            "This is the Intel version of Worship Badi. On this Mac, which has Apple silicon, it stops working after \
             macOS 27. When you have time, install the file that ends in %{file} instead. Your library stays.",
            file = APPLE_SILICON_FILE
        );
        let this = cx.entity().downgrade();
        let note = Notification::info(message)
            .id::<IntelNotice>()
            .action(|_, _, cx| {
                Button::new("intel-notice-ok").small().label(t!("OK")).on_click(cx.listener(|note, _, window, cx| note.dismiss(window, cx)))
            })
            .on_close(move |window, cx| _ = this.update(cx, |this, cx| this.intel_notice_closed(window, cx)));
        window.push_notification(note, cx);
        let live = self.live.clone();
        self.intel_notice = Some([
            cx.observe_in(&live, window, |this, _, window, cx| this.clear_intel_notice(window, cx)),
            cx.observe_in(&cx.entity(), window, |this, _, window, cx| this.clear_intel_notice(window, cx)),
        ]);
    }

    fn in_service(&self, cx: &mut App) -> bool {
        self.output_in_use(cx) || self.on_screen() || self.over.is_some()
    }

    /// Taken down as a service starts, it comes back at the next launch.
    fn clear_intel_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_service(cx) && self.intel_notice.take().is_some() {
            window.remove_notification::<IntelNotice>(cx);
        }
    }

    fn intel_notice_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.intel_notice.take().is_some() {
            let saved = self.db.set_setting(DISMISSED, VERSION);
            self.report(saved, window, cx);
        }
    }

    /// Closes it as its button does.
    pub fn qa_dismiss_intel_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_notification::<IntelNotice>(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{APPLE_SILICON_FILE, VERSION, due};

    #[test]
    fn the_intel_notice_comes_until_dismissed_and_again_with_another_version() {
        assert!(due(true, None, false));
        assert!(due(true, Some("0.0.1"), false), "dismissed in another version");
        assert!(!due(true, Some(VERSION), false));
        assert!(!due(true, None, true), "in a service");
        assert!(!due(false, None, false), "the version for this Mac");
    }

    #[test]
    fn the_intel_notice_names_a_file_the_release_has() {
        let script = include_str!("../../scripts/bundle.sh");
        let suffix = APPLE_SILICON_FILE.strip_suffix(".dmg").unwrap();
        assert!(script.contains(&format!("FOR_MAC={suffix} ")) && script.contains("Worship-Badi-$VERSION-$FOR_MAC.dmg"));
    }
}
