//! The QA channel: a test driver (an AI agent, a script) runs the real app through two files, the same
//! way on every system. On only when `WORSHIP_BADI_QA` names an existing folder; unset, the app never
//! starts a timer or touches a file for it. Use a scratch library with it (`WORSHIP_BADI_DB`).
//! With it on, the app does not bring itself to the front at launch (`main`), so a suite can run while someone
//! works on the same machine, unless `WORSHIP_BADI_QA_FRONT` is set (to anything). Commands, keys and the state
//! work either way; but macOS stops drawing a window another app's window covers (output and stage windows
//! went on drawing when tried), so a screenshot of the operator window needs the app in front. Whether a new
//! window takes the keyboard anyway is the desktop's choice. macOS: seen not to. Windows: it does when the window
//! asks, so while `behind()` the operator, Settings and startup-error windows open with `focus: false`, as outputs
//! and the stage always do, and Settings is not activated when asked for again; they open on top of the user's
//! windows without the keyboard.
//! With it on, the app also starts no automatic backups (`main`): a driven library may be a copy of a real one,
//! still naming its owner's backup folder. `auto_backup` runs one check on demand.
//!
//! # Commands in: `<folder>/commands.txt`
//!
//! The driver creates the file and only ever appends to it, never rewrites or shortens it. Each line
//! ending in `\n` (or `\r\n`) is one command, in UTF-8. The app looks every 30 ms and runs at most one
//! line per look, in order, starting from the top of the file (lines written before the launch run
//! too). A line still missing its `\n` is left until it has one.
//!
//! | Line | Does |
//! |---|---|
//! | `next`, `black`, `song/Amazing Grace`, `bible/jn 3:16`, `item/2`… | Every `worshipbadi://` command, spelled as the URL after `worshipbadi://` and read by the same parser (`command_url`), so `%`, `?` and `#` in a title must be percent-encoded |
//! | `quit` | Quits the app (exit code 0) at once; `action/app::Quit` asks first, as ⌘Q does, while an output is open or an edit isn't saved |
//! | `key/<keystrokes>` | Presses keys in the key window: `key/secondary-k`, `key/escape`, `key/shift-escape`, `key/cmd-,`. GPUI's spelling; `secondary-` is ⌘ on macOS and Ctrl elsewhere; several separated by spaces are pressed in turn |
//! | `hold/<keystroke>` | As `key/`, but the key stays down: another `hold/` of it is the key repeating (as X11 sends it, not marked as a repeat), and `key/` lets it go |
//! | `type/<text>` | Types the rest of the line into the key window, one key per character, as a keyboard would: into the field that has the focus, or as the slide keys (`c`, `.`, `l`…) when none has |
//! | `click/<left or right>/<x>/<y>` | Moves the pointer there in the key window, in points from its top left corner, and presses that button once. The computer's own pointer stays where it is |
//! | `double_click/<x>/<y>` | Two left clicks there, the second counted as the second of a double click, as Windows sends them over a title bar |
//! | `scroll/<x>/<y>/<points>` | Turns the wheel there: what is under the pointer moves that far down its content, or up for a negative number |
//! | `second_click/<x>/<y>` | The second click alone, for one that comes a moment after a `click/` there |
//! | `mouse_down/<x>/<y>`, `mouse_up/<x>/<y>` | The two halves of a left click, for what happens between them |
//! | `move/<x>/<y>` | Moves the pointer there, with the left button held after a `mouse_down/`: a hover, or a step of a drag |
//! | `draw` | Draws the key window now, for its time (`draws_ms`): what a covered one would show at its next frame |
//! | `repeat/<key>/<times>/<ms>` | Presses a key again and again, one press each so many ms, as a held key does; the line is taken at once, the presses go on |
//! | `action/<name>` | Dispatches a GPUI action by its full name to the key window's focus: `action/operator::ToggleOutput`, `action/settings::ShowSettings` |
//! | `import/<absolute path>` | Imports the file or folder as if dropped on the operator window (songs, Bibles, service packages, media): `import//home/me/Song.txt`, `import/C:\Songs\Song.txt` |
//! | `edit/<n>` | Opens the editor of the open service's item n (as `item/<n>` counts), as *Edit* in its row's menu does |
//! | `inbox/<file name>` | *Import* for that file in the toolbar's Inbox menu |
//! | `replace/<row>` | *Replace with…* in the row menu of the open service's row of that number, headers counted: opens ⌘K for the pick |
//! | `lines/<n>/<lines>` | *Lines per slide* in the options of the open service's item n, a song (0: no limit) |
//! | `header/<add or restart>` | *Add to service* or a countdown's *Restart* in the slide header |
//! | `service/<name>` | Opens the service of that name, as the services menu does |
//! | `second_bible/<name>` | Picks that Bible as the second translation, as the Bible tab's menu does (nothing after the `/`: none) |
//! | `window/<operator, settings, output or stage>` | Makes that window the key window (`output`: the first open one). It is not brought to the front. The operator window at launch, and again once the chosen window closes |
//! | `resize/<width>/<height>` | Makes the key window's content that many points large, no smaller than its user could (the operator window: 980×600) |
//! | `quiet/<ms>` | The channel sleeps that long after this line's state is written: no look at `commands.txt`, no state written, so a measurement of the idle app does not measure the channel's own 30 ms look. At most 600000 |
//! | `hear/<text>` | What the speech recognizer has heard so far, as a partial result brings it: the whole text of the running request each time, not only its new words. It goes to the Sermon Listener's detection (`heard`) without a microphone, whether listening is on or not |
//! | `deck_converter/<none, ok, fail, slow, powerpoint or real>` | The programs that make slides of a presentation, as the app finds and runs them from now on: none (so it is at launch), LibreOffice that writes a PDF of blank pages, one that fails, one that goes on until this is changed or the file is cancelled, PowerPoint alone, or this computer's own |
//! | `replace_file/<name>/<absolute path>` | *Replace file…* in the Media tab's row menu, for the PDF of exactly that name, with that file picked |
//! | `slow_search/<ms>` | From now on a song search, or for the closest verses, running off the main thread, lands its answer no sooner than that after it starts (0: off), so a step can act while one is still running. At most 60000 |
//! | `reduce_motion/<on or off>` | The system's *Reduce motion* setting, as the app sees it from now on |
//! | `solid/<on or off>` | The system's setting for more contrast or less see-through, as the app sees it from now on: solid panels |
//! | `delete_song/<title>` | A song row's *Delete…* for the listed song of exactly that title: opens the question, which `key/tab` and `key/enter` answer |
//! | `video_times/<name>` | *Start and end…* in the Media tab's row menu, for the video of exactly that name: opens the dialog, whose first field has the focus |
//! | `restore_song/<title>` | *Restore* in Settings → Library → Recently deleted, or *Undo* on a deletion's notice, for the song of that title deleted last |
//! | `theme_background/<colour, image, own, picture or file>` | In the theme editor's Background tab: *Colour*, *Image* (which only shows the pictures), the user's own picture shown there, an included picture (`theme_background/dusk`), or *Add…* with this file (`theme_background//home/me/Hills.jpg`) |
//! | `theme_long_lines/<one_row, automatic or big>` | That choice of *Long lines* in the theme editor's Text tab |
//! | `song_themes/<theme>` | Gives every listed song the theme of that name (nothing after the `/`: the default song theme), as *Use for songs…* in Settings → Themes does |
//! | `stage_menu/<layout, text, next, language or transpose>/<value>` | That choice in the Stage menu, by its settings value: `stage_menu/layout/chords`, `stage_menu/text/large`, `stage_menu/next/first`, `stage_menu/language/second`; *Transpose for the band* by its semitones, -11 to 11: `stage_menu/transpose/-2` |
//! | `usage/<from>/<to>/<all or services>/<absolute path>` | *Export…* in the song usage report's dialog, with these days (yyyy-mm-dd) and *Only days with a service dated that day* off or on, saved to that file: `usage/2026-01-01/2026-12-31/all//home/me/usage.csv` |
//! | `print/<run, lyrics, song, index or guide>/<absolute path>` | Writes that choice of the Print dialog to the file as a PDF, with the page setup as last used (the `print_*` settings) |
//! | `add_passages` | *Add to service* in the notice that names the passages of the sermon notes just saved; does nothing without one |
//! | `check_service` | *Check service…* in the services menu: the state's `check` says what it found |
//! | `intel_notice/<launch or ok>` | What a launch does when the Intel version runs on a Mac with Apple silicon: the notice, if it is time for it; or *OK* on it |
//! | `general/<appearance, backdrop, tone, blur, text_size, language, add or remove>/<value>` | That row of Settings → General, by its settings value: `general/appearance/light`, `general/backdrop/dusk`, `general/tone/muted`, `general/blur/40`; *Add picture…* with this file: `general/add//home/me/Hills.jpg`; the remove button of the own picture of that name: `general/remove/Hills`. Bad while Settings isn't open or never showed General |
//! | `restore/<absolute path>` | *Restore…* in Settings → Library, or *Restore from backup…* on the screen of a library that doesn't open, with that file picked: checks it, then asks in the key window. After *Restore and restart* the app empties `commands.txt` and the next process counts from 0 (`pid` tells) |
//! | `auto_backup` | The check the app otherwise makes after 10 s and then hourly: an automatic backup if one is due, then the notice about the folder if it is time for it. Bad when the library names a backup folder. The settings `last_backup` and `backup_offer` say what it did |
//!
//! On the screen of a library that doesn't open only `restore/`, keys, the pointer, `resize/`, `draw`, `quiet/` and `quit`
//! work, in that window, and of the state only `seq`, `bad`, `pid`, `dialog`, `windows` and `startup_restore` mean anything.
//!
//! `quit`, `add_passages`, `check_service`, `auto_backup` and the commands with a `/` in this table exist only here: a `worshipbadi://` link can't
//! reach them, since any web page can open one. An empty line does nothing. A line that is none of
//! these, a keystroke or action name GPUI doesn't know, a path that isn't there and a window that isn't
//! open are counted in `bad` and do nothing else. A command that is understood but finds nothing (no
//! such song) is not bad: the app shows its warning, as it does for a link.
//!
//! # State out: `<folder>/state.json`
//!
//! One flat JSON object, written whole (to `state.json.tmp`, then renamed over) whenever it changed,
//! checked every 30 ms. It first appears after the operator window's first frame, so the file appearing
//! is "the app is ready"; a `state.json` left by an earlier run is removed at launch, and `pid` tells
//! the runs apart. If the rename fails (a reader holding the file open on Windows) the app tries again
//! at the next look.
//!
//! **The seq rule:** `seq` counts the lines taken from `commands.txt`, good, bad and empty. After
//! appending its nth line the driver waits for `seq >= n`: the state carrying that `seq` already shows
//! everything the command did before it returned (the live slide, the cue, Black, the tab). What a
//! command only starts shows later: a window opening (`outputs_open`, `stage_open`, `settings_open`),
//! an import (`songs`), a fade's frames. Wait for the field itself.
//!
//! After a `key/`, `hold/`, `type/`, `action/` or `video_times/` line the app draws the key window before it counts the line: keys go to
//! what the frame drawn last holds, and a covered window gets no frames of its own, so without this the first
//! key of the next line would miss the dialog this line opened.
//!
//! | Field | Is |
//! |---|---|
//! | `seq`, `bad`, `last_bad` | Lines taken; how many were bad; the last bad line, or null |
//! | `pid`, `startup_ms` | The process; milliseconds from the top of `main` to the operator window's first frame request (the window is built and drawn once, about to be shown) |
//! | `first_frame_ms` | Milliseconds from the top of `main` to the app's first turn after that frame request, which presented the window's first frame (GPUI draws and presents in one turn; when the screen shows it is the system's) |
//! | `key_window` | Where `key/`, `type/` and `action/` go: `operator`, `settings`, `output` or `stage` |
//! | `tab` | `songs`, `bible`, `service`, `listen` or `media` |
//! | `item_title`, `item`, `slides` | The item in the slide list: its title, its number in the service as `item/<n>` counts (null when it came from Songs, Bible or Media), how many slides it has |
//! | `small_slides` | How many of those have the small-text warning, in the list or the grid |
//! | `editor` | The editor open in place of the slide list: `song`, `item` (a custom slide, a countdown or a song's options), or null |
//! | `cue_ix`, `live_ix` | The slide `next` shows first, and the slide on the output, counted from 0; null for none |
//! | `live_row_shown` | Whether the live slide's row is in view in the slide list as drawn last; null with nothing live or before the list drew (the grid view, another window in front) |
//! | `slide_frame` | The slide the frame in the list or grid is on, counted from 0, with a fraction while it moves; null with no frame |
//! | `slides_moving` | Whether the slide list or grid is still on its way to its place, as drawn last |
//! | `live_slide_tag`, `live_item_tag` | What the live slide's row and its service item's row say of it: `LIVE` while the audience sees it, else why not (`HIDDEN`, `BLACK`, `LOGO`, `COVERED`, `CLEARED`, `PRACTICE`); null for no live slide or item |
//! | `rows_focus` | `service` or `slides` while Tab has given that list the keys |
//! | `live_item`, `live_item_title` | The service item whose slide went to the output last: its number and row label, or null |
//! | `note`, `next_note` | The notes the operator sees: the loaded item's, under the slide header, and the following item's, beside NEXT; or null |
//! | `service_id` | The open service's id in the library, another one once an imported package has opened; null for none |
//! | `service_items`, `songs`, `bibles` | Numbered items in the open service; songs listed in the Songs tab (under its search); Bibles in the library (an import adds one when it has finished) |
//! | `songs_close` | Nothing matched the search: the songs listed are its *Closest matches* |
//! | `bible`, `bible_copyright` | The Bible tab's translation and the licence line its menu shows; empty for none |
//! | `verse_hits`, `verse_hits_for` | How many verses the Bible tab lists; the words they were found by when no verse has the ones typed (*Closest matches for*), else null |
//! | `bible_hint` | The line under the Bible tab's search box: what Enter does with what is typed |
//! | `bible_suggestion` | The passage the Bible tab offers for a misspelled book name (*Did you mean*), as its row names it; null for none |
//! | `palette_guess`, `palette_again` | The first passage ⌘K guessed for a misspelled book or words; whether an Enter came too soon, so *Press Enter again* shows. Both null for no guess |
//! | `service_top` | The service list's row at the top of its view (headers count), as drawn last |
//! | `text`, `second_text`, `caption`, `footer` | The live slide: its lines, its second-language lines (null when it has none), the reference under it, the copyright line |
//! | `black`, `cleared`, `logo`, `quick_text`, `test_pattern`, `locked` | Black, text cleared (Esc), the logo screen, a quick text, the test pattern, the output lock |
//! | `practice` | Practice mode is on |
//! | `dialog` | A dialog or question is open in the operator window |
//! | `startup_restore` | Null once the library is open. On the screen that says it can't be: whether a restore is offered |
//! | `intel_notice` | The notice that this is the Intel version is up |
//! | `theme_id`, `theme_name`, `theme_picture`, `media` | The live slide's theme, and its background picture's file name, or null; the live media file's path, or null |
//! | `media_page` | The page of the PDF on the output, from 1, or null |
//! | `text_size` | The size an output last drew a live slide's text at, % of the output's height to a tenth; null until one did. Cleared text leaves it |
//! | `rem_sizes` | What 1 rem is in the operator window, Settings, the first output and the stage, in points: 16, but in the first two 14 or 20 with Settings' *Text size* at *Small* or *Large*; null for a window that isn't open |
//! | `song_row_height` | The height the first row of the song list was laid out at last, in points; null before it was, or when it is scrolled off |
//! | `background_at` | The second the video behind the slides is at, to a tenth; null with none, or none open |
//! | `video_volume` | The live video's volume, 0 to 1, or null with no video on screen |
//! | `video_heard` | The live video's player isn't muted, by the speaker button, Black or having no output |
//! | `video_speaker` | What the volume bar under LIVE shows, 0 to 1 (0: the speaker is crossed out), or null without one |
//! | `video_at`, `video_playing` | The second the live video is at, to a tenth, and whether it plays now; null and false with none, or none loaded |
//! | `video_slider` | The video's position slider as drawn last, for `click`: its left end, the height of its middle, its width; null without one |
//! | `video_volume_slider` | The same of its volume bar |
//! | `media_details` | What each row of the Media tab says under its file's name, in the bin's order, whatever is searched for: `Video · 0:12–1:05 of 3:20` |
//! | `media_times` | The line under LIVE: the live video's time left, the slide show's next slide, the audio's time left; empty with none |
//! | `adding`, `adding_waiting` | What the foot of the library panel says of the presentation being added, or null; how many files wait behind it |
//! | `audio`, `audio_playing`, `audio_at`, `audio_volume` | The background audio's name, whether it plays now, the second it is at and its volume; null, false, 0 and null with none |
//! | `audio_slider` | The middle of the audio's position slider as drawn last, for `click`: `[x, y]`; null with no audio |
//! | `message`, `overlay`, `hide_background`, `captions` | The audience message's text or null; corner overlay on; Clear background on; live captions on |
//! | `status` | What the right panel says of the output, in the language showing: `On the screen`, `Black`, `Output hidden`…, with ` · no background` while *Clear background* shows |
//! | `title_bar_over`, `right_panel_over` | How many points the title bar's controls, or the right panel's contents, are larger than their place, as drawn last: 0 when all of it shows |
//! | `slide_header_words` | The buttons over the slides were drawn last with their words, not as icons alone |
//! | `library_over` | How many points one part of a row in the library panel (or of a question it opened) lies over the next, or past the row's end, at most since the panel drew last |
//! | `typing_lines` | How many lines of an editor's text field show, as it was drawn last with the focus: 0 when the caret's own doesn't |
//! | `editor_scrolled` | How many points down that editor was scrolled then |
//! | `window_background`, `window_tone`, `window_blur`, `window_pictures` | What Settings → General has for the app's own windows, by its settings values (an own picture is `own:<id>`), and the names of the own pictures |
//! | `window_dark`, `window_wash`, `window_settled` | What those windows are drawn with now: dark or light, how much of the picture the wash covers (0 to 1), and whether it is what was chosen, not one before it |
//! | `font_widths` | How wide a line is in the interface's font at the weights 400, 500, 600, 700 and 800, in points: the last four differ when each is drawn in its own |
//! | `inbox` | The files the Inbox menu offers, by name, newest first: without those about to be imported by themselves |
//! | `heard` | The Listen tab's queue, newest first: each entry's reference as the tab shows it, with ` (quoted)` after one found by its words alone |
//! | `settings_page`, `settings_names_over` | The page Settings shows (`general`, `outputs`, `listener`, `library`, `remote` or `themes`), null while it is closed, and how many points the longest name in its list of pages is cut off |
//! | `settings_tab`, `settings_track`, `settings_label_over`, `settings_card_over` | The tab of the theme editor (0 to 4) while Settings shows one, else null; of the page as Settings drew it last, in points: the width of its shortest slider's track (null without a slider), how much of a row's name is under its control, and how far something is past the edge of its card |
//! | `theme_pictures`, `theme_picture_chosen` | The pictures the theme editor's Background tab offers (included ones by key, then the user's own by file name) and the one that is chosen, or null |
//! | `settings_theme_live` | The theme editor, as drawn last, says that its theme is on the screen now |
//! | `settings_dialog` | A dialog or question is open in the Settings window |
//! | `press_left` | The app left the last mouse press to the system. Over a title bar or a dialog's backdrop, Windows then moves the window, or zooms it for the second press of a double click |
//! | `outputs`, `outputs_open`, `stage_open`, `settings_open` | Outputs in Settings → Outputs; output windows open now; whether the stage display and Settings windows are open |
//! | `windows` | How many windows the app has open, of any kind |
//! | `remote_url`, `remote_screens`, `remote_phones`, `remote_readers` | The local-network server as this computer reaches it (`http://127.0.0.1:<port>`; a driven app takes any free port and listens on this computer only), or null while it is off or couldn't start; event streams open on it: the stage's and the video stream page's (screens), signed-in phones' and people's phones' |
//! | `sermon_timer`, `service_timer`, `stage_message` | The stage display's timers, each `running`, `paused` or null (never started, or reset), and its message or null |
//! | `output_themes` | The theme each open output window draws in, by name, in the order of Settings → Outputs |
//! | `output_texts` | The slide text each of those draws, its look applied (lines joined to the look's most; empty when it hides text), second-language lines included; where a long line wraps is not in it |
//! | `stage_song` | The slide the open stage display lights in *Whole song*, its chords in brackets with *Whole song, chords*; null while it shows something else. A closed one leaves it |
//! | `check` | The lines of the last *Check service…*, the room's first; null until one was opened |
//! | `output_renders` | Experimental: times an output window drew, all outputs together |
//! | `transition_frames`, `transition_ms`, `transition_max_gap_ms`, `transition_gaps_ms` | Experimental: the latest run of output draws with a fade or move under way (one more draw ends it): draws, first to last, the longest wait between two, and every wait. With several outputs their draws are mixed; GPUI draws an inactive app's windows less often |
//! | `renders` | Experimental: times each view rendered since launch, by name: `operator` (the window's root), its panes `toolbar`, `library`, `center`, `slides`, `preview`, `timers` and `palette`, `stage` (the stage display) and `stage_slides` (its words), and `remote_feed` (the local-network feed's refresh, run or not) |
//! | `key_operator_ms`, `key_render_ms`, `key_present_ms` | Experimental: from the latest line taken from `commands.txt` (a `key/right` stands in for a key press) to, in turn: the end of the operator window's draw (from its root's render, when it drew before the output); the first output view render after it; and the app's first turn after that output frame, which presented it. Null until each happens |
//! | `line_ms`, `draws_ms` | Experimental: how long the latest line took from its handler to the end of the key window's draw, and each draw the channel made in it (layout to the finished scene, without the graphics card's part). Only lines that draw: keys, the pointer, `resize/` and `draw` |
//! | `key_glide_ms` | From the latest line to the draw that ended the slide list's motion after it. Null until then, and without one |
//! | `glides`, `glide_frames`, `glide_ms`, `glide_max_gap_ms` | How often the list or grid started to move since launch (with *Reduce motion* it only fades: never); the last motion's or fade's draws, its length, and its longest wait between two draws |
//! | `live_drawn` | Each draw of the list or grid since the latest line, the first 300: the live slide's index, how many slides the frame was from it, and whether its row was in view, all but 4 points |
use crate::command_url::{UrlCommand, parse_command_url};
use crate::db::UsageSpan;
use crate::operator::Operator;
use crate::platform::DeckConverter;
use crate::restore::Restore;
use crate::theme::LongLines;
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use std::io::{BufRead as _, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(30);

pub struct Qa {
    dir: PathBuf,
    started: Instant,
    pub front: bool,
}

/// Call first in `main`: `startup_ms` counts from here.
pub fn from_env() -> Option<Qa> {
    let dir = PathBuf::from(std::env::var_os("WORSHIP_BADI_QA")?);
    if !dir.is_dir() {
        eprintln!("WORSHIP_BADI_QA is not a folder, so the QA channel is off: {}", dir.display());
        return None;
    }
    let front = std::env::var_os("WORSHIP_BADI_QA_FRONT").is_some();
    BEHIND.store(!front, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    Some(Qa { dir, started: Instant::now(), front })
}

static BEHIND: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);

/// The channel is on: the local-network server then takes any free port on this computer only (`remote::ports`).
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The channel is on and the app stays behind its user's windows: nothing of the app may ask for the keyboard.
pub fn behind() -> bool {
    BEHIND.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FakeConverter {
    None,
    Ok,
    Fail,
    Slow,
    PowerPoint,
    Real,
}

static CONVERTER: Mutex<FakeConverter> = Mutex::new(FakeConverter::None);

fn converter() -> Option<FakeConverter> {
    Some(*CONVERTER.lock().unwrap()).filter(|fake| on() && *fake != FakeConverter::Real)
}

/// In place of this computer's programs, so a driven app never starts its user's PowerPoint.
pub fn deck_converters() -> Option<Vec<DeckConverter>> {
    Some(match converter()? {
        FakeConverter::None => vec![],
        FakeConverter::PowerPoint => vec![DeckConverter::PowerPoint],
        _ => vec![DeckConverter::LibreOffice],
    })
}

pub fn convert_deck(deck: &Path, pdf: &Path, cancel: &AtomicBool) -> Option<anyhow::Result<()>> {
    let mut fake = converter()?;
    while fake == FakeConverter::Slow && !cancel.load(Ordering::Relaxed) {
        std::thread::sleep(TICK);
        fake = converter()?;
    }
    Some(match fake {
        FakeConverter::Ok | FakeConverter::PowerPoint => blank_pdf(deck, pdf),
        _ => Err(anyhow::anyhow!("the fake converter was told to fail")),
    })
}

/// As many pages as slides show, or two when they aren't counted.
fn blank_pdf(deck: &Path, pdf: &Path) -> anyhow::Result<()> {
    let zip = zip::ZipArchive::new(std::fs::File::open(deck)?).ok();
    let pages = zip.and_then(|mut zip| crate::songimport::office::count_slides(&mut zip).ok()).map_or(2, |(visible, _)| visible);
    let kids: String = (0..pages).map(|n| format!("{} 0 R ", n + 3)).collect();
    let mut objects = vec!["<</Type/Catalog/Pages 2 0 R>>".to_string(), format!("<</Type/Pages/Kids[{kids}]/Count {pages}>>")];
    objects.extend((0..pages).map(|_| "<</Type/Page/Parent 2 0 R/MediaBox[0 0 960 540]/Resources<<>>>>".to_string()));
    let (mut out, mut table) = ("%PDF-1.4\n".to_string(), String::new());
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let (size, at) = (objects.len() + 1, out.len());
    out += &format!("xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
    Ok(std::fs::write(pdf, out)?)
}

/// The next process reads the commands from the top.
pub fn relaunching() {
    if let Some(dir) = std::env::var_os("WORSHIP_BADI_QA").filter(|_| on()) {
        _ = std::fs::write(PathBuf::from(dir).join("commands.txt"), "");
    }
}

impl Qa {
    /// Starts reading commands and writing state at the operator window's first frame. Call while the
    /// window is built, before it has drawn.
    pub fn start(self, operator: &Entity<Operator>, window: &Window) {
        // Weak: closing the operator window must release it, and its release quits the app.
        self.listen(operator.downgrade(), None, window);
    }

    /// For the screen that says why the library didn't open. `restore`: what it offers.
    pub fn start_without_library(self, restore: Option<Restore>, window: &Window) {
        self.listen(WeakEntity::new_invalid(), Some(restore), window);
    }

    fn listen(self, operator: WeakEntity<Operator>, startup: Option<Option<Restore>>, window: &Window) {
        _ = std::fs::remove_file(self.dir.join("state.json"));
        window.on_next_frame(move |window, cx| {
            PROBE.set(Some(Probe::default()));
            let os = cx.platform_info().os;
            let mut channel = Channel {
                commands: Reader { path: self.dir.join("commands.txt"), offset: 0 },
                dir: self.dir,
                operator,
                startup,
                window: window.window_handle(),
                target: Target::Operator,
                written: String::new(),
                counts: State {
                    pid: std::process::id(),
                    startup_ms: self.started.elapsed().as_millis() as u64,
                    ..State::default()
                },
                quiet: None,
                held: false,
            };
            cx.spawn(async move |cx| {
                // The first turn after the frame request that presented the window's first frame.
                channel.counts.first_frame_ms = self.started.elapsed().as_millis() as u64;
                // Until the operator is gone: the app is quitting.
                loop {
                    if let Some(line) = channel.commands.next_line() {
                        PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| {
                            p.press = Press::at(Instant::now());
                            p.live_drawn.clear();
                        }));
                        channel.counts.draws_ms.clear();
                        let from = Instant::now();
                        let done = match std::str::from_utf8(&line).ok().map(|text| (text, parse(text, os))) {
                            Some((text, _)) if text.trim().is_empty() => true,
                            Some((_, Some(command))) => {
                                let keys = matches!(command, Command::Keys(_) | Command::Hold(_) | Command::Action(_) | Command::DeleteSong(_) | Command::VideoTimes(_) | Command::Edit(_) | Command::Replace(_));
                                let done = channel.run(command, cx);
                                // The next key goes to what the last frame shows.
                                if keys {
                                    channel.draw(cx);
                                }
                                done
                            }
                            _ => false,
                        };
                        channel.counts.line_ms = (!channel.counts.draws_ms.is_empty()).then(|| hundredths(from.elapsed()));
                        if !done {
                            channel.counts.bad += 1;
                            channel.counts.last_bad = Some(String::from_utf8_lossy(&line).into_owned());
                        }
                        channel.counts.seq += 1;
                    }
                    // A new turn of the app: what the command set off (observers, a dispatched action) has run.
                    if !cx.update(|cx| channel.write_state(cx)) {
                        break;
                    }
                    cx.background_executor().timer(channel.quiet.take().unwrap_or(TICK)).await;
                }
            })
            .detach();
        });
    }
}

struct Reader {
    path: PathBuf,
    /// Bytes taken so far: whole lines only.
    offset: u64,
}

impl Reader {
    fn next_line(&mut self) -> Option<Vec<u8>> {
        let mut file = std::fs::File::open(&self.path).ok()?;
        file.seek(std::io::SeekFrom::Start(self.offset)).ok()?;
        let mut line = Vec::new();
        std::io::BufReader::new(file).read_until(b'\n', &mut line).ok()?;
        if line.pop() != Some(b'\n') {
            return None;
        }
        self.offset += line.len() as u64 + 1;
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Some(line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Operator,
    Settings,
    Output,
    Stage,
}

#[derive(Debug, PartialEq)]
enum Command {
    Url(UrlCommand),
    Quit,
    Keys(Vec<Keystroke>),
    Hold(Keystroke),
    Click(MouseButton, Point<Pixels>),
    /// Only its second click, else both.
    DoubleClick(bool, Point<Pixels>),
    Scroll(Point<Pixels>, Pixels),
    /// The left button goes down there, else up.
    Mouse(bool, Point<Pixels>),
    Move(Point<Pixels>),
    Draw,
    /// So many times, one each so long.
    Repeat(Keystroke, u32, Duration),
    Action(String),
    Import(PathBuf),
    /// The number of a service item.
    Edit(usize),
    Inbox(String),
    Replace(usize),
    Lines(usize, u32),
    /// Restart, else Add to service.
    Header(bool),
    Window(Target),
    Resize(Size<Pixels>),
    Quiet(Duration),
    Hear(String),
    DeckConverter(FakeConverter),
    ReplaceFile(String, PathBuf),
    SlowSearch(Duration),
    ReduceMotion(bool),
    Solid(bool),
    Service(String),
    SecondBible(String),
    DeleteSong(String),
    RestoreSong(String),
    VideoTimes(String),
    SongThemes(String),
    ThemeBackground(String),
    ThemeLongLines(LongLines),
    /// *Layout* or *Language*, and its settings value.
    StageMenu(String, String),
    Usage(UsageSpan, PathBuf),
    /// What, as an index into the Print dialog's choices, and the file.
    Print(usize, PathBuf),
    AddPassages,
    CheckService,
    AutoBackup,
    Restore(PathBuf),
    General(String, String),
    /// Its button, else what a launch does.
    IntelNotice(bool),
}

/// `os` says what `secondary-` is. The names here are tried first and never reach the URL parser, so no link can
/// spell them.
fn parse(line: &str, os: OperatingSystem) -> Option<Command> {
    let (name, arg) = line.split_once('/').unwrap_or((line, ""));
    let absolute = |arg: &str| Some(PathBuf::from(arg.trim())).filter(|path| path.is_absolute());
    let given = |arg: &str| (!arg.is_empty()).then(|| arg.to_string());
    Some(match name.to_ascii_lowercase().as_str() {
        "quit" if line.trim().eq_ignore_ascii_case("quit") => Command::Quit,
        "auto_backup" if line.trim().eq_ignore_ascii_case("auto_backup") => Command::AutoBackup,
        "add_passages" if line.trim().eq_ignore_ascii_case("add_passages") => Command::AddPassages,
        "check_service" if line.trim().eq_ignore_ascii_case("check_service") => Command::CheckService,
        "print" => {
            let (what, path) = arg.trim().split_once('/')?;
            Command::Print(["run", "lyrics", "song", "index", "guide"].iter().position(|w| *w == what)?, absolute(path)?)
        }
        "usage" => {
            let mut parts = arg.trim().splitn(4, '/');
            let (from, to) = (given(parts.next()?)?, given(parts.next()?)?);
            let service_days = match parts.next()? {
                "all" => false,
                "services" => true,
                _ => return None,
            };
            Command::Usage(UsageSpan { from, to, service_days }, absolute(parts.next()?)?)
        }
        "stage_menu" => {
            let (what, value) = arg.trim().split_once('/').filter(|(what, value)| match *what {
                "transpose" => value.parse().is_ok_and(|by: i32| (-11..=11).contains(&by)),
                what => matches!(what, "layout" | "text" | "next" | "language"),
            })?;
            Command::StageMenu(what.into(), value.into())
        }
        "key" => Command::Keys(
            given(arg.trim())?.split_whitespace().map(|key| Keystroke::parse_with_os(key, os).ok()).collect::<Option<_>>()?,
        ),
        "hold" => Command::Hold(Keystroke::parse_with_os(&given(arg.trim())?, os).ok()?),
        "type" => Command::Keys(given(arg)?.chars().map(typed).collect()),
        "click" => {
            let mut parts = arg.trim().splitn(3, '/');
            let button = match parts.next()? {
                "left" => MouseButton::Left,
                "right" => MouseButton::Right,
                _ => return None,
            };
            let mut at = || Some(px(f32::from(parts.next()?.parse::<u16>().ok()?)));
            Command::Click(button, point(at()?, at()?))
        }
        "draw" if line.trim().eq_ignore_ascii_case("draw") => Command::Draw,
        "mouse_down" | "mouse_up" | "double_click" | "second_click" | "move" => {
            let (x, y) = arg.trim().split_once('/')?;
            let at = |n: &str| Some(px(f32::from(n.parse::<u16>().ok()?)));
            let at = point(at(x)?, at(y)?);
            match name.to_ascii_lowercase().as_str() {
                "double_click" => Command::DoubleClick(false, at),
                "second_click" => Command::DoubleClick(true, at),
                "move" => Command::Move(at),
                name => Command::Mouse(name == "mouse_down", at),
            }
        }
        "scroll" => {
            let mut parts = arg.trim().splitn(3, '/').map(|n| Some(px(f32::from(n.parse::<i16>().ok()?))));
            Command::Scroll(point(parts.next()??, parts.next()??), parts.next()??)
        }
        "repeat" => {
            let mut parts = arg.trim().splitn(3, '/');
            let key = Keystroke::parse_with_os(&given(parts.next()?)?, os).ok()?;
            Command::Repeat(key, parts.next()?.parse().ok()?, Duration::from_millis(parts.next()?.parse().ok()?))
        }
        "action" => Command::Action(given(arg.trim())?),
        "import" => Command::Import(absolute(arg)?),
        "edit" => Command::Edit(arg.trim().parse().ok()?),
        "inbox" if !arg.trim().is_empty() => Command::Inbox(arg.trim().into()),
        "replace" => Command::Replace(arg.trim().parse().ok()?),
        "lines" => {
            let (n, lines) = arg.trim().split_once('/')?;
            Command::Lines(n.parse().ok()?, lines.parse().ok()?)
        }
        "header" => Command::Header(match arg.trim() {
            "restart" => true,
            "add" => false,
            _ => return None,
        }),
        "general" => {
            let (what, value) = arg.split_once('/')?;
            let known = ["appearance", "backdrop", "tone", "blur", "text_size", "language", "add", "remove"].contains(&what);
            Command::General(known.then(|| what.into())?, given(value)?)
        }
        "intel_notice" => Command::IntelNotice(match arg.trim() {
            "ok" => true,
            "launch" => false,
            _ => return None,
        }),
        "window" => Command::Window(match arg.trim().to_ascii_lowercase().as_str() {
            "operator" => Target::Operator,
            "settings" => Target::Settings,
            "output" => Target::Output,
            "stage" => Target::Stage,
            _ => return None,
        }),
        "resize" => {
            let (w, h) = arg.trim().split_once('/')?;
            Command::Resize(size(px(f32::from(w.parse::<u16>().ok()?)), px(f32::from(h.parse::<u16>().ok()?))))
        }
        "quiet" => Command::Quiet(Duration::from_millis(arg.trim().parse().ok().filter(|ms| *ms <= 600_000)?)),
        "hear" => Command::Hear(given(arg.trim())?),
        "deck_converter" => Command::DeckConverter(match arg.trim() {
            "none" => FakeConverter::None,
            "ok" => FakeConverter::Ok,
            "fail" => FakeConverter::Fail,
            "slow" => FakeConverter::Slow,
            "powerpoint" => FakeConverter::PowerPoint,
            "real" => FakeConverter::Real,
            _ => return None,
        }),
        "replace_file" => {
            let (name, path) = arg.split_once('/')?;
            Command::ReplaceFile(given(name)?, absolute(path)?)
        }
        "slow_search" => Command::SlowSearch(Duration::from_millis(arg.trim().parse().ok().filter(|ms| *ms <= 60_000)?)),
        "solid" => Command::Solid(match arg {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        "reduce_motion" => Command::ReduceMotion(match arg {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        "restore" => Command::Restore(absolute(arg)?),
        "service" => Command::Service(given(arg.trim())?),
        "second_bible" => Command::SecondBible(arg.trim().into()),
        "delete_song" => Command::DeleteSong(given(arg.trim())?),
        "restore_song" => Command::RestoreSong(given(arg.trim())?),
        "video_times" => Command::VideoTimes(given(arg.trim())?),
        "theme_background" => Command::ThemeBackground(given(arg)?),
        "theme_long_lines" => Command::ThemeLongLines(match arg {
            "one_row" => LongLines::OneRow,
            "automatic" => LongLines::Automatic,
            "big" => LongLines::Big,
            _ => return None,
        }),
        "song_themes" => Command::SongThemes(arg.trim().to_string()),
        _ => Command::Url(parse_command_url(&format!("worshipbadi://{line}"))?),
    })
}

fn typed(ch: char) -> Keystroke {
    let key = if ch == ' ' { "space".to_string() } else { ch.to_lowercase().to_string() };
    let modifiers = Modifiers { shift: ch.is_uppercase(), ..Modifiers::default() };
    Keystroke { modifiers, key, key_char: Some(ch.to_string()) }
}

struct Channel {
    dir: PathBuf,
    commands: Reader,
    operator: WeakEntity<Operator>,
    /// Some without a library: what its screen offers.
    startup: Option<Option<Restore>>,
    /// The operator window, or that screen.
    window: AnyWindowHandle,
    /// The key window.
    target: Target,
    written: String,
    /// `seq`, `bad`, `last_bad`, `pid`, `startup_ms` and `first_frame_ms`; the rest is filled in at each look.
    counts: State,
    /// A `quiet/` line was taken: sleep this long after the next state.
    quiet: Option<Duration>,
    /// The left button is down.
    held: bool,
}

impl Channel {
    /// False when it names something that isn't there.
    fn run(&mut self, command: Command, cx: &mut AsyncApp) -> bool {
        use Command::*;
        let anywhere = matches!(command, Restore(_) | Keys(_) | Hold(_) | Repeat(..) | Click(..) | DoubleClick(..) | Mouse(..) | Move(_)
            | Scroll(..) | Resize(_) | Draw | Quiet(_) | Quit);
        if self.startup.is_some() && !anywhere {
            return false;
        }
        match command {
            Command::Url(command) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.run_command(command, window, cx)))
            }
            Command::Quit => {
                cx.update(crate::quit);
                true
            }
            // A turn of the app for each key, as between a typist's: what the last one set off has run.
            Command::Keys(keys) => keys.into_iter().all(|key| {
                let up = PlatformInput::KeyUp(KeyUpEvent { keystroke: key.clone() });
                self.press(key, cx) && {
                    // The window may be gone with the press.
                    _ = cx.update(|cx| self.key_window(cx).update(cx, |_, window, cx| _ = window.dispatch_event(up, cx)));
                    true
                }
            }),
            Command::Hold(key) => self.press(key, cx),
            Command::Click(button, at) => self.mouse_down(button, at, 1, cx) && self.mouse_up(button, at, cx),
            Command::Scroll(position, down) => {
                let delta = ScrollDelta::Pixels(point(px(0.), -down));
                self.mouse(PlatformInput::Scroll(ScrollEvent { position, delta, ..Default::default() }), cx)
            }
            Command::DoubleClick(second, at) => {
                let left = MouseButton::Left;
                (if second { 2 } else { 1 }..=2).all(|count| self.mouse_down(left, at, count, cx) && self.mouse_up(left, at, cx))
            }
            Command::Move(position) => {
                let pressed_button = self.held.then_some(MouseButton::Left);
                let modifiers = Modifiers::default();
                self.mouse(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button, modifiers }), cx)
            }
            Command::Draw => {
                self.draw(cx);
                true
            }
            Command::Mouse(true, at) => self.mouse_down(MouseButton::Left, at, 1, cx),
            Command::Mouse(false, at) => self.mouse_up(MouseButton::Left, at, cx),
            Command::Repeat(key, times, every) => {
                let window = cx.update(|cx| self.key_window(cx));
                let from = Instant::now();
                cx.spawn(async move |cx| {
                    for n in 1..=times {
                        _ = cx.update(|cx| window.update(cx, |_, window, cx| _ = window.dispatch_keystroke(key.clone(), cx)));
                        cx.background_executor().timer((from + every * n).saturating_duration_since(Instant::now())).await;
                    }
                })
                .detach();
                true
            }
            Command::Action(name) => cx.update(|cx| match cx.build_action(&name, None) {
                Ok(action) => self.key_window(cx).update(cx, |_, window, cx| window.dispatch_action(action, cx)).is_ok(),
                Err(_) => false,
            }),
            Command::Import(path) => {
                path.exists()
                    && cx.update(|cx| self.operate(cx, |operator, window, cx| operator.import_dropped(&[path], window, cx)))
            }
            Command::Edit(n) => cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_edit(n, window, cx))),
            Command::Inbox(name) => cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_inbox(&name, window, cx))),
            Command::Replace(row) => cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_replace(row, window, cx))),
            Command::Lines(n, lines) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_lines(n, lines, window, cx)))
            }
            Command::Header(restart) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_header(restart, window, cx)))
            }
            Command::Window(target) => {
                let open = cx.update(|cx| self.find(target, cx)).is_some();
                if open {
                    self.target = target;
                }
                open
            }
            Command::ThemeBackground(value) => cx.update(|cx| crate::settings::qa_theme_background(&value, cx)),
            Command::ThemeLongLines(long) => cx.update(|cx| crate::settings::qa_theme_long_lines(long, cx)),
            Command::General(what, value) => cx.update(|cx| crate::settings::qa_general(&what, &value, cx)),
            Command::Resize(size) => {
                let sent = cx.update(|cx| self.key_window(cx).update(cx, |_, window, _| window.resize(size)).is_ok());
                self.draw(cx);
                sent
            }
            Command::Quiet(time) => {
                self.quiet = Some(time);
                true
            }
            Command::Hear(text) => cx.update(|cx| {
                self.operate(cx, |operator, _, cx| {
                    operator.hear(&text);
                    cx.notify();
                })
            }),
            Command::DeckConverter(fake) => {
                *CONVERTER.lock().unwrap() = fake;
                true
            }
            Command::ReplaceFile(name, path) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_replace_file(&name, path, window, cx)))
            }
            Command::SlowSearch(time) => cx.update(|cx| self.operate(cx, |operator, _, _| operator.qa_slow_search = time)),
            Command::Solid(on) => {
                cx.update(|cx| crate::look::qa_solid(on, cx));
                true
            }
            Command::ReduceMotion(on) => {
                cx.update(|cx| cx.set_reduce_motion(on));
                true
            }
            Command::Service(name) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_service(&name, window, cx)))
            }
            Command::SecondBible(name) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_second_bible(&name, window, cx)))
            }
            Command::DeleteSong(title) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_delete_song(&title, window, cx)))
            }
            Command::VideoTimes(name) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_video_times(&name, window, cx)))
            }
            Command::SongThemes(name) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_song_themes(&name, window, cx)))
            }
            Command::StageMenu(what, value) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_stage_menu(&what, &value, window, cx)))
            }
            Command::Usage(span, path) => cx.update(|cx| {
                self.window.update(cx, |_, window, cx| crate::settings::export_song_usage(Some(span), path, window, cx)).is_ok()
            }),
            Command::Print(what, path) => {
                cx.update(|cx| self.operate(cx, |operator, window, cx| operator.qa_print(what, path, window, cx)))
            }
            Command::AddPassages => cx.update(|cx| self.operate(cx, |operator, window, cx| operator.add_passages(window, cx))),
            Command::CheckService => cx.update(|cx| self.operate(cx, |operator, window, cx| operator.check_service(window, cx))),
            Command::RestoreSong(title) => cx.update(|cx| {
                let deleted = cx.global::<crate::library::Library>().db.deleted_songs().unwrap_or_default();
                let Some(song) = deleted.into_iter().find(|s| s.title == title) else { return false };
                self.window.update(cx, |_, window, cx| crate::settings::restore_song(song.id, window, cx)).is_ok()
            }),
            Command::IntelNotice(ok) => cx.update(|cx| {
                self.operate(cx, |operator, window, cx| match ok {
                    true => operator.qa_dismiss_intel_notice(window, cx),
                    false => operator.offer_apple_silicon(true, window, cx),
                })
            }),
            Command::Restore(zip) => cx.update(|cx| {
                let restore = match &self.startup {
                    Some(offered) => offered.clone(),
                    None => Some(crate::settings::restore_here(cx)),
                };
                let window = self.key_window(cx);
                restore.is_some_and(|restore| window.update(cx, |_, window, cx| restore.open(zip, window, cx)).is_ok())
            }),
            Command::AutoBackup => cx.update(|cx| {
                let allowed = !crate::settings::backup_folder_chosen(cx);
                if allowed {
                    crate::settings::check_auto_backup(self.window, self.operator.clone(), cx);
                }
                allowed
            }),
        }
    }

    fn mouse_down(&mut self, button: MouseButton, position: Point<Pixels>, click_count: usize, cx: &mut AsyncApp) -> bool {
        let modifiers = Modifiers::default();
        let moved = MouseMoveEvent { position, pressed_button: None, modifiers };
        let down = MouseDownEvent { button, position, modifiers, click_count, first_mouse: false };
        self.mouse(PlatformInput::MouseMove(moved), cx) && self.mouse(PlatformInput::MouseDown(down), cx)
    }

    fn mouse_up(&mut self, button: MouseButton, position: Point<Pixels>, cx: &mut AsyncApp) -> bool {
        let up = MouseUpEvent { button, position, modifiers: Modifiers::default(), click_count: 1 };
        self.mouse(PlatformInput::MouseUp(up), cx)
    }

    /// Drawn after it: what is under the pointer may come with the next.
    fn mouse(&mut self, event: PlatformInput, cx: &mut AsyncApp) -> bool {
        let (press, up) = (matches!(event, PlatformInput::MouseDown(_)), matches!(event, PlatformInput::MouseUp(_)));
        let sent = cx.update(|cx| self.key_window(cx).update(cx, |_, window, cx| window.dispatch_event(event, cx)));
        self.held = press || self.held && !up;
        if let (true, Ok(sent)) = (press, &sent) {
            self.counts.press_left = sent.propagate;
        }
        self.draw(cx);
        sent.is_ok()
    }

    fn press(&mut self, key: Keystroke, cx: &mut AsyncApp) -> bool {
        cx.update(|cx| self.key_window(cx).update(cx, |_, window, cx| _ = window.dispatch_keystroke(key, cx)).is_ok())
    }

    /// Draws the key window now, so the next line's keys go to what this line's keys or action set off (a
    /// dialog's field, a search's rows): a window covered by another app's gets no frames of its own.
    fn draw(&mut self, cx: &mut AsyncApp) {
        let from = Instant::now();
        cx.update(|cx| _ = self.key_window(cx).update(cx, |_, window, cx| window.draw(cx).clear(cx)));
        self.counts.draws_ms.push(hundredths(from.elapsed()));
    }

    /// False when the operator is gone.
    fn operate(&self, cx: &mut App, f: impl FnOnce(&mut Operator, &mut Window, &mut Context<Operator>)) -> bool {
        let operator = self.operator.clone();
        let ran = self.window.update(cx, |_, window, cx| operator.update(cx, |operator, cx| f(operator, window, cx)).is_ok());
        ran.unwrap_or(false)
    }

    fn find(&self, target: Target, cx: &mut App) -> Option<AnyWindowHandle> {
        match target {
            Target::Operator => Some(self.window),
            Target::Settings => crate::settings::window(cx),
            Target::Output | Target::Stage => {
                self.operator.update(cx, |operator, cx| operator.qa_window(target == Target::Stage, cx)).ok().flatten()
            }
        }
    }

    /// The key window; the operator's again once the chosen one has closed.
    fn key_window(&mut self, cx: &mut App) -> AnyWindowHandle {
        self.find(self.target, cx).unwrap_or_else(|| {
            self.target = Target::Operator;
            self.window
        })
    }

    /// False once the operator is gone.
    fn write_state(&mut self, cx: &mut App) -> bool {
        self.key_window(cx);
        let mut state = State {
            key_window: match self.target {
                Target::Operator => "operator",
                Target::Settings => "settings",
                Target::Output => "output",
                Target::Stage => "stage",
            },
            windows: cx.windows().len(),
            settings_open: crate::settings::window(cx).is_some(),
            settings_dialog: crate::settings::window(cx)
                .is_some_and(|settings| settings.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false)),
            rem_sizes: [Target::Operator, Target::Settings, Target::Output, Target::Stage].map(|target| {
                let window = self.find(target, cx)?;
                window.update(cx, |_, window, _| f32::from(window.rem_size())).ok()
            }),
            ..self.counts.clone()
        };
        PROBE.with_borrow(|probe| {
            let Some(Probe { pacing, renders, press, glide, glides, live_drawn, text_size, stage_song, title_bar_over, slide_header_words, settings, typing_lines, editor_scrolled, library_over }) = probe else { return };
            // At a scale of 125% a sum of layout positions is a hair off.
            let tenths = |points: f32| (points * 10.).round() / 10.;
            (state.settings_track, state.settings_label_over, state.settings_card_over) =
                (settings.track, tenths(settings.label_over), tenths(settings.card_over));
            state.settings_theme_live = settings.theme_live;
            state.stage_song = stage_song.clone();
            state.text_size = text_size.map(|share| (f64::from(share) * 1000.).round() / 10.);
            state.title_bar_over = *title_bar_over;
            state.typing_lines = *typing_lines;
            state.editor_scrolled = *editor_scrolled;
            state.library_over = *library_over;
            state.slide_header_words = *slide_header_words;
            state.output_renders = pacing.renders;
            state.transition_frames = pacing.frames;
            state.transition_ms = ms(pacing.last.duration_since(pacing.first));
            state.transition_max_gap_ms = ms(pacing.gap);
            state.transition_gaps_ms = pacing.gaps.iter().copied().map(ms).collect();
            state.renders = renders.clone();
            (state.key_operator_ms, state.key_render_ms, state.key_present_ms) =
                (press.operator.map(ms), press.render.map(ms), press.present.map(ms));
            (state.key_glide_ms, state.glides, state.glide_frames) = (press.glide.map(ms), *glides, glide.frames);
            state.live_drawn = live_drawn.clone();
            (state.glide_ms, state.glide_max_gap_ms) = (ms(glide.last.duration_since(glide.first)), ms(glide.gap));
        });
        let there = match &self.startup {
            Some(restore) => {
                state.startup_restore = Some(restore.is_some());
                self.window.update(cx, |_, window, cx| state.dialog = window.has_active_dialog(cx)).is_ok()
            }
            None => self.operate(cx, |operator, window, cx| operator.qa_state(&mut state, window, cx)),
        };
        if !there {
            return false;
        }
        let json = serde_json::to_string_pretty(&state).unwrap_or_default();
        if json != self.written {
            let (tmp, file) = (self.dir.join("state.json.tmp"), self.dir.join("state.json"));
            // A failure (a reader holding the file) leaves `written` as it was: the next look tries again.
            if std::fs::write(&tmp, &json).and_then(|_| std::fs::rename(&tmp, &file)).is_ok() {
                self.written = json;
            }
        }
        true
    }
}

/// `state.json`: its keys are these fields' names, described at the top of this file.
#[derive(Clone, Default, serde::Serialize)]
pub struct State {
    pub seq: u64,
    pub bad: u64,
    pub last_bad: Option<String>,
    pub pid: u32,
    pub startup_ms: u64,
    pub startup_restore: Option<bool>,
    pub key_window: &'static str,
    pub tab: &'static str,
    pub item_title: String,
    pub item: Option<usize>,
    pub slides: usize,
    pub small_slides: usize,
    pub editor: Option<&'static str>,
    pub cue_ix: Option<usize>,
    pub live_ix: Option<usize>,
    pub live_row_shown: Option<bool>,
    pub slide_frame: Option<f32>,
    pub slides_moving: bool,
    pub live_slide_tag: Option<&'static str>,
    pub live_item_tag: Option<&'static str>,
    pub rows_focus: Option<&'static str>,
    pub live_item: Option<usize>,
    pub live_item_title: Option<String>,
    pub note: Option<String>,
    pub next_note: Option<String>,
    pub service_id: Option<i64>,
    pub service_items: usize,
    pub service_top: usize,
    pub songs: usize,
    pub songs_close: bool,
    pub bibles: usize,
    pub bible: String,
    pub bible_copyright: String,
    pub verse_hits: usize,
    pub verse_hits_for: Option<String>,
    pub bible_hint: String,
    pub bible_suggestion: Option<String>,
    pub palette_guess: Option<String>,
    pub palette_again: Option<bool>,
    pub text: String,
    pub second_text: Option<String>,
    pub caption: String,
    pub footer: String,
    pub black: bool,
    pub cleared: bool,
    pub logo: bool,
    pub dialog: bool,
    pub intel_notice: bool,
    pub quick_text: bool,
    pub test_pattern: bool,
    pub locked: bool,
    pub practice: bool,
    pub theme_id: i64,
    pub theme_name: String,
    pub theme_picture: Option<String>,
    pub text_size: Option<f64>,
    pub rem_sizes: [Option<f32>; 4],
    pub song_row_height: Option<f32>,
    pub media: Option<String>,
    pub media_page: Option<u32>,
    pub video_volume: Option<f32>,
    pub background_at: Option<f64>,
    pub video_at: Option<f64>,
    pub video_playing: bool,
    pub video_heard: bool,
    pub video_speaker: Option<f32>,
    pub video_slider: Option<[u16; 3]>,
    pub video_volume_slider: Option<[u16; 3]>,
    pub media_details: Vec<String>,
    pub media_times: String,
    pub adding: Option<String>,
    pub adding_waiting: usize,
    pub audio: Option<String>,
    pub audio_playing: bool,
    pub audio_at: u64,
    pub audio_volume: Option<f32>,
    pub audio_slider: Option<[u16; 2]>,
    pub message: Option<String>,
    pub overlay: bool,
    pub hide_background: bool,
    pub captions: bool,
    pub status: String,
    pub title_bar_over: f32,
    pub slide_header_words: bool,
    pub typing_lines: usize,
    pub editor_scrolled: f32,
    pub library_over: f32,
    pub right_panel_over: f32,
    pub window_background: String,
    pub window_tone: &'static str,
    pub window_blur: u8,
    pub window_pictures: Vec<String>,
    pub window_dark: bool,
    pub window_wash: f32,
    pub window_settled: bool,
    pub font_widths: [f32; 5],
    pub inbox: Vec<String>,
    pub heard: Vec<String>,
    pub outputs: usize,
    pub outputs_open: usize,
    pub stage_open: bool,
    pub windows: usize,
    pub settings_open: bool,
    pub settings_dialog: bool,
    pub press_left: bool,
    pub settings_page: Option<&'static str>,
    pub settings_names_over: f32,
    pub settings_tab: Option<usize>,
    pub settings_track: Option<f32>,
    pub settings_label_over: f32,
    pub settings_card_over: f32,
    pub settings_theme_live: bool,
    pub theme_pictures: Option<Vec<String>>,
    pub theme_picture_chosen: Option<String>,
    pub output_themes: Vec<String>,
    pub output_texts: Vec<String>,
    pub remote_url: Option<String>,
    pub remote_screens: usize,
    pub remote_phones: usize,
    pub remote_readers: usize,
    pub sermon_timer: Option<&'static str>,
    pub service_timer: Option<&'static str>,
    pub stage_message: Option<String>,
    pub stage_song: Option<String>,
    pub check: Option<Vec<String>>,
    pub output_renders: u64,
    pub transition_frames: u32,
    pub transition_ms: f64,
    pub transition_max_gap_ms: f64,
    pub transition_gaps_ms: Vec<f64>,
    pub first_frame_ms: u64,
    pub renders: std::collections::BTreeMap<&'static str, u64>,
    pub key_operator_ms: Option<f64>,
    pub key_render_ms: Option<f64>,
    pub key_present_ms: Option<f64>,
    pub line_ms: Option<f64>,
    pub draws_ms: Vec<f64>,
    pub key_glide_ms: Option<f64>,
    pub glides: u64,
    pub glide_frames: u32,
    pub glide_ms: f64,
    pub glide_max_gap_ms: f64,
    pub live_drawn: Vec<LiveDrawn>,
}

/// Milliseconds to a tenth.
fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 10_000.).round() / 10.
}

fn hundredths(d: Duration) -> f64 {
    (d.as_secs_f64() * 100_000.).round() / 100.
}

#[derive(Clone)]
struct Pacing {
    renders: u64,
    moving: bool,
    frames: u32,
    first: Instant,
    last: Instant,
    gap: Duration,
    gaps: Vec<Duration>,
}

impl Default for Pacing {
    fn default() -> Self {
        let now = Instant::now();
        Self { renders: 0, moving: false, frames: 0, first: now, last: now, gap: Duration::ZERO, gaps: vec![] }
    }
}

impl Pacing {
    fn draw(&mut self, animating: bool, now: Instant) {
        if animating && !self.moving {
            (self.frames, self.first, self.last, self.gap) = (0, now, now, Duration::ZERO);
            self.gaps.clear();
        }
        if animating || self.moving {
            // Bounded: a ticker animates for as long as it runs.
            if self.frames > 0 && self.gaps.len() < MAX_GAPS {
                self.gaps.push(now.duration_since(self.last));
            }
            self.frames += 1;
            self.gap = self.gap.max(now.duration_since(self.last));
            self.last = now;
        }
        self.moving = animating;
    }
}

#[derive(Default)]
struct Press {
    at: Option<Instant>,
    /// The operator's root began to render after `at`, before the output had.
    operator_from: Option<Instant>,
    operator: Option<Duration>,
    render: Option<Duration>,
    present: Option<Duration>,
    /// The slide list's motion was over.
    glide: Option<Duration>,
}

impl Press {
    fn at(at: Instant) -> Self {
        Self { at: Some(at), ..Self::default() }
    }
}

/// `transition_gaps_ms` keeps the first this many waits of a run: 2.5 s at 120 Hz.
const MAX_GAPS: usize = 300;

#[derive(Default)]
struct Probe {
    pacing: Pacing,
    renders: std::collections::BTreeMap<&'static str, u64>,
    press: Press,
    /// The slide list's own motion.
    glide: Pacing,
    glides: u64,
    live_drawn: Vec<LiveDrawn>,
    /// A share of the output's height here.
    text_size: Option<f32>,
    stage_song: Option<String>,
    title_bar_over: f32,
    slide_header_words: bool,
    settings: SettingsFit,
    typing_lines: usize,
    editor_scrolled: f32,
    library_over: f32,
}

/// The live slide, how many slides the frame was from it, and whether its row was in view, all but 4 points.
pub type LiveDrawn = (usize, f32, bool);

#[derive(Clone, Copy, Default)]
pub struct SettingsFit {
    pub track: Option<f32>,
    pub label_over: f32,
    pub card_over: f32,
    pub theme_live: bool,
}

thread_local! {
    /// None unless the channel is on: then `frame` and `render` are one check and nothing else.
    static PROBE: std::cell::RefCell<Option<Probe>> = const { std::cell::RefCell::new(None) };
}

impl Probe {
    /// An output drew at `now`; true when it is the first draw since the latest line (its present is timed next).
    fn frame(&mut self, animating: bool, now: Instant) -> bool {
        let Probe { pacing, press, .. } = self;
        pacing.renders += 1;
        pacing.draw(animating, now);
        let Some(at) = press.at.filter(|_| press.render.is_none()) else { return false };
        press.render = Some(now.duration_since(at));
        true
    }

    fn glide(&mut self, moving: bool, travels: bool, now: Instant) {
        self.glides += u64::from(travels && !self.glide.moving);
        if self.glide.moving && !moving {
            self.press.glide = self.press.at.map(|at| now.duration_since(at));
        }
        self.glide.draw(moving, now);
    }

    /// View `name` began to render at `now`; true when it is the operator's root drawing after the latest line and
    /// before the output (its draw is timed to its end).
    fn render(&mut self, name: &'static str, now: Instant) -> bool {
        *self.renders.entry(name).or_default() += 1;
        let press = &mut self.press;
        let first = name == "operator" && press.at.is_some() && press.render.is_none() && press.operator_from.is_none();
        if first {
            press.operator_from = Some(now);
        }
        first
    }
}

/// From an output window's draw; `animating`: a fade or move is under way, so it asked for another frame.
pub fn frame(animating: bool, cx: &mut App) {
    let first = PROBE.with_borrow_mut(|probe| probe.as_mut().is_some_and(|p| p.frame(animating, Instant::now())));
    // Effects run when the window's update ends: after GPUI presented this frame.
    if first {
        let done = |p: &mut Probe| p.press.present = p.press.at.map(|at| at.elapsed());
        cx.defer(move |_| PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(done)));
    }
}

/// From each draw of the slide list or grid. `travels`: more than a fade.
pub fn glide(moving: bool, travels: bool) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.glide(moving, travels, Instant::now())));
}

/// From each draw of the slide list or grid with a live slide.
pub fn live_drawn(draw: impl FnOnce() -> LiveDrawn) {
    PROBE.with_borrow_mut(|probe| {
        if let Some(probe) = probe.as_mut().filter(|probe| probe.live_drawn.len() < MAX_GAPS) {
            probe.live_drawn.push(draw());
        }
    });
}

/// From an output's draw of the live slide: its text's size, as a share of the output's height.
pub fn text_size(share: f32) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.text_size = Some(share)));
}

/// From the draw of the page Settings shows: its rows measure themselves again.
pub fn settings_fit(measure: impl FnOnce(&mut SettingsFit)) {
    PROBE.with_borrow_mut(|probe| {
        if let Some(probe) = probe {
            measure(&mut probe.settings);
        }
    });
}

/// `over`: past the title bar's end, in points.
pub fn title_bar(over: f32) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.title_bar_over = over.max(0.)));
}

/// From the draw of the header over the slides: its buttons have their words.
pub fn slide_header(words: bool) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.slide_header_words = words));
}

/// From the rows of the library panel, None as it starts to draw.
pub fn library(over: Option<f32>) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.library_over = over.map_or(0., |over| over.max(p.library_over))));
}

/// Tells the QA channel when a part of `row`, in its first children, lies over the next one or past the row's end.
pub fn watched(row: Div) -> Div {
    if !on() {
        return row;
    }
    row.relative().child(div().absolute().inset_0()).on_children_prepainted(|parts, _, _| {
        let [row, parts @ ..] = &parts[..] else { return };
        let beside = |a: &Bounds<Pixels>, b: &Bounds<Pixels>| a.top() < b.bottom() && b.top() < a.bottom();
        let next = parts.windows(2).filter(|two| beside(&two[0], &two[1])).map(|two| two[0].right() - two[1].left());
        let out = parts.iter().map(|part| (part.right() - row.right()).max(row.left() - part.left()));
        let over = out.chain(next).fold(px(0.), Pixels::max);
        library(Some(f32::from(over).round()));
    })
}

/// From an editor's text field with the focus: how many of its lines show, 0 when the caret's doesn't, and how far down
/// the editor is scrolled.
pub fn typing(lines: usize, scrolled: f32) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| (p.typing_lines, p.editor_scrolled) = (lines, scrolled)));
}

pub fn stage_song(lit: Option<&str>) {
    PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(|p| p.stage_song = lit.map(str::to_string)));
}

pub fn render(name: &'static str, cx: &mut App) {
    if PROBE.with_borrow_mut(|probe| probe.as_mut().is_some_and(|p| p.render(name, Instant::now()))) {
        let done = |p: &mut Probe| p.press.operator = p.press.operator_from.map(|at| at.elapsed());
        cx.defer(move |_| PROBE.with_borrow_mut(|probe| probe.iter_mut().for_each(done)));
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, FakeConverter, MAX_GAPS, Press, Probe, Reader, State, Target, typed};
    use std::time::{Duration, Instant};
    use crate::command_url::{UrlCommand, parse_command_url};
    use crate::db::UsageSpan;
    use gpui_kit::{Keystroke, MouseButton, OperatingSystem, point, px};
    use std::io::Write as _;

    fn parse(line: &str) -> Option<Command> {
        super::parse(line, OperatingSystem::Mac)
    }

    fn commands(name: &str) -> (std::path::PathBuf, Reader) {
        let dir = std::env::temp_dir().join(format!("worship-badi-qa-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("commands.txt");
        (path.clone(), Reader { path, offset: 0 })
    }

    fn append(path: &std::path::Path, bytes: &[u8]) {
        std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(bytes).unwrap();
    }

    #[test]
    fn whole_lines_are_taken_once_across_appends() {
        let (path, mut reader) = commands("appends");
        assert_eq!(reader.next_line(), None);
        append(&path, b"next\nbla");
        assert_eq!(reader.next_line().as_deref(), Some(&b"next"[..]));
        // The line still being written waits, however often it is looked at.
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.offset, 5);
        append(&path, b"ck\r\n\nsong/Caf\xc3\xa9\n");
        assert_eq!(reader.next_line().as_deref(), Some(&b"black"[..]));
        // An empty line is a line.
        assert_eq!(reader.next_line().as_deref(), Some(&b""[..]));
        assert_eq!(reader.next_line().as_deref(), Some("song/Café".as_bytes()));
        assert_eq!(reader.next_line(), None);
        assert_eq!(reader.offset, std::fs::metadata(&path).unwrap().len());
        _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn bytes_that_are_not_utf8_are_a_bad_line_not_a_panic() {
        let (path, mut reader) = commands("utf8");
        append(&path, b"song/\xff\xfe\nnext\n");
        let line = reader.next_line().unwrap();
        assert!(std::str::from_utf8(&line).is_err());
        assert_eq!(reader.next_line().as_deref(), Some(&b"next"[..]));
        _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn lines_are_url_commands_or_qa_commands() {
        assert_eq!(parse("next"), Some(Command::Url(UrlCommand::Next)));
        assert_eq!(parse("song/Amazing Grace"), Some(Command::Url(UrlCommand::Song("Amazing Grace".into()))));
        assert_eq!(parse("bible/jn 3:16"), Some(Command::Url(UrlCommand::Bible("jn 3:16".into()))));
        assert_eq!(parse("Item/2"), Some(Command::Url(UrlCommand::Item(2))));
        assert_eq!(parse("quit"), Some(Command::Quit));
        let keys = |keys: &[&'static str]| Some(Command::Keys(keys.iter().map(|k| Keystroke::parse(k).unwrap()).collect()));
        // `secondary-` is the system's own: ⌘ on a Mac, Ctrl elsewhere.
        assert_eq!(parse("key/secondary-k"), keys(&["cmd-k"]));
        assert_eq!(parse("hold/enter"), Some(Command::Hold(Keystroke::parse("enter").unwrap())));
        assert_eq!(super::parse("key/secondary-k", OperatingSystem::Linux), keys(&["ctrl-k"]));
        assert_eq!(parse("key/escape shift-escape"), keys(&["escape", "shift-escape"]));
        // The first slash ends the name: the rest is the key, the text or the path.
        assert_eq!(parse("key/cmd-/"), keys(&["cmd-/"]));
        // Typed as written, spaces included: a capital is the key with Shift, as a keyboard sends it.
        assert_eq!(parse("type/ A/b"), Some(Command::Keys(" A/b".chars().map(typed).collect())));
        assert_eq!(typed('A'), Keystroke { key_char: Some("A".into()), ..Keystroke::parse("shift-a").unwrap() });
        assert_eq!(typed(' '), Keystroke { key_char: Some(" ".into()), ..Keystroke::parse("space").unwrap() });
        assert_eq!(parse("action/operator::ToggleOutput"), Some(Command::Action("operator::ToggleOutput".into())));
        assert_eq!(parse("window/Settings"), Some(Command::Window(Target::Settings)));
        let path = std::env::temp_dir().join("Amazing Grace.txt");
        assert_eq!(parse(&format!("import/{}", path.display())), Some(Command::Import(path)));
        assert_eq!(parse("mouse_down/20/300"), Some(Command::Mouse(true, point(px(20.), px(300.)))));
        assert_eq!(parse("double_click/20/300"), Some(Command::DoubleClick(false, point(px(20.), px(300.)))));
        assert_eq!(parse("move/20/300"), Some(Command::Move(point(px(20.), px(300.)))));
        let backup = std::env::temp_dir().join("Worship Badi backup.zip");
        assert_eq!(parse(&format!("restore/{}", backup.display())), Some(Command::Restore(backup)));
        assert_eq!(parse("restore/backup.zip"), None);
        assert_eq!(parse("draw"), Some(Command::Draw));
        assert_eq!(parse("scroll/600/400/-90"), Some(Command::Scroll(point(px(600.), px(400.)), px(-90.))));
        assert_eq!(parse("second_click/1/2"), Some(Command::DoubleClick(true, point(px(1.), px(2.)))));
        assert_eq!(parse("mouse_up/1/2"), Some(Command::Mouse(false, point(px(1.), px(2.)))));
        let right = Keystroke::parse("right").expect("a key");
        assert_eq!(parse("repeat/right/20/33"), Some(Command::Repeat(right, 20, Duration::from_millis(33))));
        assert_eq!(parse("click/right/20/300"), Some(Command::Click(MouseButton::Right, point(px(20.), px(300.)))));
        assert_eq!(parse("resize/980/600"), Some(Command::Resize(gpui_kit::size(px(980.), px(600.)))));
        assert_eq!(parse("edit/3"), Some(Command::Edit(3)));
        assert_eq!(parse("inbox/A B.txt"), Some(Command::Inbox("A B.txt".into())));
        assert_eq!(parse("inbox"), Some(Command::Url(UrlCommand::Inbox)));
        assert_eq!(parse("replace/3"), Some(Command::Replace(3)));
        assert_eq!(parse("lines/3/2"), Some(Command::Lines(3, 2)));
        assert_eq!(parse("stage_menu/language/second"), Some(Command::StageMenu("language".into(), "second".into())));
        assert_eq!(parse("stage_menu/text/large"), Some(Command::StageMenu("text".into(), "large".into())));
        assert_eq!(parse("stage_menu/transpose/-2"), Some(Command::StageMenu("transpose".into(), "-2".into())));
        assert_eq!(["stage_menu/second", "stage_menu/transpose/12", "stage_menu/size/2"].map(parse), [None, None, None]);
        assert_eq!(parse("header/restart"), Some(Command::Header(true)));
        assert_eq!(parse("quiet/2500"), Some(Command::Quiet(std::time::Duration::from_millis(2500))));
        assert_eq!(parse("slow_search/300"), Some(Command::SlowSearch(std::time::Duration::from_millis(300))));
        assert_eq!(parse("solid/off"), Some(Command::Solid(false)));
        assert_eq!(parse("reduce_motion/on"), Some(Command::ReduceMotion(true)));
        assert_eq!(parse("hear/John 3:16 and/or"), Some(Command::Hear("John 3:16 and/or".into())));
        assert_eq!(parse("service/Sunday 1/2"), Some(Command::Service("Sunday 1/2".into())));
        assert_eq!(parse("second_bible/"), Some(Command::SecondBible("".into())));
        assert_eq!(parse("delete_song/A/V"), Some(Command::DeleteSong("A/V".into())));
        assert_eq!(parse("restore_song/Amazing Grace"), Some(Command::RestoreSong("Amazing Grace".into())));
        assert_eq!(parse("video_times/Clip 1/2"), Some(Command::VideoTimes("Clip 1/2".into())));
        assert_eq!(parse("deck_converter/slow"), Some(Command::DeckConverter(FakeConverter::Slow)));
        let slides = std::env::temp_dir().join("Sunday.pdf");
        assert_eq!(parse(&format!("replace_file/Slides/{}", slides.display())), Some(Command::ReplaceFile("Slides".into(), slides)));
        assert_eq!(parse("auto_backup"), Some(Command::AutoBackup));
        assert_eq!(parse("check_service"), Some(Command::CheckService));
        assert_eq!(["intel_notice/launch", "intel_notice/ok"].map(parse), [false, true].map(|ok| Some(Command::IntelNotice(ok))));
        assert_eq!(parse("add_passages"), Some(Command::AddPassages));
        let path = std::env::temp_dir().join("Guide.pdf");
        assert_eq!(parse(&format!("print/guide/{}", path.display())), Some(Command::Print(4, path)));
        let path = std::env::temp_dir().join("Song usage.csv");
        let span = UsageSpan { from: "2026-01-01".into(), to: "2026-12-31".into(), service_days: true };
        assert_eq!(parse(&format!("usage/2026-01-01/2026-12-31/services/{}", path.display())), Some(Command::Usage(span, path)));
        let bad = ["", "jump", "quit/now", "auto_backup/now", "key/", "type/", "action/", "import/song.txt", "window/", "window/preview", "next/1", "edit/", "edit/x", "replace/x", "lines/1", "lines/1/x", "header/", "header/edit", "intel_notice/", "click/left", "click/left/1", "click/middle/1/1", "click/left/1/-1", "mouse_down/1", "double_click/1", "scroll/1/2", "repeat/right/2", "repeat//2/33", "resize/900", "resize/900/x", "resize/-1/600"];
        let bad = bad.into_iter().chain(["hear/", "quiet/", "quiet/soon", "quiet/-1", "quiet/600001", "slow_search/", "slow_search/60001", "reduce_motion/",
            "general/tone", "theme_background/", "theme_long_lines/", "theme_long_lines/small", "general/tone/", "general/wash/3", "service/", "delete_song/", "restore_song/ ", "video_times/", "usage/2026-01-01/2026-12-31/all/usage.csv", "usage/2026-01-01/all", "print/guide", "print/guide/x.pdf", "deck_converter/", "deck_converter/word", "replace_file/Slides", "replace_file/Slides/x.pdf"]);
        for bad in bad {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn no_link_reaches_a_qa_command() {
        // An absolute path of this system, the only kind `import/` takes: `/tmp/x` is not one on Windows.
        let import = format!("import/{}", std::env::temp_dir().join("x").display());
        let replace = format!("replace_file/Slides/{}", std::env::temp_dir().join("x.pdf").display());
        for line in ["quit", "deck_converter/ok", &replace, "click/left/1/1", "resize/980/600", "key/escape", "type/a", "action/app::Quit", &import, "edit/1", "inbox/Song.txt", "replace/1", "lines/1/1", "header/add", "intel_notice/ok", "window/operator", "quiet/100", "hear/John 3:16 says", "slow_search/100", "reduce_motion/on", "general/tone/muted", "auto_backup", "check_service", "add_passages", "service/x", "second_bible/x", "delete_song/x", "restore_song/x", "video_times/x", "song_themes/x", "theme_background/dusk", "theme_long_lines/big"] {
            assert!(!matches!(parse(line), None | Some(Command::Url(_))), "{line}");
            assert_eq!(parse_command_url(&format!("worshipbadi://{line}")), None, "{line}");
        }
    }

    #[test]
    fn a_line_times_the_operator_then_the_output_once() {
        let (t0, ms) = (Instant::now(), Duration::from_millis);
        let mut probe = Probe::default();
        // Before any line nothing is timed, but draws are counted.
        assert!(!probe.render("operator", t0) && !probe.frame(false, t0));
        probe.press = Press::at(t0);
        assert!(!probe.render("toolbar", t0 + ms(1)));
        assert!(probe.render("operator", t0 + ms(2)));
        assert!(!probe.render("operator", t0 + ms(3)), "only the first operator render after the line");
        assert!(probe.frame(true, t0 + ms(10)));
        assert_eq!(probe.press.render, Some(ms(10)));
        assert!(!probe.frame(true, t0 + ms(18)) && !probe.render("operator", t0 + ms(19)), "the output drew: done");
        assert_eq!((probe.renders["operator"], probe.renders["toolbar"], probe.pacing.renders), (4, 1, 3));
        // The fade: 10, 18, 26 and a last still draw at 30; its waits are 8, 8 and 4.
        assert!(!probe.frame(true, t0 + ms(26)) && !probe.frame(false, t0 + ms(30)));
        assert_eq!((probe.pacing.frames, probe.pacing.gap), (4, ms(8)));
        assert_eq!(probe.pacing.gaps, [ms(8), ms(8), ms(4)]);
        // The output drew before the operator: no operator time.
        probe.press = Press::at(t0 + ms(40));
        assert!(probe.frame(false, t0 + ms(45)) && !probe.render("operator", t0 + ms(46)));
        assert_eq!(probe.press.operator_from, None);
        // An endless animation keeps a bounded list.
        for i in 0..2 * MAX_GAPS as u64 {
            probe.frame(true, t0 + ms(100 + i));
        }
        assert_eq!(probe.pacing.gaps.len(), MAX_GAPS);
    }

    #[test]
    fn the_fake_converter_writes_a_whole_pdf() {
        let dir = crate::package::TempDir::new("blank-pdf").unwrap();
        std::fs::write(dir.join("deck.ppt"), "no zip").unwrap();
        super::blank_pdf(&dir.join("deck.ppt"), &dir.join("deck.pdf")).unwrap();
        assert_eq!(crate::media::probe(&dir.join("deck.pdf"), crate::media::MediaKind::Pdf).unwrap(), (0, 2));
    }

    /// The driver reads these names: renaming one is a change to the protocol at the top of this file.
    #[test]
    fn state_keys_are_the_protocol() {
        let state = serde_json::to_value(State::default()).unwrap();
        let mut keys: Vec<&str> = state.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        let mut expected = [
            "seq", "bad", "last_bad", "pid", "startup_ms", "startup_restore", "key_window", "tab", "item_title", "item", "slides", "editor", "small_slides", "cue_ix",
            "live_ix", "live_row_shown", "live_slide_tag", "live_item_tag", "rows_focus", "live_item", "live_item_title", "note", "next_note", "service_id", "service_items", "service_top", "songs", "songs_close", "dialog", "intel_notice", "bibles", "bible", "bible_copyright", "verse_hits", "verse_hits_for", "bible_hint", "bible_suggestion", "palette_guess", "palette_again", "text", "second_text", "caption",
            "footer",
            "black", "cleared", "logo", "quick_text", "test_pattern", "locked", "practice", "theme_id", "theme_name", "theme_picture", "text_size", "rem_sizes", "song_row_height", "media", "media_page", "message",
            "video_volume", "background_at", "video_at", "video_playing", "video_heard", "video_speaker", "video_slider", "video_volume_slider", "media_details", "media_times", "adding", "adding_waiting", "audio", "audio_playing", "audio_at", "audio_volume", "audio_slider",
            "overlay", "hide_background", "captions", "status", "title_bar_over", "slide_header_words", "typing_lines", "editor_scrolled", "library_over", "right_panel_over", "window_background", "window_tone", "window_blur", "window_pictures", "window_dark", "window_wash", "window_settled", "font_widths", "inbox", "heard", "outputs", "outputs_open", "stage_open", "windows", "settings_open", "settings_dialog", "press_left", "settings_page", "settings_names_over", "settings_tab", "settings_track", "settings_label_over", "settings_card_over", "settings_theme_live", "theme_pictures", "theme_picture_chosen", "output_themes", "output_texts",
            "remote_url", "remote_screens", "remote_phones", "remote_readers", "sermon_timer", "service_timer", "stage_message", "stage_song", "check", "output_renders", "transition_frames", "transition_ms",
            "transition_max_gap_ms", "transition_gaps_ms", "first_frame_ms", "renders", "key_operator_ms", "key_render_ms",
            "key_present_ms", "line_ms", "draws_ms", "key_glide_ms", "glides", "glide_frames", "glide_ms", "glide_max_gap_ms", "live_drawn", "slide_frame", "slides_moving",
        ];
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    /// Names each `UrlCommand`. The match is exhaustive, so a new variant doesn't compile until it is listed here.
    macro_rules! url_commands {
        ($($variant:pat => $name:literal),* $(,)?) => {
            const URL_COMMANDS: &[&str] = &[$($name),*];
            fn url_command(command: &UrlCommand) -> &'static str {
                use UrlCommand::*;
                match command { $($variant => $name),* }
            }
        };
    }
    url_commands! {
        Next => "next", Previous => "previous", First => "first", Last => "last", Clear => "clear", Black => "black",
        Output => "output", Stage => "stage", Logo => "logo", Lock => "lock", NextItem => "item/next",
        PreviousItem => "item/previous", Item(_) => "item/<n>", Song(_) => "song/<title>", Bible(_) => "bible/<reference>",
        HideMessage => "message/hide", Overlay => "overlay", ClearAll => "clearall", Captions => "captions", Inbox => "inbox",
    }

    /// A Python string literal at the start of `s` (`'…'` or `"…"`, escapes left as written): its text, then the rest.
    fn literal(s: &str) -> Option<(&str, &str)> {
        let quote = s.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let mut escaped = false;
        for (i, c) in s.char_indices().skip(1) {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if c == quote => return Some((&s[1..i], &s[i + 1..])),
                _ => {}
            }
        }
        None
    }

    /// A call's arguments, `s` starting just after its `(`.
    fn arguments(start: &str) -> &str {
        let (mut s, mut depth) = (start, 0);
        loop {
            if let Some((_, rest)) = literal(s) {
                s = rest;
                continue;
            }
            let Some(c) = s.chars().next() else { return start };
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth == 0 => return &start[..start.len() - s.len()],
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            s = &s[c.len_utf8()..];
        }
    }

    /// The lines app.py's e2e scenarios (its `s_…` functions) send: the leading string arguments of each `t.do(…)`,
    /// but not from a call with `allow_bad=True` (lines meant to be refused).
    fn scenario_lines(app: &str) -> Vec<String> {
        let (mut body, mut inside) = (String::new(), false);
        for line in app.lines() {
            if let Some(def) = line.strip_prefix("def ") {
                inside = def.starts_with("s_");
            } else if line.starts_with(|c: char| !c.is_whitespace()) {
                inside = false;
            } else if inside {
                body.extend([line, "\n"]);
            }
        }
        let mut lines = vec![];
        for (at, _) in body.match_indices("t.do(") {
            let args = arguments(&body[at + "t.do(".len()..]);
            if args.split_whitespace().collect::<String>().contains("allow_bad=True") {
                continue;
            }
            let mut rest = args.trim_start();
            while let Some((line, after)) = literal(rest) {
                let after = after.trim_start();
                if !(after.is_empty() || after.starts_with(',')) {
                    break;
                }
                lines.push(line.to_string());
                rest = after.trim_start_matches(',').trim_start();
            }
        }
        lines
    }

    #[test]
    fn scenario_lines_are_the_sent_ones() {
        let app = "def helper(t):\n    t.do('black')\n\n\
            def s_one(t: Run) -> None:\n    t.start('bible')\n    t.do('song/A', \"song/Don't\", key_window='output')\n\
            \x20   t.do(\n        'next',\n        wait={'overlay': True},\n    )\n    t.do('next/1', allow_bad=True)\n\
            \x20   t.do(f'song/{x}', 'last')\n";
        assert_eq!(scenario_lines(app), ["song/A", "song/Don't", "next"]);
    }

    /// A new URL command can't ship undriven: an e2e scenario in the quality skill's app.py sends it (E2E.md, Add a
    /// scenario), or `UNDRIVEN` names it with the reason the channel can't.
    #[test]
    fn every_url_command_has_an_e2e_scenario() {
        const UNDRIVEN: [&str; 1] = ["captions"]; // the listener needs the microphone and the bundled app
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".agents/skills/quality/app.py");
        let app = std::fs::read_to_string(app).unwrap();
        let sent: std::collections::HashSet<&str> = scenario_lines(&app)
            .iter()
            .filter_map(|line| match parse(line)? {
                Command::Url(command) => Some(url_command(&command)),
                _ => None,
            })
            .collect();
        assert!(UNDRIVEN.iter().all(|name| URL_COMMANDS.contains(name)), "{UNDRIVEN:?}");
        for name in URL_COMMANDS {
            if UNDRIVEN.contains(name) {
                assert!(!sent.contains(name), "a scenario sends `{name}` now: take it out of UNDRIVEN");
            } else {
                assert!(sent.contains(name), "no e2e scenario sends `{name}`: add one to .agents/skills/quality/app.py");
            }
        }
    }
}
