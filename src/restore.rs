//! *Restore from backup*, in Settings and on the screen of a library that doesn't open: no library is open there.
use crate::backup::{self, Unpacked};
use crate::diag::{UserError, plain_error, plain_reason};
use crate::look::dialog::{Question, ask_final};
use crate::look::notice::Notice;
use gpui_kit::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct Restore {
    /// The library's folder.
    pub dir: PathBuf,
    /// Where the file picker starts, else where it was last.
    pub start: Option<PathBuf>,
    /// The app is running on the library, and may have an output open.
    pub running: bool,
}

impl Restore {
    pub fn choose(self, window: &mut Window, cx: &mut App) {
        let paths = crate::platform::pick_file(self.start.as_deref(), t!("Restore").into(), cx);
        window
            .spawn(cx, async move |cx| {
                let Ok(picked) = paths.await else { return };
                _ = cx.update(|window, cx| {
                    let zip = self.report(picked, window, cx).flatten().and_then(|paths| paths.into_iter().next());
                    if let Some(zip) = zip {
                        self.open(zip, window, cx);
                    }
                });
            })
            .detach();
    }

    /// Checks that backup and asks.
    pub fn open(self, zip: PathBuf, window: &mut Window, cx: &mut App) {
        window
            .spawn(cx, async move |cx| {
                let dir = self.dir.clone();
                let unpacked = cx.background_spawn(async move { backup::unpack(&zip, &dir, crate::db::SCHEMA_VERSION) }).await;
                _ = cx.update(|window, cx| {
                    if let Some(unpacked) = self.report(unpacked, window, cx) {
                        self.confirm(unpacked, window, cx);
                    }
                });
            })
            .detach();
    }

    fn confirm(self, unpacked: Unpacked, window: &mut Window, cx: &mut App) {
        let description = self.description(&unpacked);
        // Taken by Restore; dropping it otherwise deletes the unpacked copy.
        let unpacked = Rc::new(Cell::new(Some(unpacked)));
        let left = unpacked.clone();
        let question = Question::new(t!("Restore this backup?"), description, t!("Restore and restart")).on_leave(move |_, cx| {
            // Deleting the unpacked copy (all the backup's media) waits on the disk: not on this thread.
            let unpacked = left.take();
            cx.background_spawn(async move { drop(unpacked) }).detach();
        });
        ask_final(question, window, cx, move |window, cx| {
            if let Some(unpacked) = unpacked.take()
                && self.report(unpacked.stage(), window, cx).is_some()
            {
                self.relaunch(window, cx);
            }
        });
    }

    fn description(&self, unpacked: &Unpacked) -> String {
        let mut paragraphs = vec![];
        if unpacked.damaged {
            paragraphs.push(t!("This backup looks damaged, so some of it may be missing or wrong. An older backup may be better.").into_owned());
        }
        // An automatic backup whose media folder lacks some files: the rest comes back, these are named first.
        let lost = &unpacked.missing;
        let mut files = lost.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
        if lost.len() > 5 {
            files.push_str(", …");
        }
        let folder = backup::MIRROR;
        match lost.len() {
            0 => {}
            1 => paragraphs.push(t!("1 media file in the \"%{folder}\" folder beside it is missing or damaged, so it \
                won't come back: %{files}.", folder = folder, files = files).into_owned()),
            n => paragraphs.push(t!("%{count} media files in the \"%{folder}\" folder beside it are missing or \
                damaged, so they won't come back: %{files}.", count = n, folder = folder, files = files).into_owned()),
        }
        // The folder's name is what backup.rs writes, so it stays in English.
        paragraphs.push(if unpacked.songs == 1 {
            t!(
                "This replaces your current library with the backup (1 song). Your current library is kept in a \
                 \"before-restore\" folder in %{folder}. Worship Badi restarts to finish.",
                folder = self.dir.display()
            )
            .into_owned()
        } else {
            t!(
                "This replaces your current library with the backup (%{count} songs). Your current library is kept in a \
                 \"before-restore\" folder in %{folder}. Worship Badi restarts to finish.",
                count = unpacked.songs,
                folder = self.dir.display()
            )
            .into_owned()
        });
        if !unpacked.media {
            paragraphs.push(
                t!("This backup has no background or media files, so the ones you have now stay in place.").into_owned(),
            );
        }
        // Restarting doesn't ask about these (`Operator::ask_quit`): said here.
        if self.running {
            paragraphs.push(
                t!("The output closes while it restarts, and unsaved edits to a song or slide are lost.").into_owned(),
            );
        }
        paragraphs.join("\n\n")
    }

    /// Quits, and starts the app again once this process has gone, keeping `WORSHIP_BADI_DB`
    /// (`platform::relaunch`).
    fn relaunch(&self, window: &mut Window, cx: &mut App) {
        if let Err(e) = crate::platform::relaunch(cx) {
            let error = anyhow::Error::new(e).context(UserError(
                t!("Worship Badi couldn't restart by itself. Quit and reopen it to finish the restore.").into_owned(),
            ));
            self.report::<()>(Err(error), window, cx);
        } else {
            crate::qa::relaunching();
        }
    }

    fn report<T>(&self, result: anyhow::Result<T>, window: &mut Window, cx: &mut App) -> Option<T> {
        let error = result.map_err(|e| {
            log::error!("{e:#}");
            // The general message sends the user to Settings.
            let message = match self.running {
                true => plain_error(&e, None),
                false => plain_reason(&e, None).unwrap_or_else(|| {
                    t!("That didn't work. The file errors.log in the library folder says why.").into_owned()
                }),
            };
            Notice::error(message).show(window, cx)
        });
        error.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::Restore;
    use crate::backup::Unpacked;
    use std::path::PathBuf;

    #[test]
    fn the_question_says_what_the_backup_holds_and_what_is_wrong_with_it() {
        let ask = |running, songs, damaged, media, missing| {
            let mut unpacked = Unpacked::default();
            (unpacked.songs, unpacked.damaged, unpacked.media, unpacked.missing) = (songs, damaged, media, missing);
            Restore { dir: PathBuf::from("/church"), start: None, running }.description(&unpacked)
        };
        let said = ask(false, 12, false, true, vec![]);
        assert!(said.contains("(12 songs)") && said.contains("\"before-restore\" folder in /church"), "{said}");
        assert!(!said.contains("\n\n"), "nothing else to say: {said}");
        let missing = (1..=6).map(|n| format!("{n}.jpg")).collect();
        let said = ask(true, 1, true, false, missing);
        let paragraphs: Vec<&str> = said.split("\n\n").collect();
        assert!(paragraphs[0].starts_with("This backup looks damaged"), "{said}");
        assert!(paragraphs[1].contains("1.jpg, 2.jpg, 3.jpg, 4.jpg, 5.jpg, …") && paragraphs[2].contains("(1 song)"), "{said}");
        assert!(paragraphs[3].contains("stay in place") && paragraphs[4].contains("The output closes"), "{said}");
    }
}
