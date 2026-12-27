use super::*;
use crate::bible;
use crate::command_url::{UrlCommand, package_path, parse_command_url};
use std::io::Read as _;
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
enum Dropped {
    Package,
    Song,
    Bible,
    Media,
    /// Slides only their own app can draw: an old PowerPoint, Keynote or Impress file.
    Slides,
    Other,
}

fn classify(head: &[u8]) -> Dropped {
    let utf16 = head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]);
    if head.is_empty() || (!utf16 && head.contains(&0)) {
        return Dropped::Other;
    }
    let text = String::from_utf8_lossy(head).to_lowercase();
    // Roots `bible::read_bible` tells apart (Zefania, OSIS, Beblia, OpenSong, USFX).
    // A UTF-16 Bible goes to the song importer, which reports it unreadable.
    if ["<xmlbible", "<osis", "<bible", "<usfx"].iter().any(|root| text.contains(root)) { Dropped::Bible } else { Dropped::Song }
}

pub(super) fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn dropped(path: &std::path::Path) -> Dropped {
    if crate::package::is_package(path) {
        Dropped::Package
    } else if bible::is_usfx(path) {
        Dropped::Bible
    } else if path.extension().is_some_and(|ext| ["ppt", "key", "odp"].iter().any(|e| ext.eq_ignore_ascii_case(e))) {
        // Before the folders: a Keynote file may be one.
        Dropped::Slides
    } else if crate::songimport::takes(path) {
        Dropped::Song
    } else if crate::media::MediaKind::of(path).is_some() {
        Dropped::Media
    } else {
        let packed = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gz"));
        match classify(&read_head(path)) {
            // Songs aren't read from one.
            Dropped::Song if packed => Dropped::Other,
            dropped => dropped,
        }
    }
}

/// Of a gzip file, the start of what is in it.
fn read_head(path: &std::path::Path) -> Vec<u8> {
    let mut head = Vec::new();
    if path.is_file()
        && let Ok(file) = std::fs::File::open(path)
    {
        _ = file.take(4096).read_to_end(&mut head);
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let packed = std::mem::take(&mut head);
        // Cut short, it ends in an error after what could be read.
        _ = flate2::read::GzDecoder::new(&packed[..]).take(4096).read_to_end(&mut head);
    }
    head
}

impl Operator {
    /// A package comes to the front, unlike a link: whoever opened the file wants to see it.
    pub fn open_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = package_path(url) {
            if !crate::qa::behind() {
                window.activate_window();
            }
            return self.import_package(path, None, window, cx);
        }
        match parse_command_url(url) {
            Some(command) => self.run_command(command, window, cx),
            None => log::error!("unknown command URL: {url}"),
        }
    }

    pub fn run_command(&mut self, command: UrlCommand, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            UrlCommand::Next => self.step(1, window, cx),
            UrlCommand::Previous => self.step(-1, window, cx),
            UrlCommand::First => self.first(&FirstSlide, window, cx),
            UrlCommand::Last => self.last(&LastSlide, window, cx),
            UrlCommand::Clear => self.toggle_clear(&ToggleClear, window, cx),
            UrlCommand::Black => self.toggle_black(cx),
            UrlCommand::Output => self.toggle_output(&ToggleOutput, window, cx),
            UrlCommand::Stage => self.toggle_stage(window, cx),
            UrlCommand::Logo => self.toggle_logo(window, cx),
            UrlCommand::Lock => self.toggle_lock(window, cx),
            UrlCommand::NextItem => _ = self.step_item(1, window, cx),
            UrlCommand::PreviousItem => _ = self.step_item(-1, window, cx),
            UrlCommand::Item(n) => match self.numbered(n) {
                Some(ix) => self.load_entry(ix, window, cx),
                None => self.not_found(t!("The service has no item %{n}", n = n).into(), window, cx),
            },
            UrlCommand::Song(title) => match self.find_song(&title) {
                Some(song) => self.cue_song(song, None, false, window, cx),
                None => self.not_found(t!("No song matches \"%{title}\"", title = title).into(), window, cx),
            },
            UrlCommand::Bible(text) => match bible::parse_reference(&text, &self.books) {
                Some(r) => self.cue_passage(r, false, window, cx),
                None => self.not_found(t!("\"%{text}\" isn't a reference in this Bible", text = text).into(), window, cx),
            },
            UrlCommand::HideMessage => self.hide_message(window, cx),
            UrlCommand::Overlay => self.toggle_overlay(window, cx),
            UrlCommand::ClearAll => self.clear_all(window, cx),
            UrlCommand::Captions => self.toggle_captions(window, cx),
        }
    }

    /// Item `n` as the service list numbers them: headers don't count.
    fn numbered(&self, n: usize) -> Option<usize> {
        service::item_numbers(&self.service).iter().position(|&m| m == Some(n))
    }

    pub fn qa_edit(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.numbered(n) {
            self.edit_service_item(self.service[ix].id, window, cx);
        }
    }

    /// `row` counts headers.
    pub fn qa_replace(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = row.checked_sub(1).and_then(|ix| Some(self.service.get(ix)?.id)) {
            self.pick_replacement(id, window, cx);
        }
    }

    pub fn qa_lines(&mut self, n: usize, lines: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.numbered(n) else { return };
        let mut item = self.service[ix].item.clone();
        if let Item::Song { max_lines, .. } = &mut item {
            *max_lines = Some(lines);
            self.save_song_item(self.service[ix].id, item, window, cx);
        }
    }

    pub fn qa_header(&mut self, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        match restart {
            true => self.restart_countdown(cx),
            false => self.add_loaded(window, cx),
        }
    }

    pub fn qa_service(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.services.iter().find(|s| s.1 == name).map(|s| s.0) {
            self.reload_services(Some(id), window, cx);
        }
    }

    /// No such name: no second Bible.
    pub fn qa_second_bible(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_second_bible(self.bibles.iter().find(|b| b.1 == name).map(|b| b.0), window, cx);
    }

    fn not_found(&self, message: String, window: &mut Window, cx: &mut App) {
        log::error!("command URL: {message}");
        window.push_notification(Notification::warning(message), cx);
    }

    fn find_song(&self, title: &str) -> Option<Song> {
        if let Ok(id) = title.parse() {
            return self.db.song(id).ok().flatten();
        }
        let songs = self.db.search_songs(title).ok()?;
        let exact = songs.iter().position(|s| s.title.trim().eq_ignore_ascii_case(title));
        songs.into_iter().nth(exact.unwrap_or(0))
    }

    /// `here`: picked in this window, whose keys move its slides from now on. A link or a phone leaves the keys where
    /// they are: the operator may be typing, or about to.
    pub(super) fn cue_song(
        &mut self,
        song: Song,
        line: Option<SharedString>,
        here: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.load_song(song.clone(), cx);
            let found = line.as_ref().and_then(|line| songs::slide_with(&this.slides, line));
            this.cue = (!this.slides.is_empty()).then_some(found.unwrap_or(0));
            if here {
                window.focus(&this.focus, cx);
            }
        });
    }

    pub(super) fn cue_passage(&mut self, r: bible::Reference, here: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&(bible, _)) = self.bibles.get(self.bible_ix) else {
            return self.not_found(t!("Import a Bible first").into(), window, cx);
        };
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.load_chapter(bible, &r, window, cx);
            if here {
                window.focus(&this.focus, cx);
            }
        });
    }

    pub fn import_dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let paths = paths.to_vec();
        cx.spawn_in(window, async move |this, cx| {
            // Off this thread: telling files apart reads them, and a dropped folder may be on a slow share.
            let kinds = cx.background_spawn(async move { paths.into_iter().map(|p| (dropped(&p), p)).collect() }).await;
            _ = this.update_in(cx, |this, window, cx| this.import_sorted(kinds, window, cx));
        })
        .detach();
    }

    fn import_sorted(&mut self, kinds: Vec<(Dropped, PathBuf)>, window: &mut Window, cx: &mut Context<Self>) {
        if let [(Dropped::Song, path)] = &kinds[..]
            && crate::songimport::is_office(path)
        {
            return self.ask_office(path.clone(), window, cx);
        }
        let (mut songs, mut bibles, mut media, mut slides, mut ignored) = (vec![], vec![], vec![], vec![], vec![]);
        for (kind, path) in kinds {
            match kind {
                Dropped::Package => self.import_package(path, None, window, cx),
                Dropped::Song => songs.push(path),
                Dropped::Bible => bibles.push(path),
                Dropped::Media => media.push(path),
                Dropped::Slides => slides.push(file_name(&path)),
                Dropped::Other => ignored.push(file_name(&path)),
            }
        }
        if !ignored.is_empty() {
            let files = ignored.join(", ");
            let message =
                t!("Not imported: %{files}. Drop song files, Bibles, service packages or media here.", files = files);
            window.push_notification(Notification::warning(message), cx);
        }
        if !slides.is_empty() {
            let files = slides.join(", ");
            let message = t!("Not imported: %{files}. To show slides as they look, save them as PDF and drop the PDF here.", files = files);
            window.push_notification(Notification::warning(message), cx);
        }
        if !songs.is_empty() {
            settings::import_song_files(songs, None, window, cx);
        }
        for path in bibles {
            self.import_bible_file(path, window, cx);
        }
        if !media.is_empty() {
            self.import_media_files(media, window, cx);
        }
    }

    pub fn qa_state(&self, state: &mut crate::qa::State, window: &mut Window, cx: &mut App) {
        state.small_slides = self.qa_small_slides(window, cx);
        state.outputs_open = self.open_outputs(cx).len();
        state.stage_open = self.stage_window(cx).is_some();
        state.outputs = self.prefs.read(cx).outputs.len();
        state.output_themes = self.qa_outputs(cx).map(|shown| shown.theme.name.clone()).collect();
        state.output_texts = self.qa_outputs(cx).map(|shown| crate::output::plain_text(&shown.text)).collect();
        state.song_row_height = self.song_rows.bounds_for_item(0).map(|row| f32::from(row.size.height));
        let numbers = service::item_numbers(&self.service);
        let entry = |id: Option<i64>| self.service.iter().position(|e| Some(e.id) == id);
        state.tab = ["songs", "bible", "service", "listen", "media"].get(self.tab).copied().unwrap_or_default();
        state.item_title = self.item_title.to_string();
        state.item = entry(self.loaded_item).and_then(|ix| numbers[ix]);
        state.slides = self.slides.len();
        state.editor = self.editor.as_ref().map(|_| "song").or(self.item_editor.as_ref().map(|_| "item"));
        (state.cue_ix, state.live_ix) = (self.cue, self.live_ix);
        state.live_row_shown = self.live_ix.filter(|_| !self.thumbnails).and_then(|ix| {
            Some(!self.slide_rows.item_is_above_viewport(ix)? && !self.slide_rows.item_is_below_viewport(ix)?)
        });
        state.live_slide_tag = self.live_ix.and_then(|_| Tally::of(true, false, self.cleared)).map(Tally::name);
        state.live_item_tag = entry(self.live_item).and_then(|_| self.live_item_tally(cx)).map(Tally::name);
        state.live_item = entry(self.live_item).and_then(|ix| numbers[ix]);
        state.live_item_title = entry(self.live_item).map(|ix| self.service[ix].label.to_string());
        (state.note, state.next_note) = (self.loaded_note().map(Into::into), self.next_note().map(Into::into));
        state.service_id = self.service_id;
        state.service_items = numbers.iter().flatten().count();
        state.service_top = self.service_rows.logical_scroll_top().item_ix;
        (state.songs, state.bibles) = (self.songs.len(), self.bibles.len());
        state.songs_close = self.song_list.close && !self.songs.is_empty();
        state.bible = self.bibles.get(self.bible_ix).map(|b| b.1.clone()).unwrap_or_default();
        let download = cx.try_global::<crate::download::Download>();
        state.bible_download = download.map_or("idle", |download| download.name());
        state.bible_download_name = download.and_then(|download| download.bible()).map_or("", |place| crate::download::BIBLES[place].name);
        state.verse_hits = self.verse_hits.len();
        state.verse_hits_for = self.hits_for.as_ref().filter(|_| !self.verse_hits.is_empty()).map(|words| words.to_string());
        (state.palette_guess, state.palette_again) = self.palette_guess().unzip();
        state.bible_suggestion = self.suggestion.as_ref().map(|s| s.label.clone());
        state.bible_hint = self.reference_hint.to_string();
        state.bible_copyright = self.bible_copyright.to_string();
        (state.cleared, state.locked, state.practice) = (self.cleared, self.output_locked, self.practice.is_some());
        state.dialog = window.has_active_dialog(cx);
        state.intel_notice = self.intel_notice.is_some();
        state.logo = matches!(self.over, Some(controls::Override::Logo { .. }));
        state.quick_text = matches!(self.over, Some(controls::Override::QuickText));
        let live = self.live.read(cx);
        let (second, first): (Vec<&str>, Vec<&str>) =
            live.text.lines().partition(|line| line.starts_with(crate::output::SECONDARY));
        state.text = first.join("\n");
        state.second_text = (!second.is_empty()).then(|| crate::output::plain_text(&second.join("\n")));
        (state.caption, state.footer) = (live.caption.to_string(), live.footer.to_string());
        (state.black, state.test_pattern) = (live.black, live.test_pattern);
        (state.theme_id, state.theme_name) = (live.theme.id, live.theme.name.clone());
        use crate::media::Source::{Audio, Image, Page, Video};
        state.media = live.media.as_ref().map(|shown| match &shown.source {
            Image(path) | Page(path, _) | Video(path) | Audio(path) => path.display().to_string(),
        });
        let layers = &live.layers;
        state.message = layers.message.as_ref().map(|m| m.text.to_string());
        (state.overlay, state.hide_background, state.captions) =
            (layers.overlay.is_some(), layers.hide_background, layers.captions.is_some());
        state.check.clone_from(&self.qa_check);
        state.heard = self.qa_heard();
        let inbox = cx.try_global::<crate::inbox::Inbox>();
        state.inbox = inbox.map(|i| i.files.iter().map(|f| f.seen.name.clone()).collect()).unwrap_or_default();
        self.qa_media(state, cx);
        Self::qa_remote(state, cx);
        self.qa_stage(state);
    }

    pub fn qa_window(&self, stage: bool, cx: &mut App) -> Option<AnyWindowHandle> {
        if stage { self.stage_window(cx) } else { self.open_outputs(cx).into_iter().next() }
    }
}

#[cfg(test)]
mod tests {
    use super::{Dropped, classify, dropped};
    use std::path::Path;

    #[test]
    fn slides_of_other_apps_are_told_apart_by_name() {
        for name in ["talk.ppt", "Talk.KEY", "talk.odp"] {
            assert_eq!(dropped(Path::new(name)), Dropped::Slides, "{name}");
        }
        for name in ["talk.pptx", "notes.docx"] {
            assert_eq!(dropped(Path::new(name)), Dropped::Song, "{name}");
        }
    }

    #[test]
    fn dropped_files_are_sorted_by_content() {
        assert_eq!(classify(b"<?xml version=\"1.0\"?>\n<XMLBIBLE biblename=\"KJV\">"), Dropped::Bible);
        assert_eq!(classify(b"<?xml version='1.0'?><osis><osisText>"), Dropped::Bible);
        assert_eq!(classify(b"<?xml version=\"1.0\"?><usfx><languageCode>tgl"), Dropped::Bible);
        assert_eq!(classify(b"<?xml version=\"1.0\"?><song xmlns=\"http://openlyrics.info/\">"), Dropped::Song);
        assert_eq!(classify(b"Amazing Grace\n\nVerse 1\nAmazing grace"), Dropped::Song);
        assert_eq!(classify(b"\xff\xfeA\0m\0"), Dropped::Song);
        // SongSelect .usr files, Latin-1 included.
        assert_eq!(classify(b"[File]\r\nType=SongSelect Import File\r\nTitle=Caf\xe9"), Dropped::Song);
        // PNG and MP4 headers carry NUL bytes; an empty file or a folder reads as nothing.
        assert_eq!(classify(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), Dropped::Other);
        assert_eq!(classify(b"\0\0\0\x20ftypisom"), Dropped::Other);
        assert_eq!(classify(b""), Dropped::Other);
    }

    #[test]
    fn a_dropped_gzip_file_is_a_bible_or_nothing() {
        use std::io::Write as _;
        let dir = crate::package::TempDir::new("dropped").unwrap();
        let bible = dir.join("kjv.xml.gz");
        std::fs::write(&bible, crate::download::tests::file()).unwrap();
        assert_eq!(dropped(&bible), Dropped::Bible);
        let mut song = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        song.write_all(b"Amazing Grace\n\nVerse 1\nAmazing grace").unwrap();
        std::fs::write(dir.join("song.txt.gz"), song.finish().unwrap()).unwrap();
        assert_eq!(dropped(&dir.join("song.txt.gz")), Dropped::Other);
    }
}
