//! The Library page: songs in and out as files, and the whole library backed up and restored,
//! by hand or automatically once a day.
use super::{group, library, report, scaled, scaled_px, setting_row};
use crate::db::{Db, DeletedSong, OtherWords, Words};
use crate::inbox::Found;
use crate::library::{ChangedSongs, OperatorWindow};
use crate::operator::{AddSamples, Operator, RemoveSamples, adding_samples};
use crate::songfile::{self, Imported};
use crate::{backup, samples};
use anyhow::{Context as _, anyhow};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{InputState, NumberInput};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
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

/// The automatic backup settings: `auto_backup` ("off"; anything else = on), `auto_backup_dir`, `auto_backup_keep`.
struct AutoBackup {
    on: bool,
    /// The folder the user chose, which gets the media files too. None: `backup::own_folder`, the database alone, as
    /// media copied on the same disk would double its size for little safety.
    dir: Option<PathBuf>,
    keep: usize,
}

impl AutoBackup {
    fn load(db: &Db) -> AutoBackup {
        let setting = |key| db.setting(key).ok().flatten();
        AutoBackup {
            on: setting("auto_backup").as_deref() != Some("off"),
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
                        t!("Song files or a folder of them: text, SongSelect, OpenLyrics, ChordPro, OnSong, OpenSong, ProPresenter, \
                            FreeShow, VideoPsalm, FreeWorship, PowerPoint, Word, or an OpenLP or EasyWorship library. \
                            Songs already here are skipped."),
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
        .child(section(t!("Samples"), sample_rows(cx)))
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

/// *Add* and *Remove* for the samples of the operator's welcome; the operator does both.
fn sample_rows(cx: &App) -> Div {
    let adding = adding_samples(cx);
    let button = |id: &'static str, label: Cow<'static, str>| Button::new(id).label(label).small().outline();
    let buttons = h_flex()
        .gap_2()
        .child(
            button("add-samples", t!("Add"))
                .tooltip(samples::bible_rights())
                .loading(adding)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(AddSamples), cx)),
        )
        .child(
            button("remove-samples", t!("Remove"))
                .disabled(adding || !samples::added(&library(cx).0))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(RemoveSamples), cx)),
        );
    let about = t!("A short service, 17 hymns and the King James Version, to try the app with. Remove takes out the service \
        and the hymns, but nothing you changed or use in another service. The Bible stays: the Bible tab removes it.");
    group([setting_row(t!("Sample service"), about, buttons, cx).into_any_element()], cx)
}

/// The songs deleted in the last 30 days, each with *Restore*, under a line that says what is here.
fn deleted_rows(cx: &App) -> Div {
    let deleted = library(cx).0.deleted_songs().inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
    let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
    let locale = crate::i18n::formatter_locale();
    let about = t!("Songs you delete or merge into another stay here for 30 days, and so does a song as it was before an \
        import gave it new words. Restoring an older version puts the present one here in its place.");
    let row = move |song: &DeletedSong, cx: &App| {
        let id = song.id;
        let day = crate::operator::day_label(song.day, locale.as_deref());
        let (title, about) = match song.older {
            true => (t!("%{name}, as it was before %{day}", name = song.title, day = day).into_owned(), t!("Older version")),
            false => (song.title.clone(), t!("Deleted %{day}", day = day)),
        };
        let about = if song.author.is_empty() { about.into_owned() } else { format!("{} · {about}", song.author) };
        let restore = Button::new(("restore-song", id as u64))
            .label(t!("Restore"))
            .small()
            .outline()
            .accessibility_label(t!("Restore \"%{name}\"", name = title))
            .on_click(move |_, window, cx| restore_song(id, window, cx));
        let full = SharedString::from(title.clone());
        // One line each: the list measures its first row for all of them.
        setting_row(title, about, restore, cx)
            .id(("deleted-song", id as u64))
            .w_full()
            .truncate()
            .py_2()
            .border_t_1()
            .border_color(border)
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
    };
    // About five rows, the rest a scroll away. Past some hundred only those in view are drawn: an import can put thousands
    // here. Fewer are all there, for Tab and a screen reader, which reach nothing that isn't drawn.
    let rows = match deleted.len() {
        0..=200 => {
            let rows = deleted.iter().map(|song| row(song, cx));
            div().id("deleted-songs").max_h(px(270.)).overflow_y_scroll().children(rows).into_any_element()
        }
        many => uniform_list("deleted-songs", many, move |range, _, cx| {
            deleted[range].iter().map(|song| row(song, cx)).collect::<Vec<_>>()
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .max_h(px(270.))
        .into_any_element(),
    };
    group([div().px_4().py_3().text_xs().text_color(muted).child(about).into_any_element()], cx).child(rows)
}

/// Puts the song of row `row` of the deleted songs back and says so in `window`: *Restore* above, and Undo after a
/// deletion.
pub fn restore_song(row: i64, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    let Some(song) = report(db.restore_song(row), window, cx) else { return };
    cx.default_global::<ChangedSongs>().0.push(song.id);
    // The operator reads its songs and service again when the prefs change.
    prefs.update(cx, |_, cx| cx.notify());
    window.push_notification(Notification::success(t!("Restored \"%{name}\"", name = song.title)), cx);
    window.refresh();
}

fn auto_backup_rows(keep: &Entity<InputState>, cx: &App) -> Div {
    let settings = AutoBackup::load(&library(cx).0);
    let folder = settings.dir.as_ref().map_or_else(|| t!("Beside the library").into_owned(), |d| d.display().to_string());
    group(
        [
            setting_row(
                t!("Automatic backups"),
                if settings.dir.is_some() {
                    t!("Once a day, at launch or while Worship Badi is open, a backup of the library goes into the folder \
                        below. Media files are copied once into its \"Worship Badi backup media\" folder, which the backups share.")
                } else {
                    t!("Once a day, at launch or while Worship Badi is open, a backup of the library goes into the folder \
                        below. Backgrounds and media files are backed up only to a folder you choose.")
                },
                Switch::new("auto-backup").checked(settings.on).accessibility_label(t!("Automatic backups")).on_click(
                    |on: &bool, window, cx| {
                        if report(library(cx).0.set_setting("auto_backup", if *on { "on" } else { "off" }), window, cx).is_some() {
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
                    .max_w(relative(0.65))
                    .child(div().min_w_0().text_xs().truncate().text_color(cx.theme().muted_foreground).child(folder))
                    .child(
                        Button::new("auto-backup-show")
                            .label(t!("Show"))
                            .small()
                            .outline()
                            .on_click(|_, window, cx| show_backup_folder(window, cx)),
                    )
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
                div().w(scaled(120.)).child(NumberInput::new(keep).small().accessibility_label(t!("Automatic backups to keep"))),
                cx,
            )
            .into_any_element(),
        ],
        cx,
    )
}

/// Opens the automatic backup folder in the Finder or file manager: the app's own one is hidden on a Mac.
fn show_backup_folder(window: &mut Window, cx: &mut App) {
    let db = library(cx).0;
    let (Some(library), chosen) = (db.file(), AutoBackup::load(&db).dir) else { return };
    window
        .spawn(cx, async move |cx| {
            // Off this thread: the folder may be on a slow drive, or one that is gone.
            let dir = cx.background_spawn(async move {
                let dir = match chosen {
                    Some(dir) => dir,
                    None => backup::make_own_folder(&library)?,
                };
                std::fs::read_dir(&dir).with_context(|| format!("can't open the backup folder {}", dir.display()))?;
                Ok(dir)
            });
            let dir = dir.await;
            _ = cx.update(|window, cx| {
                if let Some(dir) = report(dir, window, cx) {
                    cx.open_with_system(&dir);
                }
            });
        })
        .detach();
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
                .max_w(relative(0.65))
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
    // Every window: the folder may be chosen from the operator's notice while Settings is open.
    cx.refresh_windows();
    auto_back_up(window.window_handle(), cx).detach();
}

/// Backs up into the automatic backup folder whenever one is due: shortly after launch (so the
/// operator window is up first), then checked hourly while the app is open. Failures are logged
/// and shown once in `window`. Nothing runs at quit: zipping big videos could hold it up, and the
/// next launch's backup holds this session's changes.
pub fn start_auto_backups(window: AnyWindowHandle, operator: WeakEntity<Operator>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut wait = Duration::from_secs(10);
        loop {
            cx.background_executor().timer(wait).await;
            cx.update(|cx| check_auto_backup(window, operator.clone(), cx));
            wait = Duration::from_secs(60 * 60);
        }
    })
    .detach();
}

/// One of the checks of `start_auto_backups`, then the notice about the folder if it is time for it. The QA channel
/// asks for one by itself.
pub fn check_auto_backup(window: AnyWindowHandle, operator: WeakEntity<Operator>, cx: &mut App) {
    let checked = auto_back_up(window, cx);
    cx.spawn(async move |cx| {
        if checked.await {
            cx.update(|cx| offer_backup_folder(window, &operator, cx));
        }
    })
    .detach();
}

/// Whether the user chose an automatic backup folder, for the QA channel: a driven library may be a copy of a real
/// one, and its folder is not a test's to write to.
pub fn backup_folder_chosen(cx: &App) -> bool {
    AutoBackup::load(&library(cx).0).dir.is_some()
}

struct BackupFolderNotice;

/// Says once (`backup_offer`) that backups are kept on this computer only, with a button to choose a folder: when the
/// library has songs to lose, and never while an output is open or waiting for its display.
fn offer_backup_folder(window: AnyWindowHandle, operator: &WeakEntity<Operator>, cx: &mut App) {
    let db = library(cx).0;
    let settings = AutoBackup::load(&db);
    let told = db.setting("backup_offer").ok().flatten().is_some();
    if told || !settings.on || settings.dir.is_some() || db.search_song_heads("", 1).map_or(true, |songs| songs.is_empty()) {
        return;
    }
    if operator.update(cx, |operator, cx| operator.output_in_use(cx)).unwrap_or(true) {
        return;
    }
    if let Err(e) = db.set_setting("backup_offer", "shown") {
        return log::error!("{e:#}");
    }
    let message = t!("Worship Badi backs up your library once a day, on this computer only. Choose an external or synced \
        folder to still have a backup if this computer fails.");
    let choose = |_: &mut Notification, _: &mut Window, cx: &mut Context<Notification>| {
        Button::new("choose-backup-folder").small().label(t!("Choose…")).on_click(cx.listener(|this, _, window, cx| {
            this.dismiss(window, cx);
            choose_backup_folder(window, cx);
        }))
    };
    let notice = Notification::info(message).id::<BackupFolderNotice>().action(choose);
    _ = window.update(cx, |_, window, cx| window.push_notification(notice, cx));
}

/// Notes the day of a backup that was written, by hand or automatic (`last_backup`, yyyy-mm-dd).
fn record_backup(cx: &App) {
    if let Err(e) = library(cx).0.set_setting("last_backup", &backup::today()) {
        log::error!("{e:#}");
    }
}

/// Writes an automatic backup if one is due. True once there is one from the last day; false when they are off, one
/// is being written, or it failed.
fn auto_back_up(window: AnyWindowHandle, cx: &mut App) -> Task<bool> {
    let db = library(cx).0;
    let AutoBackup { on, dir, keep } = AutoBackup::load(&db);
    let Some(library) = db.file().filter(|_| on) else { return Task::ready(false) };
    if std::mem::replace(&mut cx.default_global::<AutoBackupRun>().writing, true) {
        return Task::ready(false);
    }
    let media = if dir.is_some() { db.media_dir() } else { PathBuf::new() };
    // All in the background, as the outputs share this thread: the folder may be on a slow drive,
    // and the copy rewrites the whole database (Bibles too), through a connection of its own. At low
    // priority: it starts while the service is set up and video decodes.
    cx.spawn(async move |cx| {
        let written = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let dir = match dir {
                    Some(dir) => dir,
                    None => backup::make_own_folder(&library)?,
                };
                if !backup::auto_backup_due(&dir)? {
                    return Ok(None);
                }
                backup::Snapshot::take_file(&library, media)?.write_auto(&dir, keep).map(Some)
            })
            .await;
        cx.update(|cx| {
            cx.global_mut::<AutoBackupRun>().writing = false;
            let backed_up = written.is_ok();
            match written {
                Ok(Some(written)) => {
                    log::info!("automatic backup: wrote {}", written.zip.display());
                    record_backup(cx);
                    if let Some(file) = written.unreadable {
                        auto_backup_unreadable(&file, window, cx);
                    }
                }
                Ok(None) => {}
                Err(e) => auto_backup_failed(e, window, cx),
            }
            backed_up
        })
    })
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
            _ = cx.update(|window, cx| import_song_files(paths, None, window, cx));
        })
        .detach();
}

/// Adds the songs in `paths` to the library, skipping songs it already has, asks what to do with those it has with other
/// words, and reports in `window`: the import above, and files dropped on the operator window.
pub fn import_song_files(paths: Vec<std::path::PathBuf>, from_inbox: Option<Found>, window: &mut Window, cx: &mut App) {
    let (file, mut handle) = (library(cx).0.file(), window.window_handle());
    // On the app, not the window: Settings may close before the songs are written, and the operator must still hear.
    cx.spawn(async move |cx| {
        // Read and written off this thread, through a connection of its own: the outputs draw on this one.
        let library_file = file.clone();
        let (added, found, failed) = cx
            .background_spawn(async move {
                let (found, failed) = songfile::read_all(&paths);
                let file = file.context("the library isn't a file");
                (file.and_then(|f| Db::open(&f)?.add_songs(&found)), found.len(), failed)
            })
            .await;
        let imported = match added {
            Ok((added, other)) => {
                cx.update(|cx| wrote_songs(vec![], cx));
                let done = Imported { added, duplicates: found - added - other.len(), ..Imported::default() };
                add_other_words(done, other, library_file, &mut handle, cx).await
            }
            Err(e) => Err(e),
        };
        // One that couldn't be read, or whose question was closed without an answer, stays in the inbox.
        let settled = failed.is_empty() && matches!(&imported, Ok((_, true)));
        if let Some(file) = from_inbox.filter(|_| settled) {
            let remembered = cx.update(|cx| crate::inbox::remember(&file, cx));
            _ = handle.update(cx, |_, window, cx| report(remembered, window, cx));
        }
        let notification = match imported {
            Ok((imported, _)) => {
                let summary = songfile::import_summary(imported, &failed);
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

/// Songs were written through another connection, those of `changed` with new words: the operator, which looks whenever
/// the prefs change, reads its songs again.
fn wrote_songs(changed: Vec<i64>, cx: &mut App) {
    let (db, prefs) = library(cx);
    db.wrote_songs();
    cx.default_global::<ChangedSongs>().0.extend(changed);
    prefs.update(cx, |_, cx| cx.notify());
}

/// The second half of an import that has `done` the first: asks in `window` about `other`, the songs here with other
/// words, and does what was answered. `window` becomes the operator's when it has closed since. Also says whether nothing
/// is left to ask: false when the question was closed without an answer.
async fn add_other_words(
    done: Imported,
    other: Vec<OtherWords>,
    library: Option<PathBuf>,
    window: &mut AnyWindowHandle,
    cx: &mut AsyncApp,
) -> anyhow::Result<(Imported, bool)> {
    if other.is_empty() {
        return Ok((done, true));
    }
    if window.update(cx, |_, _, _| ()).is_err()
        && let Some(operator) = cx.update(|cx| cx.try_global::<OperatorWindow>().map(|w| w.0))
    {
        *window = operator;
    }
    let words = match window.update(cx, |_, window, cx| ask_other_words(&other, window, cx)) {
        Ok(answer) => answer.await,
        Err(_) => None,
    };
    let Some(words @ (Words::New | Words::Both)) = words else {
        return Ok((Imported { kept: other.len(), ..done }, words.is_some()));
    };
    let file = library.context("the library isn't a file")?;
    let asked = other.len();
    let (added, changed) = cx.background_spawn(async move { Db::open(&file)?.add_other_words(&other, words) }).await?;
    let (added, changes) = (done.added + added, changed.len());
    // Left over: one that came in some other way while the question was open.
    let duplicates = done.duplicates + asked - (added - done.added) - changes;
    cx.update(|cx| wrote_songs(changed, cx));
    Ok((Imported { added, changed: changes, duplicates, ..done }, true))
}

/// Asks once what to do with `songs`, those of an import that are here with other words. None for Esc and a window that
/// closes: the church's own words stay.
pub fn ask_other_words(songs: &[OtherWords], window: &mut Window, cx: &mut App) -> impl Future<Output = Option<Words>> + use<> {
    let (answer, answered) = futures::channel::oneshot::channel();
    let answer = Rc::new(Cell::new(Some(answer)));
    let heading = match songs.len() {
        1 => t!("1 song is already here with other words"),
        n => t!("%{count} songs are already here with other words", count = n),
    };
    let heading = SharedString::from(heading);
    let titles: Vec<SharedString> = songs.iter().map(|s| s.title.clone().into()).collect();
    let mut about = vec![t!("Use the new words changes only the words and what comes with them. The theme, tags and \
        notes you gave a song stay, and so does what is on the screen now. For 30 days you can put the old words back in \
        Settings → Library → Recently deleted.")];
    let names = |which: fn(&OtherWords) -> bool| {
        let names: Vec<&str> = songs.iter().filter(|s| which(s)).map(|s| s.title.as_str()).collect();
        (!names.is_empty()).then(|| songfile::some_names(&names))
    };
    if let Some(names) = names(|s| s.loses_chords) {
        about.push(t!("The new words have no chords, yours do: %{songs}.", songs = names));
    }
    if let Some(names) = names(|s| s.check_order) {
        about.push(t!("The new words have other sections, so check the section order afterwards: %{songs}.", songs = names));
    }
    if let Some(names) = names(|s| s.check_translation) {
        about.push(t!("The new words have other lines, so check the translation under them afterwards: %{songs}.", songs = names));
    }
    let about: Vec<SharedString> = about.into_iter().map(SharedString::from).collect();
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let reply = |words: Option<Words>| {
            let answer = answer.clone();
            move || _ = answer.take().map(|answer| answer.send(words))
        };
        let button = |id: &'static str, label: Cow<'static, str>, words: Words| {
            let reply = reply(Some(words));
            Button::new(id).label(label).on_click(move |_, window, cx| {
                reply();
                window.close_dialog(cx);
            })
        };
        let (enter, close) = (reply(Some(Words::New)), reply(None));
        let list = v_flex().id("other-words").max_h(px(160.)).overflow_y_scroll().text_sm().gap_1().children(titles.clone());
        dialog
            .title(heading.clone())
            .w(scaled_px(480., cx))
            .overlay_closable(false)
            .close_button(false)
            .child(v_flex().gap_3().child(list).children(about.iter().map(|a| div().text_sm().text_color(muted).child(a.clone()))))
            .footer(
                // The main one first, so that the dialog opens on it.
                h_flex()
                    .flex_row_reverse()
                    .gap_2()
                    .child(button("words-new", t!("Use the new words"), Words::New).primary())
                    .child(button("words-mine", t!("Keep mine"), Words::Mine).outline())
                    .child(button("words-both", t!("Keep both"), Words::Both).outline()),
            )
            // Closed as its buttons do: the kit would give the keyboard to the window, not to a dialog under this one.
            .on_ok(move |_, window, cx| {
                enter();
                window.close_dialog(cx);
                false
            })
            .on_close(move |_, _, _| close())
    });
    async move { answered.await.unwrap_or(None) }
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
            if written.is_ok() {
                // On the app: Settings may have closed meanwhile.
                AsyncApp::update(cx, |cx| record_backup(cx));
            }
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
    let description = match unpacked.media {
        true => description,
        false => format!("{description} {}", t!("This backup has no background or media files, so the ones you have now stay in place.")),
    };
    // Restarting doesn't ask about these (`Operator::ask_quit`): said here.
    let description =
        format!("{description} {}", t!("The output closes while it restarts, and unsaved edits to a song or slide are lost."));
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

#[cfg(test)]
mod tests {
    use super::{AutoBackup, KEEP_DEFAULT};
    use crate::db::Db;
    use std::path::PathBuf;

    #[test]
    fn automatic_backups_are_on_until_turned_off() -> anyhow::Result<()> {
        let db = Db::open_in_memory()?;
        let load = || AutoBackup::load(&db);
        assert!(load().on && load().dir.is_none() && load().keep == KEEP_DEFAULT, "never chose");
        db.set_setting("auto_backup", "off")?;
        assert!(!load().on, "turned off stays off");
        db.set_setting("auto_backup_dir", "/Volumes/Backups")?;
        assert!(!load().on && load().dir.is_some());
        db.set_setting("auto_backup", "on")?;
        assert!(load().on && load().dir == Some(PathBuf::from("/Volumes/Backups")));
        Ok(())
    }
}
