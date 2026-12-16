//! The samples' buttons: the welcome's *Try a sample service*, and *Add* and *Remove* in Settings → Library. What goes
//! in and what may come out again is in [crate::samples].
use super::*;
use crate::samples;

// Actions, so Settings' buttons reach the operator from their window.
actions!(operator, [AddSamples, RemoveSamples]);

/// The samples are being added.
#[derive(Default)]
struct Adding(bool);

impl Global for Adding {}

/// Whether the samples are being added, for their buttons.
pub fn adding_samples(cx: &App) -> bool {
    cx.try_global::<Adding>().is_some_and(|adding| adding.0)
}

impl Operator {
    /// Adds the samples in the background and opens their service, with nothing loaded: the output doesn't change. While
    /// a slide is up or something is being typed, the open service and the keyboard stay where they are.
    pub(super) fn add_samples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut cx.default_global::<Adding>().0, true) {
            return;
        }
        cx.refresh_windows();
        let file = self.db.file();
        cx.spawn_in(window, async move |this, cx| {
            // Through a connection of its own: the outputs draw on this thread.
            let added = cx
                .background_spawn(async move {
                    samples::add(&Db::open(&file.ok_or_else(|| anyhow::anyhow!("the library isn't a file"))?)?)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                cx.set_global(Adding(false));
                cx.refresh_windows();
                // Also after a failure: the Bible may be in.
                let bible = this.bibles.get(this.bible_ix).map(|b| b.0);
                this.reload_bibles(bible, window, cx);
                let (service, new) = match added {
                    Ok(added) => added,
                    Err(e) => return this.tell(Err(e), window, cx),
                };
                this.forget_heard_texts();
                this.db.wrote_songs();
                // The prefs observer reads the songs again.
                this.prefs.update(cx, |_, cx| cx.notify());
                // The next letters typed would go to the screen as keys, and a new slide into this service.
                let searching = [&this.song_search, &this.reference, &this.bin.search];
                let typing = this.editor.is_some()
                    || this.item_editor.is_some()
                    || this.renaming
                    || window.has_active_dialog(cx)
                    || searching.iter().any(|field| {
                        let field = field.read(cx);
                        !field.value().is_empty() && field.focus_handle(cx).is_focused(window)
                    });
                let open = if typing || this.on_screen() { this.service_id } else { Some(service) };
                this.reload_services(open, window, cx);
                if open == Some(service) && !typing {
                    this.set_tab(2, window, cx);
                }
                let done = match new {
                    true => t!("The sample service is ready. To remove it later: Settings → Library → Samples."),
                    false => t!("The samples are already in your library."),
                };
                this.tell(Ok(done.into()), window, cx);
            });
        })
        .detach();
    }

    /// Removes the samples nobody changed or uses. What is on screen stays there.
    pub(super) fn remove_samples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if adding_samples(cx) {
            return;
        }
        // A name being typed for the service counts as a change.
        self.finish_rename(true, window, cx);
        let song = self.editor.as_ref().filter(|ed| ed.value(cx) != ed.original).map(|ed| ed.original.id);
        // Edits to one of its items count too: in the editor, maybe with another service open by now, or in a dialog (a
        // note). A new item (0) goes into the open service.
        let item = self.item_editor.as_ref().filter(|ed| ed.dirty(cx)).map(|ed| ed.id);
        let service = self.service_id.filter(|_| item == Some(0) || window.has_active_dialog(cx));
        let removed = match samples::remove(&self.db, song, service, item) {
            Ok(removed) => removed,
            Err(e) => return self.tell(Err(e), window, cx),
        };
        if self.editor.as_ref().is_some_and(|ed| removed.songs.contains(&ed.original.id)) {
            self.editor = None;
        }
        if self.item_editor.as_ref().is_some_and(|ed| removed.items.contains(&ed.id)) {
            self.item_editor = None;
        }
        for &id in &removed.songs {
            self.unload_song(id, cx);
        }
        self.reload_songs(cx);
        // The open one, or the first listed once that is gone.
        self.reload_services(self.service_id, window, cx);
        cx.refresh_windows();
        let done = match (removed.service || !removed.songs.is_empty(), removed.kept) {
            (true, false) => t!("The samples were removed."),
            (true, true) => t!("The samples were removed, except what you changed or use in a service."),
            (false, _) => t!("Nothing was removed: you changed the samples that are left, or use them in a service."),
        };
        self.tell(Ok(done.into()), window, cx);
    }

    /// Says how it went in the window it was asked from: Settings while that is in front, else this one.
    fn tell(&self, done: anyhow::Result<SharedString>, window: &mut Window, cx: &mut App) {
        let note = match done {
            Ok(done) => Notification::success(done),
            Err(e) => {
                log::error!("samples: {e:#}");
                Notification::error(format!("{e:#}"))
            }
        };
        match settings::window(cx).filter(|settings| cx.active_window() == Some(*settings)) {
            Some(settings) => _ = settings.update(cx, |_, window, cx| window.push_notification(note, cx)),
            None => window.push_notification(note, cx),
        }
    }
}
