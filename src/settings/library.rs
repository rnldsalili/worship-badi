//! The Library page: songs in and out as files, and the whole library backed up and restored,
//! by hand or automatically once a day.
use super::{group, library, report, setting_row};
use crate::db::Db;
use crate::{backup, songfile};
use anyhow::{Context as _, anyhow};
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::input::{InputState, NumberInput};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable, WindowExt, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// Automatic backups kept when the `auto_backup_keep` setting is missing, and the most it takes.
const KEEP_DEFAULT: usize = 10;
const KEEP_MAX: usize = 100;

/// The automatic backup settings: `auto_backup` ("on"), `auto_backup_dir`, `auto_backup_keep`.
struct AutoBackup {
    on: bool,
    dir: Option<PathBuf>,
    keep: usize,
}

impl AutoBackup {
    fn load(db: &Db) -> AutoBackup {
        let setting = |key| db.setting(key).ok().flatten();
        AutoBackup {
            on: setting("auto_backup").as_deref() == Some("on"),
            dir: setting("auto_backup_dir").filter(|d| !d.is_empty()).map(PathBuf::from),
            keep: setting("auto_backup_keep").and_then(|v| v.parse().ok()).unwrap_or(KEEP_DEFAULT),
        }
    }
}

/// The "Keep the last" field, made once by the Settings window.
pub(super) fn keep_input(window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let keep = AutoBackup::load(&library(cx).0).keep;
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(keep.to_string())
            .validate(|s, _| s.chars().all(|c| c.is_ascii_digit()))
            .step(1.)
            .min(1.)
            .max(KEEP_MAX as f64)
    })
}

/// Saves the "Keep the last" field while it holds a number from 1 to `KEEP_MAX`.
pub(super) fn save_keep(text: &str, window: &mut Window, cx: &mut App) {
    let Some(keep) = text.trim().parse::<usize>().ok().filter(|n| (1..=KEEP_MAX).contains(n)) else { return };
    let db = library(cx).0;
    if AutoBackup::load(&db).keep != keep {
        report(db.set_setting("auto_backup_keep", &keep.to_string()), window, cx);
    }
}

/// The page; Settings adds the song usage report below.
pub(super) fn render(keep: &Entity<InputState>, cx: &App) -> Stateful<Div> {
    let section = |title: Cow<'static, str>, group: Div| super::section(title, group, cx);
    let button = |id: &'static str, label: Cow<'static, str>, action: fn(&mut Window, &mut App)| {
        Button::new(id).label(label).small().outline().on_click(move |_, window, cx| action(window, cx))
    };
    super::page("library", t!("Library"))
        .child(section(
            t!("Songs"),
            group(
                [
                    setting_row(
                        t!("Import songs"),
                        t!("Song files or a folder of them: text, SongSelect, OpenLyrics, ChordPro, OpenSong, ProPresenter, \
                            FreeShow, PowerPoint, Word, or an OpenLP or EasyWorship library. Songs already here are skipped."),
                        button("import-songs", t!("Import…"), import_songs),
                        cx,
                    )
                    .into_any_element(),
                    setting_row(
                        t!("Find duplicates"),
                        t!("Songs imported twice, say from two apps under slightly different titles: compare them, \
                            then merge each group into the song you keep."),
                        button("find-duplicates", t!("Find…"), super::duplicates::open),
                        cx,
                    )
                    .into_any_element(),
                    setting_row(
                        t!("Export songs"),
                        t!("Every song as a file in a folder you choose, for other software or safekeeping: OpenLyrics, \
                            or ChordPro with the chords for the band."),
                        // Format names: the same in every language.
                        h_flex()
                            .gap_2()
                            .child(button("export-songs", "OpenLyrics…".into(), |window, cx| export_songs(false, window, cx)))
                            .child(button("export-chordpro", "ChordPro…".into(), |window, cx| export_songs(true, window, cx))),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
        ))
        .child(section(t!("Recently deleted"), deleted_rows(cx)))
        .child(section(
            t!("Backup"),
            group(
                [
                    setting_row(
                        t!("Back up library"),
                        t!("Songs, Bibles, themes, settings and backgrounds in one .zip file."),
                        button("back-up", t!("Back up…"), back_up),
                        cx,
                    )
                    .into_any_element(),
                    setting_row(
                        t!("Restore from backup"),
                        t!("Replaces this library with a backup and restarts. The current library is kept beside it."),
                        button("restore", t!("Restore…"), restore),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
        ))
        .child(section(t!("Automatic backups"), auto_backup_rows(keep, cx)))
        .child(section(t!("Inbox"), inbox_rows(cx)))
}

/// The songs deleted in the last 30 days, each with *Restore*, under a line that says what is here.
fn deleted_rows(cx: &App) -> Div {
    let deleted = library(cx).0.deleted_songs().inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
    let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
    let locale = crate::i18n::formatter_locale();
    let about = t!("Songs you delete or merge into another stay here for 30 days.");
    let rows: Vec<Div> = deleted
        .into_iter()
        .map(|song| {
            let day = t!("Deleted %{day}", day = crate::operator::day_label(song.day, locale.as_deref()));
            let about = if song.author.is_empty() { day.into_owned() } else { format!("{} · {day}", song.author) };
            let restore = Button::new(("restore-song", song.id as u64))
                .label(t!("Restore"))
                .small()
                .outline()
                .accessibility_label(t!("Restore \"%{name}\"", name = song.title))
                .on_click(move |_, window, cx| restore_song(song.id, window, cx));
            setting_row(song.title, about, restore, cx).py_2().border_t_1().border_color(border)
        })
        .collect();
    group([div().px_4().py_3().text_xs().text_color(muted).child(about).into_any_element()], cx)
        // About five rows, the rest a scroll away: merging duplicates can put hundreds here.
        .child(div().id("deleted-songs").max_h(px(270.)).overflow_y_scroll().children(rows))
}

/// Puts deleted song `id` back and says so in `window`: *Restore* above, and Undo after a deletion.
pub fn restore_song(id: i64, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    let Some(title) = report(db.restore_song(id), window, cx) else { return };
    // The operator reads its songs and service again when the prefs change.
    prefs.update(cx, |_, cx| cx.notify());
    window.push_notification(Notification::success(t!("Restored \"%{name}\"", name = title)), cx);
    window.refresh();
}

fn auto_backup_rows(keep: &Entity<InputState>, cx: &App) -> Div {
    let settings = AutoBackup::load(&library(cx).0);
    let folder = settings.dir.as_ref().map_or_else(|| t!("No folder chosen").into_owned(), |d| d.display().to_string());
    group(
        [
            setting_row(
                t!("Automatic backups"),
                t!("Once a day, at launch or while Worship Badi is open, a backup of the library goes into the folder \
                    below. Media files are copied once into its \"Worship Badi backup media\" folder, which the backups share."),
                Switch::new("auto-backup").checked(settings.on).accessibility_label(t!("Automatic backups")).on_click(
                    |on: &bool, window, cx| {
                        let db = library(cx).0;
                        if *on && AutoBackup::load(&db).dir.is_none() {
                            return choose_backup_folder(window, cx);
                        }
                        if report(db.set_setting("auto_backup", if *on { "on" } else { "off" }), window, cx).is_some() {
                            auto_backup_changed(window, cx);
                        }
                    },
                ),
                cx,
            )
            .into_any_element(),
            setting_row(
                t!("Backup folder"),
                if crate::platform::MAC_CONVENTIONS {
                    t!("An external or cloud-synced folder keeps backups safe if this Mac fails.")
                } else {
                    t!("An external or cloud-synced folder keeps backups safe if this computer fails.")
                },
                h_flex()
                    .gap_2()
                    .max_w(px(320.))
                    .child(div().min_w_0().text_xs().truncate().text_color(cx.theme().muted_foreground).child(folder))
                    .child(
                        Button::new("auto-backup-folder")
                            .label(t!("Choose…"))
                            .small()
                            .outline()
                            .on_click(|_, window, cx| choose_backup_folder(window, cx)),
                    ),
                cx,
            )
            .into_any_element(),
            setting_row(
                t!("Keep the last"),
                t!("Older automatic backups in the folder are deleted, and media files no kept backup uses. Other files \
                    there are never touched."),
                div().w(px(120.)).child(NumberInput::new(keep).small().accessibility_label(t!("Automatic backups to keep"))),
                cx,
            )
            .into_any_element(),
        ],
        cx,
    )
}

/// Asks for the automatic backup folder, then turns automatic backups on.
fn choose_backup_folder(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t!("Choose").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            _ = cx.update(|window, cx| {
                let db = library(cx).0;
                let saved = db.set_setting("auto_backup_dir", &dir.to_string_lossy()).and_then(|()| db.set_setting("auto_backup", "on"));
                if report(saved, window, cx).is_some() {
                    auto_backup_changed(window, cx);
                }
            });
        })
        .detach();
}

/// The inbox folder (`inbox_dir`, empty = off): new service packages and song files in it are
/// offered in the operator's Inbox menu ([crate::inbox]).
fn inbox_rows(cx: &App) -> Div {
    let dir = library(cx).0.setting("inbox_dir").ok().flatten().filter(|d| !d.is_empty());
    let folder = dir.clone().unwrap_or_else(|| t!("Off").into_owned());
    group(
        [setting_row(
            t!("Inbox folder"),
            t!("Service packages and song files that arrive in this folder (shared with iCloud Drive, Dropbox or \
                Syncthing) are listed in the toolbar's Inbox to import. Files there are never changed or deleted."),
            h_flex()
                .gap_2()
                .max_w(px(360.))
                .child(div().min_w_0().text_xs().truncate().text_color(cx.theme().muted_foreground).child(folder))
                .child(
                    Button::new("inbox-folder")
                        .label(t!("Choose…"))
                        .small()
                        .outline()
                        .on_click(|_, window, cx| choose_inbox_folder(window, cx)),
                )
                .when(dir.is_some(), |row| {
                    row.child(Button::new("inbox-off").label(t!("Turn off")).small().outline().on_click(|_, window, cx| {
                        set_inbox_dir("", window, cx);
                    }))
                }),
            cx,
        )
        .into_any_element()],
        cx,
    )
}

fn choose_inbox_folder(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t!("Choose").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            _ = cx.update(|window, cx| set_inbox_dir(&dir.to_string_lossy(), window, cx));
        })
        .detach();
}

fn set_inbox_dir(dir: &str, window: &mut Window, cx: &mut App) {
    if report(library(cx).0.set_setting("inbox_dir", dir), window, cx).is_some() {
        window.refresh();
        crate::inbox::changed(cx);
    }
}

/// Automatic backups this run: one being written, and whether a failure, or a zip in the folder that
/// can't be read, was already shown.
#[derive(Default)]
struct AutoBackupRun {
    writing: bool,
    warned: bool,
    told_unreadable: bool,
}

impl Global for AutoBackupRun {}

/// Redraws the page and backs up now if one is due, showing a failure again.
fn auto_backup_changed(window: &mut Window, cx: &mut App) {
    let run = cx.default_global::<AutoBackupRun>();
    (run.warned, run.told_unreadable) = (false, false);
    window.refresh();
    auto_back_up(window.window_handle(), cx);
}

/// Backs up into the automatic backup folder whenever one is due: shortly after launch (so the
/// operator window is up first), then checked hourly while the app is open. Failures are logged
/// and shown once in `window`. Nothing runs at quit: zipping big videos could hold it up, and the
/// next launch's backup holds this session's changes.
pub fn start_auto_backups(window: AnyWindowHandle, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut wait = Duration::from_secs(10);
        loop {
            cx.background_executor().timer(wait).await;
            cx.update(|cx| auto_back_up(window, cx));
            wait = Duration::from_secs(60 * 60);
        }
    })
    .detach();
}

fn auto_back_up(window: AnyWindowHandle, cx: &mut App) {
    let db = library(cx).0;
    let AutoBackup { on, dir, keep } = AutoBackup::load(&db);
    let (Some(dir), Some(library)) = (dir.filter(|_| on), db.file()) else { return };
    if std::mem::replace(&mut cx.default_global::<AutoBackupRun>().writing, true) {
        return;
    }
    let media = db.media_dir();
    // All in the background, as the outputs share this thread: the folder may be on a slow drive,
    // and the copy rewrites the whole database (Bibles too), through a connection of its own. At low
    // priority: it starts while the service is set up and video decodes.
    cx.spawn(async move |cx| {
        let written = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                if !backup::auto_backup_due(&dir)? {
                    return Ok(None);
                }
                backup::Snapshot::take_file(&library, media)?.write_auto(&dir, keep).map(Some)
            })
            .await;
        cx.update(|cx| {
            cx.global_mut::<AutoBackupRun>().writing = false;
            match written {
                Ok(Some(written)) => {
                    log::info!("automatic backup: wrote {}", written.zip.display());
                    if let Some(file) = written.unreadable {
                        auto_backup_unreadable(&file, window, cx);
                    }
                }
                Ok(None) => {}
                Err(e) => auto_backup_failed(e, window, cx),
            }
        });
    })
    .detach();
}

/// A zip in the backup folder that can't be read: no media file there is deleted while it may list
/// any, so the shared media folder no longer shrinks. Shown once a run, like a failure.
fn auto_backup_unreadable(file: &str, window: AnyWindowHandle, cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<AutoBackupRun>().told_unreadable, true) {
        return;
    }
    let message = t!("Worship Badi can't read %{file} in the automatic backup folder, so no old media file there is deleted. \
        Move it out of the folder if it isn't a backup.", file = file);
    _ = window.update(cx, |_, window, cx| window.push_notification(Notification::warning(message), cx));
}

fn auto_backup_failed(e: anyhow::Error, window: AnyWindowHandle, cx: &mut App) {
    log::error!("automatic backup: {e:#}");
    if std::mem::replace(&mut cx.default_global::<AutoBackupRun>().warned, true) {
        return;
    }
    let message = t!("Automatic backup failed: %{error}. Check the folder in Settings → Library.", error = format!("{e:#}"));
    _ = window.update(cx, |_, window, cx| window.push_notification(Notification::warning(message), cx));
}

/// Asks for song files or folders and adds their songs to the library, skipping songs it already
/// has. Works from any window; the operator's song list follows the change.
pub fn import_songs(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: true,
        multiple: true,
        prompt: Some(t!("Import").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            _ = cx.update(|window, cx| import_song_files(paths, window, cx));
        })
        .detach();
}

/// Adds the songs in `paths` to the library, skipping songs it already has, and reports in
/// `window`: the import above, and files dropped on the operator window.
pub fn import_song_files(paths: Vec<std::path::PathBuf>, window: &mut Window, cx: &mut App) {
    let (file, handle) = (library(cx).0.file(), window.window_handle());
    // On the app, not the window: Settings may close before the songs are written, and the operator must still hear.
    cx.spawn(async move |cx| {
        // Read and written off this thread, through a connection of its own: the outputs draw on this one.
        let (added, found, failed) = cx
            .background_spawn(async move {
                let (found, failed) = songfile::read_all(&paths);
                let file = file.context("the library isn't a file");
                (file.and_then(|f| Db::open(&f)?.add_songs(&found)), found.len(), failed)
            })
            .await;
        if added.is_ok() {
            cx.update(|cx| {
                let (db, prefs) = library(cx);
                db.wrote_songs();
                // The operator reloads its song list whenever the prefs change.
                prefs.update(cx, |_, cx| cx.notify());
            });
        }
        let notification = match added {
            Ok(added) => {
                let summary = songfile::import_summary(added, found - added, &failed);
                if failed.is_empty() { Notification::success(summary) } else { Notification::warning(summary) }
            }
            Err(e) => {
                log::error!("{e:#}");
                Notification::error(format!("{e:#}"))
            }
        };
        // Gone with its window, if that closed meanwhile; the songs are in either way.
        _ = handle.update(cx, |_, window, cx| window.push_notification(notification, cx));
    })
    .detach();
}

/// Writes every song into a chosen folder, as ChordPro or else OpenLyrics.
fn export_songs(chordpro: bool, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t!("Export").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            let Ok(file) = cx.update(|_, cx| library(cx).0.file()) else { return };
            let export = if chordpro { songfile::export_chordpro } else { songfile::export_all };
            // Every song read through a connection of its own: the outputs share this thread.
            let written = cx
                .background_spawn(async move {
                    let all = Db::open_read_only(&file.context("the library isn't a file")?)?.search_songs("")?;
                    export(&all, &dir).map(|n| (n, dir))
                })
                .await;
            _ = cx.update(|window, cx| {
                if let Some((n, dir)) = report(written, window, cx) {
                    let folder = dir.display();
                    let message = if n == 1 {
                        t!("Exported 1 song to %{folder}", folder = folder)
                    } else {
                        t!("Exported %{count} songs to %{folder}", count = n, folder = folder)
                    };
                    window.push_notification(Notification::success(message), cx);
                }
            });
        })
        .detach();
}

fn back_up(window: &mut Window, cx: &mut App) {
    let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
    let path = cx.prompt_for_new_path(&dir, Some(&backup::default_name()));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(zip))) = path.await else { return };
            // Copied and zipped beside the app through a connection of its own, as automatic backups are:
            // the outputs share this thread. A library in memory has no file to read, so it is copied here.
            let found = cx.update(|window, cx| {
                let db = library(cx).0;
                let snapshot = db.file().is_none().then(|| backup::Snapshot::take(&db)).transpose();
                report(snapshot, window, cx).map(|snapshot| (snapshot, db.file(), db.media_dir()))
            });
            let Ok(Some((snapshot, file, media))) = found else { return };
            let written = cx
                .background_spawn(async move {
                    let snapshot = match snapshot {
                        Some(snapshot) => snapshot,
                        None => backup::Snapshot::take_file(&file.unwrap_or_default(), media)?,
                    };
                    snapshot.write_zip(&zip).map(|()| zip)
                })
                .await;
            _ = cx.update(|window, cx| {
                if let Some(zip) = report(written, window, cx) {
                    window.push_notification(Notification::success(t!("Backed up to %{file}", file = zip.display())), cx);
                }
            });
        })
        .detach();
}

fn restore(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t!("Restore").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(zip) = paths.into_iter().next() else { return };
            let found = cx.update(|window, cx| {
                let db = library(cx).0;
                report(db.schema_version().map(|version| (backup::library_dir(&db), version)), window, cx)
            });
            let Ok(Some((dir, version))) = found else { return };
            let unpacked = cx.background_spawn(async move { backup::unpack(&zip, &dir, version).map(|u| (u, dir)) }).await;
            _ = cx.update(|window, cx| {
                if let Some((unpacked, dir)) = report(unpacked, window, cx) {
                    confirm_restore(unpacked, &dir, window, cx);
                }
            });
        })
        .detach();
}

fn confirm_restore(unpacked: backup::Unpacked, dir: &std::path::Path, window: &mut Window, cx: &mut App) {
    // The folder's name is what backup.rs writes, so it stays in English.
    let description = if unpacked.songs == 1 {
        t!(
            "This replaces your current library with the backup (1 song). Your current library is kept in a \
             \"before-restore\" folder in %{folder}. Worship Badi restarts to finish.",
            folder = dir.display()
        )
    } else {
        t!(
            "This replaces your current library with the backup (%{count} songs). Your current library is kept in a \
             \"before-restore\" folder in %{folder}. Worship Badi restarts to finish.",
            count = unpacked.songs,
            folder = dir.display()
        )
    };
    // An automatic backup whose media folder lacks some files: the rest comes back, these are named first.
    let lost = &unpacked.missing;
    let mut files = lost.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
    if lost.len() > 5 {
        files.push_str(", …");
    }
    let folder = backup::MIRROR;
    let description = match lost.len() {
        0 => description.into_owned(),
        1 => format!("{} {description}", t!("1 media file in the \"%{folder}\" folder beside it is missing or damaged, so it \
            won't come back: %{files}.", folder = folder, files = files)),
        n => format!("{} {description}", t!("%{count} media files in the \"%{folder}\" folder beside it are missing or \
            damaged, so they won't come back: %{files}.", count = n, folder = folder, files = files)),
    };
    // Taken by Restore; dropping it otherwise deletes the unpacked copy.
    let unpacked = Rc::new(Cell::new(Some(unpacked)));
    window.open_alert_dialog(cx, move |alert, _, _| {
        let (on_ok, on_close) = (unpacked.clone(), unpacked.clone());
        alert
            .confirm()
            .title(t!("Restore this backup?"))
            .description(description.clone())
            .ok_text(t!("Restore and restart"))
            .cancel_text(t!("Cancel"))
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                if let Some(unpacked) = on_ok.take()
                    && report(unpacked.stage(), window, cx).is_some()
                {
                    relaunch(window, cx);
                }
                true
            })
            // Deleting the unpacked copy (all the backup's media) waits on the disk: not on this thread.
            .on_close(move |_, _, cx| {
                let unpacked = on_close.take();
                cx.background_spawn(async move { drop(unpacked) }).detach();
            })
    });
}

/// Quits, and starts the app again once this process has gone, keeping `WORSHIP_BADI_DB`
/// (`platform::relaunch`).
fn relaunch(window: &mut Window, cx: &mut App) {
    if let Err(e) = crate::platform::relaunch(cx) {
        report::<()>(Err(anyhow!("can't restart: {e}. Quit and reopen Worship Badi to finish the restore.")), window, cx);
    }
}
