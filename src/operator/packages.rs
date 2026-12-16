//! Service packages from the services menu, dropped files and the inbox, and the toolbar's Inbox
//! menu. The format and the import are in `package.rs`, the folder watching in `inbox.rs`.
use super::*;
use crate::inbox::{self, Found};
use crate::db::Words;
use crate::package;
use anyhow::Context as _;
use gpui_kit::component::badge::Badge;
use std::path::PathBuf;

impl Operator {
    /// Export service… in the services menu: a save panel, then the package is written in the
    /// background.
    pub(super) fn export_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name, date, _)) = self.services.iter().find(|s| Some(s.0) == self.service_id).cloned() else { return };
        let file = package::file_name(&name, &date.unwrap_or_else(service::today_iso));
        let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
        let path = cx.prompt_for_new_path(&dir, Some(&file));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else { return };
            // Reading the library needs the connection, which lives on this thread; zipping doesn't.
            let packed = this.update_in(cx, |this, window, cx| this.report(package::pack(&this.db, id), window, cx));
            let Ok(Some(packed)) = packed else { return };
            let written = cx.background_spawn(async move { packed.write(&path).map(|()| path) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = this.report(written, window, cx) {
                    let message = t!("Exported \"%{name}\" to %{path}", name = name, path = path.display());
                    window.push_notification(Notification::success(message), cx);
                }
            });
        })
        .detach();
    }

    /// Import service… in the services menu.
    pub(super) fn import_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("Import").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            _ = this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.import_package(path, None, window, cx);
                }
            });
        })
        .detach();
    }

    /// The import gave a track to songs that had none: the loaded copy and the editor's have it too, or the next save would
    /// take it away again.
    fn tracks_filled(&mut self) {
        let db = self.db.clone();
        let saved = |id: i64| db.song(id).ok().flatten().and_then(|song| song.track_id);
        if let Some(song) = self.song.as_mut().filter(|song| song.track_id.is_none()) {
            song.track_id = saved(song.id);
        }
        if let Some(ed) = self.editor.as_mut().filter(|ed| ed.original.track_id.is_none()) {
            ed.original.track_id = saved(ed.original.id);
            ed.track_id = ed.track_id.or(ed.original.track_id);
        }
    }

    /// Unpacks the package at `path` in the background, adds it to the library and opens its
    /// service, with nothing loaded: the output doesn't change. Songs here with other words are asked about first, once
    /// for all. An inbox file is remembered once imported.
    pub(super) fn import_package(
        &mut self,
        path: PathBuf,
        mut from_inbox: Option<Found>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.db.file();
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move {
                let package = package::read(&path)?;
                let library = Db::open_read_only(&library.context("the library isn't a file")?)?;
                let other = library.sort_songs(&package.songs().collect::<Vec<_>>())?.1;
                Ok((package, other))
            });
            let read = read.await;
            let Ok(Some((mut package, other))) = this.update_in(cx, |this, window, cx| this.report(read, window, cx)) else { return };
            let mut words = Words::Mine;
            if !other.is_empty() {
                let Ok(answer) = cx.update(|window, cx| settings::ask_other_words(&other, window, cx)) else { return };
                words = match answer.await {
                    Some(words) => words,
                    // No answer: it stays in the inbox, to ask again.
                    None if from_inbox.is_some() => return,
                    None => Words::Mine,
                };
            }
            let here = this.update_in(cx, |this, window, cx| this.report(package::Here::of(&this.db), window, cx));
            let Ok(Some(mut here)) = here else { return };
            for tries in 1.. {
                // Its files compared with the library's and copied in, off this thread: a video can be big.
                let (prepared, back) = cx.background_spawn(async move { (package::prepare(&package, here), package) }).await;
                package = back;
                let again = this.update_in(cx, |this, window, cx| {
                    let prepared = this.report(prepared, window, cx)?;
                    let name = match package.name().trim() {
                        // A default name, in the language showing.
                        "" => &t!("Imported service"),
                        name => name,
                    };
                    let name = service::unique_name(name, &this.services);
                    // None: another package or an edit changed the themes or media bin meanwhile.
                    let imported = package::import_prepared(&this.db, &package, prepared, &name, &other, words);
                    let Some((id, summary)) = this.report(imported, window, cx)? else {
                        return this.report(package::Here::of(&this.db), window, cx);
                    };
                    if let Some(file) = from_inbox.take() {
                        this.report(inbox::remember(&file, cx), window, cx);
                    }
                    cx.default_global::<crate::library::ChangedSongs>().0.extend(&summary.songs_changed);
                    // New themes reach the previews, and new songs the song list, through the prefs observer.
                    if let Some(themes) = this.report(this.db.themes(), window, cx) {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.themes = themes.into_iter().map(Arc::new).collect();
                            cx.notify();
                        });
                    }
                    this.tracks_filled();
                    // Before the service, whose media items look their files up in the bin.
                    this.reload_media(window, cx);
                    this.reload_services(Some(id), window, cx);
                    this.set_tab(2, window, cx);
                    let message = summary.message(&name);
                    let note = if summary.warn() { Notification::warning(message) } else { Notification::success(message) };
                    window.push_notification(note, cx);
                    None
                });
                match again {
                    Ok(Some(fresh)) if tries < 5 => here = fresh,
                    // A backstop: a library that changes under every try.
                    Ok(Some(_)) => {
                        let message = t!("The library kept changing while %{file} was imported, so it wasn't. Import it again.",
                            file = file);
                        _ = this.update_in(cx, |_, window, cx| window.push_notification(Notification::error(message), cx));
                        break;
                    }
                    _ => break,
                }
            }
            // Its unpacked copy is deleted where it is dropped: not on this thread.
            cx.background_spawn(async move { drop(package) }).detach();
        })
        .detach();
    }

    /// Import in the Inbox menu: a package as a service, a song file through the Library import.
    fn import_inbox(&mut self, file: Found, window: &mut Window, cx: &mut Context<Self>) {
        if file.is_package() {
            self.import_package(file.path.clone(), Some(file), window, cx);
        } else {
            settings::import_song_files(vec![file.path.clone()], Some(file), window, cx);
        }
    }

    /// *Import* for the file of that name in the Inbox menu, for the QA channel.
    pub fn qa_inbox(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let offered = cx.try_global::<inbox::Inbox>().and_then(|i| i.files.iter().find(|f| f.seen.name == name));
        if let Some(file) = offered.cloned() {
            self.import_inbox(file, window, cx);
        }
    }

    /// The toolbar's Inbox menu, while an inbox folder is set: the new files, counted on a badge,
    /// each with Import and Dismiss, and Check inbox.
    pub(super) fn render_inbox(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let inbox = cx.try_global::<inbox::Inbox>()?;
        inbox.dir.as_ref()?;
        let files = inbox.files.clone();
        let spoken = match files.len() {
            0 => t!("Inbox, nothing new"),
            1 => t!("Inbox, 1 new file"),
            n => t!("Inbox, %{count} new files", count = n),
        };
        let entity = cx.entity().downgrade();
        let button = Button::new("inbox")
            .small()
            .ghost()
            .icon(IconName::Inbox)
            .accessibility_label(spoken)
            .tooltip(t!("New service packages and song files in the inbox folder"))
            .dropdown_menu(move |menu, window, cx| {
                let menu = files.iter().fold(menu.scrollable(true), |menu, file| {
                    let (entity, file) = (entity.clone(), file.clone());
                    let icon = if file.is_package() { IconName::ListOrdered } else { IconName::Music };
                    menu.submenu_with_icon(Some(icon.into()), file.seen.name.clone(), window, cx, move |sub, _, _| {
                        let (import, dismiss) = ((entity.clone(), file.clone()), (entity.clone(), file.clone()));
                        sub.item(PopupMenuItem::new(t!("Import")).on_click(move |_, window, cx| {
                            let (entity, file) = &import;
                            _ = entity.update(cx, |this, cx| this.import_inbox(file.clone(), window, cx));
                        }))
                        .item(PopupMenuItem::new(t!("Dismiss")).on_click(move |_, window, cx| {
                            let (entity, file) = &dismiss;
                            _ = entity.update(cx, |this, cx| this.report(inbox::remember(file, cx), window, cx));
                        }))
                    })
                });
                let menu = if files.is_empty() { menu.label(t!("Nothing new")) } else { menu.separator() };
                menu.item(PopupMenuItem::new(t!("Check inbox")).on_click(|_, _, cx| inbox::check(cx)))
            });
        Some(Badge::new().count(inbox.files.len()).child(button))
    }
}
