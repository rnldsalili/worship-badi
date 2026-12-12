//! The Library page: songs in and out as files, and the whole library backed up and restored.
use super::{group, library, report, setting_row};
use crate::{backup, songfile};
use anyhow::anyhow;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

pub(super) fn render(cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let section = |title: &'static str, group: Div| {
        v_flex().gap_2().child(div().px_1().text_xs().font_semibold().text_color(muted).child(title)).child(group)
    };
    let button = |id: &'static str, label: &'static str, action: fn(&mut Window, &mut App)| {
        Button::new(id).label(label).small().outline().on_click(move |_, window, cx| action(window, cx))
    };
    v_flex()
        .id("library")
        .size_full()
        .overflow_y_scroll()
        .p_6()
        .gap_5()
        .child(div().text_xl().font_semibold().child("Library"))
        .child(section(
            "Songs",
            group(
                [
                    setting_row(
                        "Import songs",
                        "Text, CCLI SongSelect, OpenLyrics, ChordPro or OpenSong files. Songs already here are skipped.",
                        button("import-songs", "Import…", import_songs),
                        cx,
                    )
                    .into_any_element(),
                    setting_row(
                        "Export songs",
                        "Every song as an OpenLyrics file in a folder you choose, for other software or safekeeping.",
                        button("export-songs", "Export…", export_songs),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
        ))
        .child(section(
            "Backup",
            group(
                [
                    setting_row(
                        "Back up library",
                        "Songs, Bibles, themes, settings and backgrounds in one .zip file.",
                        button("back-up", "Back up…", back_up),
                        cx,
                    )
                    .into_any_element(),
                    setting_row(
                        "Restore from backup",
                        "Replaces this library with a backup and restarts. The current library is kept beside it.",
                        button("restore", "Restore…", restore),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
        ))
        .into_any_element()
}

fn songs(n: impl Into<i64>) -> String {
    match n.into() {
        1 => "1 song".into(),
        n => format!("{n} songs"),
    }
}

/// Asks for song files and adds them to the library, skipping songs it already has. Works from
/// any window; the operator's song list follows the change.
pub fn import_songs(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Import".into()),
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
    window
        .spawn(cx, async move |cx| {
            let (found, failed) = cx.background_spawn(async move { songfile::read_all(&paths) }).await;
            _ = cx.update(|window, cx| {
                let (db, prefs) = library(cx);
                let Some(added) = report(db.add_songs(&found), window, cx) else { return };
                // The operator reloads its song list whenever the prefs change.
                prefs.update(cx, |_, cx| cx.notify());
                let summary = songfile::import_summary(added, found.len() - added, &failed);
                let notification = if failed.is_empty() { Notification::success(summary) } else { Notification::warning(summary) };
                window.push_notification(notification, cx);
            });
        })
        .detach();
}

fn export_songs(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Export".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            let Ok(Some(all)) = cx.update(|window, cx| report(library(cx).0.search_songs(""), window, cx)) else { return };
            let written = cx.background_spawn(async move { songfile::export_all(&all, &dir).map(|n| (n, dir)) }).await;
            _ = cx.update(|window, cx| {
                if let Some((n, dir)) = report(written, window, cx) {
                    let message = format!("Exported {} to {}", songs(n as i64), dir.display());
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
            // The database copy needs the connection, which lives on this thread; zipping doesn't.
            let snapshot = cx.update(|window, cx| report(backup::Snapshot::take(&library(cx).0), window, cx));
            let Ok(Some(snapshot)) = snapshot else { return };
            let written = cx.background_spawn(async move { snapshot.write_zip(&zip).map(|()| zip) }).await;
            _ = cx.update(|window, cx| {
                if let Some(zip) = report(written, window, cx) {
                    window.push_notification(Notification::success(format!("Backed up to {}", zip.display())), cx);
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
        prompt: Some("Restore".into()),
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
    let description = format!(
        "This replaces your current library with the backup ({}). Your current library is kept in a \
         \"before-restore\" folder in {}. Worship Badi restarts to finish.",
        songs(unpacked.songs),
        dir.display()
    );
    // Taken by Restore; dropping it otherwise deletes the unpacked copy.
    let unpacked = Rc::new(Cell::new(Some(unpacked)));
    window.open_alert_dialog(cx, move |alert, _, _| {
        let (on_ok, on_close) = (unpacked.clone(), unpacked.clone());
        alert
            .confirm()
            .title("Restore this backup?")
            .description(description.clone())
            .ok_text("Restore and restart")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                if let Some(unpacked) = on_ok.take()
                    && report(unpacked.stage(), window, cx).is_some()
                {
                    relaunch(window, cx);
                }
                true
            })
            .on_close(move |_, _, _| drop(on_close.take()))
    });
}

/// Quits, and starts the app again once this process has gone. Unlike `cx.restart()`, which
/// relaunches through `open`, this keeps `WORSHIP_BADI_DB` and needs no app bundle.
fn relaunch(window: &mut Window, cx: &mut App) {
    use std::os::unix::process::CommandExt as _;
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; exec "$1""#)
            .arg(std::process::id().to_string())
            .arg(exe)
            .process_group(0)
            .spawn()
    });
    match started {
        Ok(_) => cx.quit(),
        Err(e) => {
            report::<()>(Err(anyhow!("can't restart: {e}. Quit and reopen Worship Badi to finish the restore.")), window, cx);
        }
    }
}
