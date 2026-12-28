use super::service::named;
use super::songs::{LIST_PAD, ROW_PAD};
use super::*;
use crate::bible::{self, BOOK_ABBREVIATIONS, Reference};
use crate::output::SECONDARY;
use super::download::{bible_rows, download_status};
use crate::download;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::menu::ContextMenuExt;

pub(super) const MAX_SLIDE_CHARS: usize = 320;

pub(super) struct AddedBible {
    id: i64,
    /// False: one of that name was there and stayed.
    new: bool,
    name: String,
    pub(super) licence: String,
    verses: usize,
}

/// Enter takes a guess only this long after it came up: two quick presses are no answer to it.
const TIME_TO_READ: Duration = Duration::from_millis(600);

/// When Enter may take what was guessed for the text typed; a click may at once.
pub(super) struct Asked {
    since: Instant,
    /// Enter was let go since it came up, or since the last press. X11 marks no press as a held key's repeat.
    let_go: bool,
    /// An Enter came too soon: the next one is asked for.
    pub again: bool,
}

impl Asked {
    pub fn now() -> Asked {
        Asked { since: Instant::now(), let_go: false, again: false }
    }

    pub fn let_go(&mut self) {
        self.let_go = true;
    }

    /// Whether this Enter takes it.
    pub fn enter(&mut self) -> bool {
        let takes = std::mem::take(&mut self.let_go) && self.since.elapsed() >= TIME_TO_READ;
        self.again |= !takes;
        takes
    }

    /// The same where nothing has asked for this Enter yet: the first one only asks, whatever key was let go before it.
    pub fn second_enter(&mut self) -> bool {
        let asked = std::mem::replace(&mut self.again, true);
        self.enter() && asked
    }
}

/// The passage a misspelled book name must mean, shown in the Bible tab for its text and opened only when asked for.
pub(super) struct Suggestion {
    typed: SharedString,
    reference: Reference,
    pub label: String,
    words: String,
    pub asked: Asked,
}

pub(super) struct Chapter {
    pub bible: i64,
    /// The verses shown together, as `merged` has them now; without it, the whole chapter.
    pub reference: Reference,
    /// The book's name in this chapter's translation, which may not be the Bible tab's.
    pub book_name: String,
    /// The reference's chapters (`Db::passage_verses`): a list's without the verses between its parts, so Next goes
    /// from one part to the next.
    pub verses: Vec<Verse>,
    pub merged: Option<Range<usize>>,
    pub second: Option<(i64, Vec<Verse>)>,
}

impl Chapter {
    /// Shows `merged` together, and names it by the verses this Bible has there: an end past the chapter's is cut.
    fn merge(&mut self, merged: Option<Range<usize>>) {
        if let Some(m) = &merged {
            let (first, last) = (self.verses[m.start].verse, self.verses[m.end - 1].last);
            // A list's first part may start earlier now, but ends where it did.
            self.reference.verse_end = self.reference.verse_end.or(self.reference.verse_start);
            self.reference.verse_start = Some(first);
            match self.reference.more.last_mut() {
                Some(part) => part.2 = last,
                None => self.reference.verse_end = Some(last),
            }
            // The parts before the last end inside their chapters too (`u32::MAX`: at its end, whatever that is).
            let end = |chapter: u32, end: u32| {
                let verses = self.verses.iter().filter(|v| v.chapter == chapter && v.verse <= end);
                verses.map(|v| v.last).max().filter(|_| end != u32::MAX).map_or(end, |last| end.min(last))
            };
            self.reference.verse_end = self.reference.verse_end.map(|last| end(self.reference.chapter, last));
            let more = self.reference.more.iter().map(|&(chapter, first, last)| (chapter, first, end(chapter, last))).collect();
            self.reference.more = more;
        }
        self.merged = merged;
    }
}

impl Operator {
    pub(super) fn on_reference(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => self.lookup(window, cx),
            InputEvent::Change => {
                let text = input.read(cx).value();
                if text.trim().is_empty() {
                    self.verse_hits.clear();
                }
                // Enter sends a Change too.
                self.suggestion.take_if(|suggestion| suggestion.typed != text);
                self.found_nothing.take_if(|typed| *typed != text);
                self.refresh_hint(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn reload_bibles(&mut self, select: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.load_bibles(select, window, cx);
        // Passages in the service become (un)available with their translation.
        self.refresh_service(window, cx);
        cx.notify();
    }

    /// `reload_bibles` without the service's refresh: at launch, before the service is read.
    pub(super) fn load_bibles(&mut self, select: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.bibles.get(self.bible_ix).map(|b| b.0);
        self.bibles = self.report(self.db.bibles(), window, cx).unwrap_or_default();
        if let Some(id) = select {
            self.bible_ix = self.bibles.iter().position(|b| b.0 == id).unwrap_or(0);
        }
        self.bible_ix = self.bible_ix.min(self.bibles.len().saturating_sub(1));
        self.bible_copyright = match self.bibles.get(self.bible_ix) {
            Some(&(id, _)) => self.report(self.db.bible_copyright(id), window, cx).unwrap_or_default().into(),
            None => "".into(),
        };
        self.books = match self.bibles.get(self.bible_ix) {
            Some(&(id, _)) => {
                // Written only when it changed: a launch writes nothing.
                let id_text = id.to_string();
                if self.db.setting("bible").ok().flatten().as_deref() != Some(id_text.as_str()) {
                    let saved = self.db.set_setting("bible", &id_text);
                    self.report(saved, window, cx);
                }
                self.report(self.db.books(id), window, cx).unwrap_or_default()
            }
            None => vec![],
        };
        if self.bibles.get(self.bible_ix).map(|b| b.0) != before {
            self.close_found();
        }
        self.refresh_hint(cx);
    }

    /// The verses found and the open book are of the chosen translation.
    fn close_found(&mut self) {
        self.browse_book = None;
        self.verse_hits.clear();
        self.suggestion = None;
        self.found_nothing = None;
        self.close_search = None;
    }

    pub(super) fn bible_name(&self, id: i64) -> &str {
        self.bibles.iter().find(|b| b.0 == id).map_or("", |b| &b.1)
    }

    fn book_name(&self, number: u32) -> &str {
        self.books.iter().find(|b| b.number == number).map_or("", |b| &b.name)
    }

    pub(super) fn import_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Import").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            _ = this.update_in(cx, |this, window, cx| this.import_bible_file(path, None, window, cx));
        })
        .detach();
    }

    pub(super) fn import_bible_file(
        &mut self,
        path: std::path::PathBuf,
        from_inbox: Option<crate::inbox::Found>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.write_bible(move || bible::read_bible(&path), true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let written = written.await;
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(added) = this.report(written, window, cx) {
                    this.bible_added(added, None, window, cx);
                    if let Some(file) = from_inbox {
                        this.report(crate::inbox::remember(&file, cx), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Puts the Bible `read` gives into the library. One here under its name is replaced, or with `replace` off stays.
    pub(super) fn write_bible(
        &self,
        read: impl FnOnce() -> anyhow::Result<bible::ParsedBible> + Send + 'static,
        replace: bool,
        cx: &App,
    ) -> Task<anyhow::Result<AddedBible>> {
        let file = self.db.file();
        // Read and written off this thread, through a connection of its own: the outputs draw on this one.
        cx.background_spawn(async move {
            let parsed = read()?;
            let db = crate::db::Db::open(&file.ok_or_else(|| anyhow::anyhow!("the library isn't a file"))?)?;
            let (id, new) = if replace { (db.import_bible(&parsed)?, true) } else { db.add_bible(&parsed)? };
            Ok(AddedBible { id, new, name: parsed.name, licence: parsed.copyright, verses: parsed.verses.len() })
        })
    }

    /// Selects it, or `stay` instead.
    pub(super) fn bible_added(&mut self, added: AddedBible, stay: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let AddedBible { id, new, name, licence, verses } = added;
        if new {
            // It may have replaced one under its id: the Listen tab's verses are read again.
            self.forget_heard_texts();
            if self.bibles.get(self.bible_ix).is_some_and(|b| b.0 == id) {
                self.close_found();
            }
            let imported = match verses {
                1 => t!("Imported %{name} (1 verse)", name = name),
                n => t!("Imported %{name} (%{count} verses)", name = name, count = n),
            };
            let done = Notice::success(if licence.is_empty() { imported.clone() } else { super::palette::excerpt(&licence, 200).into() });
            super::samples::tell(if licence.is_empty() { done } else { done.title(imported) }, window, cx);
        }
        self.reload_bibles(stay.or(Some(id)), window, cx);
    }

    /// The Inbox added Bible `id` by itself: the translation in use stays.
    pub fn bible_came(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_heard_texts();
        let chosen = self.bibles.get(self.bible_ix).map(|b| b.0);
        self.reload_bibles(chosen.or(Some(id)), window, cx);
    }

    fn rename_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.bibles.get(self.bible_ix).cloned() else { return };
        let labels = (tk!("Rename Bible"), "", tk!("Rename"));
        self.ask_text(labels, name.clone(), move |this, new, window, cx| {
            named(&new)?;
            if new == name {
                return Ok(());
            }
            if this.bibles.iter().any(|b| b.0 != id && b.1 == new) {
                return Err(t!("There is already a Bible named \"%{name}\".", name = new).into());
            }
            if this.report(this.db.rename_bible(id, &new), window, cx).is_none() {
                return Err(SharedString::default());
            }
            // A heard verse it doesn't have says so by its name.
            this.forget_heard_texts();
            // The list is sorted by name; a phone may have picked another one meanwhile.
            let selected = this.bibles.get(this.bible_ix).map(|b| b.0);
            this.reload_bibles(selected, window, cx);
            // The loaded passage's captions, also on screen.
            this.restyle(cx);
            Ok(())
        }, window, cx);
    }

    fn confirm_remove_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.bibles.get(self.bible_ix).cloned() else { return };
        let this = cx.entity().downgrade();
        let question =
            Question::new(t!("Delete \"%{name}\"?", name = name), t!("You can import its file again later."), t!("Delete"));
        ask_final(question, window, cx, move |window, cx| _ = this.update(cx, |this, cx| this.remove_bible(id, window, cx)));
    }

    /// Off this thread, through a connection of its own, as `write_bible`: its words leave the search index one
    /// verse at a time.
    fn remove_bible(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.db.file();
        cx.spawn_in(window, async move |this, cx| {
            let removed = cx
                .background_spawn(async move {
                    crate::db::Db::open(&file.ok_or_else(|| anyhow::anyhow!("the library isn't a file"))?)?.delete_bible(id)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                if this.report(removed, window, cx).is_none() {
                    return;
                }
                if this.chapter.as_ref().is_some_and(|c| c.bible == id) {
                    this.unload(cx);
                } else if let Some(ch) = this.chapter.as_mut().filter(|c| c.second.as_ref().is_some_and(|s| s.0 == id)) {
                    // The loaded passage's second translation: it goes on in one language.
                    ch.second = None;
                    // The words on screen stay until the next slide.
                    this.live_waits |= this.live_ix.is_some();
                    this.build_slides(cx);
                }
                this.live_waits |= this.places.bible_removed(id);
                // Another may have been chosen meanwhile.
                let chosen = this.bibles.get(this.bible_ix).map(|b| b.0).filter(|&chosen| chosen != id);
                this.reload_bibles(chosen, window, cx);
            });
        })
        .detach();
    }

    fn lookup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.reference.read(cx).value().trim().to_string();
        let Some(&(bible, _)) = self.bibles.get(self.bible_ix) else { return };
        if input.is_empty() {
            return;
        }
        self.close_search = None;
        if let Some(suggestion) = &mut self.suggestion {
            if suggestion.asked.enter() {
                self.open_suggestion(window, cx);
            }
            return;
        }
        if let Some(r) = bible::parse_reference(&input, &self.books) {
            self.verse_hits.clear();
            return self.cue_passage(r, true, window, cx);
        }
        let hits = self.report(self.db.search_verses(bible, &input, 200), window, cx).unwrap_or_default();
        self.suggestion = self.suggested(&input).filter(|_| hits.is_empty()).map(|r| Suggestion {
            typed: self.reference.read(cx).value(),
            label: bible::reference_label(self.book_name(r.book), &r),
            words: self.opening_words(bible, &r).unwrap_or_default(),
            reference: r,
            asked: Asked::now(),
        });
        self.refresh_hint(cx);
        let nothing = hits.is_empty() && self.suggestion.is_none();
        self.show_hits(hits, None, cx);
        if nothing {
            self.find_close_verses(bible, input, cx);
        }
    }

    fn show_hits(&mut self, hits: Vec<Verse>, found_for: Option<SharedString>, cx: &mut Context<Self>) {
        self.verse_hits = hits;
        self.hits_for = found_for;
        self.hit_rows.reset(self.verse_hits.len());
        self.browse_book = None;
        cx.notify();
    }

    /// Off this thread: the words of the Bibles may have to be read first.
    fn find_close_verses(&mut self, bible: i64, input: String, cx: &mut Context<Self>) {
        let query = input.clone();
        let search = move |db: &crate::db::Db| db.close_verses(bible, &query, 200);
        self.close_search = self.search_library(false, search, move |this, found, cx| {
            this.close_search = None;
            // Another text is typed by now, or another translation chosen.
            let chosen = this.bibles.get(this.bible_ix).map(|b| b.0);
            if chosen != Some(bible) || this.reference.read(cx).value().trim() != input {
                return;
            }
            match found.inspect_err(|e| log::error!("{e:#}")).ok().flatten() {
                Some((meant, hits)) => this.show_hits(hits, Some(meant.into()), cx),
                None => {
                    this.found_nothing = Some(this.reference.read(cx).value());
                    this.refresh_hint(cx);
                    cx.notify();
                }
            }
        }, cx);
    }

    pub(super) fn enter_let_go(&mut self) {
        let guess = self.palette.as_mut().and_then(|p| p.guessed.as_mut()).map(|(_, asked)| asked);
        self.suggestion.as_mut().map(|s| &mut s.asked).into_iter().chain(guess).for_each(Asked::let_go);
    }

    fn open_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(suggestion) = self.suggestion.take() else { return };
        self.refresh_hint(cx);
        self.cue_passage(suggestion.reference, true, window, cx);
    }

    /// The passage `input` must mean though its book name is misspelled, if this Bible has it.
    pub(super) fn suggested(&self, input: &str) -> Option<Reference> {
        let &(bible, _) = self.bibles.get(self.bible_ix)?;
        let has = |r: &Reference| self.db.passage_verses(bible, r).is_ok_and(|verses| r.missing(&verses).is_none());
        bible::suggest_reference(input, &self.books, has)
    }

    fn second_for(&self, bible: i64) -> Option<i64> {
        self.second_bible.filter(|&id| id != bible && self.bibles.iter().any(|b| b.0 == id))
    }

    /// Asks nothing about unsaved edits: `cue_passage` does, then calls it.
    pub(super) fn load_chapter(&mut self, bible: i64, r: &Reference, window: &mut Window, cx: &mut Context<Self>) {
        self.load_passage(bible, self.second_for(bible), r, window, cx);
    }

    /// `load_chapter` with `second` (a service passage's own) under each verse, unless it is
    /// `bible` itself or no longer installed. False when it can't load: the notification says why, and what was loaded
    /// stays.
    pub(super) fn load_passage(
        &mut self,
        bible: i64,
        second: Option<i64>,
        r: &Reference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(read) = self.report(self.read_passage(bible, second, r), window, cx) else { return false };
        let chapter = match read {
            Ok(chapter) => chapter,
            // Nothing loads, rather than verse 1 standing in for a verse that isn't there.
            Err(message) => {
                Notice::warning(message).show(window, cx);
                return false;
            }
        };
        let merged = chapter.merged.clone();
        self.browse(r.book);
        self.load(Loaded { chapter: Some(chapter), ..Loaded::default() }, cx);
        self.cue = Some(match &merged {
            Some(m) => slide_with_verse(&self.slides, m.start).unwrap_or(0),
            None => 0,
        });
        self.scroll_target = self.cue;
        cx.notify();
        true
    }

    pub(super) fn read_passage(&self, bible: i64, second: Option<i64>, r: &Reference) -> anyhow::Result<Result<Chapter, String>> {
        let verses = self.db.passage_verses(bible, r)?;
        if let Some(message) = not_there(self.book_name(r.book), r, &verses) {
            return Ok(Err(message));
        }
        let second = second.filter(|&id| id != bible && self.bibles.iter().any(|b| b.0 == id));
        let second = second.map(|id| anyhow::Ok((id, self.db.chapters(id, r)?))).transpose()?;
        let book_name = match self.bibles.get(self.bible_ix) {
            Some(&(id, _)) if id == bible => self.book_name(r.book).to_string(),
            // A service passage in another translation: the Bible tab keeps its own.
            _ => self.db.books(bible)?.into_iter().find(|b| b.number == r.book).map_or(String::new(), |b| b.name),
        };
        let merged = merged_range(&verses, r);
        let mut chapter = Chapter { bible, reference: r.clone(), book_name, verses, merged: None, second };
        chapter.merge(merged);
        Ok(Ok(chapter))
    }

    pub(super) fn passage_slides(&self, ch: &Chapter) -> (Vec<SlideItem>, String) {
        let version = versions(self.bible_name(ch.bible), ch.second.as_ref().map(|s| self.bible_name(s.0)));
        let slides = chapter_slides(ch, &version);
        (slides, version)
    }

    pub(super) fn build_chapter(&mut self, prefs: &Prefs) {
        let Some(ch) = &self.chapter else { return };
        let (slides, version) = self.passage_slides(ch);
        // A list by its name: no chapter's would say what Next goes through.
        self.item_title = match ch.reference.more.is_empty() {
            true => format!("{} {}", ch.book_name, ch.reference.chapter).into(),
            false => bible::reference_label(&ch.book_name, &ch.reference).into(),
        };
        self.item_subtitle = version.into();
        self.group = Arc::default();
        self.footer = "".into();
        self.theme = theme::pick(&prefs.themes, &[prefs.bible_theme]);
        self.slides = slides;
    }

    /// `+` adds the next verse to the passage on screen, `-` (`before`) the one before it, and shows it. A list grows
    /// at its end, or its start.
    pub(super) fn extend_passage(&mut self, before: bool, cx: &mut Context<Self>) {
        let Some(live) = self.live_ix.and_then(|ix| self.slides.get(ix)) else { return };
        let Some(r) = live.verses.clone() else { return };
        let Some(ch) = &mut self.chapter else { return };
        // Grow the whole passage the live slide belongs to, not just the live slide.
        let (reference, verses, merged) = match ch.merged.clone().filter(|m| m.contains(&r.start)) {
            Some(m) => (ch.reference.clone(), None, m),
            // A verse beside it: a passage of its own from here on.
            None => {
                let (chapter, verse_start) = (ch.verses[r.start].chapter, Some(ch.verses[r.start].verse));
                let alone = Reference { book: ch.reference.book, chapter, verse_start, ..Reference::default() };
                let verses = match ch.reference.more.is_empty() {
                    true => None,
                    false => match self.db.verses(ch.bible, alone.book, chapter) {
                        Ok(verses) => Some(verses),
                        Err(e) => return log::error!("{e:#}"),
                    },
                };
                let at = merged_range(verses.as_ref().unwrap_or(&ch.verses), &alone).unwrap_or(r);
                (alone, verses, at)
            }
        };
        let (merged, added) = match before {
            true if merged.start > 0 => (merged.start - 1..merged.end, merged.start - 1),
            false if merged.end < verses.as_ref().unwrap_or(&ch.verses).len() => (merged.start..merged.end + 1, merged.end),
            _ => return,
        };
        ch.reference = reference;
        ch.verses = verses.unwrap_or(std::mem::take(&mut ch.verses));
        ch.merge(Some(merged));
        self.recent_changed();
        self.build_slides(cx);
        if let Some(ix) = slide_with_verse(&self.slides, added) {
            self.show(ix, cx);
        }
    }

    pub(super) fn step_chapter(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ch) = &self.chapter else { return };
        let (bible, book, second) = (ch.bible, ch.reference.book, ch.second.as_ref().map(|s| s.0));
        let count = self.db.chapter_count(bible, book).unwrap_or(0) as i32;
        let from = if delta > 0 { ch.reference.last_chapter() } else { ch.reference.chapter };
        let next = from as i32 + delta;
        if (1..=count).contains(&next) {
            let r = Reference { book, chapter: next as u32, ..Reference::default() };
            // In the translations shown now, which may be a service passage's own.
            self.load_passage(bible, second, &r, window, cx);
        }
    }

    /// The second-translation picker: under each verse of passages looked up from now on, and of
    /// the loaded passage from its next slide; a service passage keeps the choice as its own.
    pub(super) fn set_second_bible(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.second_bible = id;
        let saved = self.db.set_setting("second_bible", &id.map_or(String::new(), |id| id.to_string()));
        self.report(saved, window, cx);
        let Some((bible, r)) = self.chapter.as_ref().map(|ch| (ch.bible, ch.reference.clone())) else { return cx.notify() };
        let second = self.second_for(bible);
        let verses = second.and_then(|id| Some((id, self.report(self.db.chapters(id, &r), window, cx)?)));
        if let Some(ch) = &mut self.chapter {
            ch.second = verses;
        }
        self.live_waits |= self.live_ix.is_some();
        if let Some(id) = self.loaded_item {
            self.update_item(id, |it| {
                if let Item::Passage { second_bible_id, .. } = &mut it.item {
                    *second_bible_id = second;
                }
            }, window, cx);
        }
        self.recent_changed();
        self.build_slides(cx);
        cx.notify();
    }

    pub(super) fn passage(&self, r: &Reference) -> Option<Item> {
        let &(bible_id, _) = self.bibles.get(self.bible_ix)?;
        let label = super::palette::reference_label(self.book_name(r.book), r);
        let second_bible_id = self.second_for(bible_id);
        let (book, chapter, verse_start, more) = (r.book, r.chapter, r.verse_start, r.more.clone());
        let verse_end = r.verse_end.or(verse_start);
        Some(Item::Passage { bible_id, book, chapter, verse_start, verse_end, label, second_bible_id, more })
    }

    fn open_verse(&mut self, v: &Verse, window: &mut Window, cx: &mut Context<Self>) {
        let r = Reference { book: v.book, chapter: v.chapter, verse_start: Some(v.verse), ..Reference::default() };
        self.cue_passage(r, true, window, cx);
    }


    fn browse(&mut self, book: u32) {
        let bible = self.bibles.get(self.bible_ix).map(|b| b.0);
        let count = bible.and_then(|bible| self.db.chapter_count(bible, book).ok()).unwrap_or(0);
        self.browse_book = Some((book, count));
    }

    /// `hint` again, after the input, the books or the language changed: render only reads it.
    pub(super) fn refresh_hint(&mut self, cx: &App) {
        self.reference_hint = self.hint(cx).into();
    }

    /// What a typed `r` would load from `bible`, for the hint and the palette: `opening_words`. Empty when it can't be
    /// read: loading it reports why.
    pub(super) fn opening_words(&self, bible: i64, r: &Reference) -> Result<String, String> {
        match self.db.passage_verses(bible, r) {
            Ok(verses) => opening_words(self.book_name(r.book), r, &verses),
            Err(e) => {
                log::error!("{e:#}");
                Ok(String::new())
            }
        }
    }

    fn hint(&self, cx: &App) -> String {
        let input = self.reference.read(cx).value();
        let input = input.trim();
        if input.is_empty() {
            return String::new();
        }
        if self.found_nothing.is_some() {
            return t!("No verse matches \"%{input}\"", input = input).into();
        }
        if let Some(suggestion) = &self.suggestion {
            return format!("↵  {}", t!("Did you mean %{reference}?", reference = suggestion.label));
        }
        if let Some(r) = bible::parse_reference(input, &self.books) {
            let place = super::palette::reference_label(self.book_name(r.book), &r);
            return match self.bibles.get(self.bible_ix).map(|b| self.opening_words(b.0, &r)) {
                Some(Ok(words)) if !words.is_empty() => format!("↵  {place} · {words}"),
                Some(Err(missing)) => missing,
                _ => format!("↵  {place}"),
            };
        }
        match bible::suggest_book(input, &self.books) {
            Some(book) => format!("{} …", book.name),
            None => format!("↵  {}", t!("Search for \"%{input}\"", input = input)),
        }
    }

    pub(super) fn render_bible(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.bibles.is_empty() {
            let import = Button::new("import-first")
                .icon(IconName::FileUp)
                .label(t!("Import Bible…"))
                .tooltip(t!("A USFX zip from eBible.org, or a Zefania, OSIS, Beblia or OpenSong XML file."))
                .on_click(cx.listener(|this, _, window, cx| this.import_bible(window, cx)));
            let muted = crate::look::secondary(false, cx);
            let page = v_flex()
                .px(px(LIST_PAD))
                .pt_4()
                .pb_2()
                .gap_3()
                .child(
                    v_flex()
                        .items_center()
                        .gap_1()
                        .text_center()
                        .child(Icon::new(IconName::BookOpen).size_8().text_color(muted))
                        .child(div().font_semibold().child(t!("No Bibles yet")))
                        .child(div().text_sm().text_color(muted).child(t!("Download one here, or import a Bible you have.")))
                        .child(parts::pill(import, true).mt_1()),
                )
                .child(settings::group(bible_rows(&self.bibles, cx), cx))
                .child(div().text_xs().text_color(muted).child(download::about()));
            return v_flex().flex_1().min_h_0().child(div().id("no-bibles").size_full().overflow_y_scroll().child(page));
        }

        let entity = cx.entity().downgrade();
        let (bibles, current) = (self.bibles.clone(), self.bible_ix);
        let current_name = self.bibles[self.bible_ix].1.clone();
        let copyright = self.bible_copyright.clone();
        let second = self.second_for(self.bibles[current].0);
        let others: Vec<(i64, String)> = bibles.iter().filter(|b| b.0 != bibles[current].0).cloned().collect();
        let picker = entity.clone();
        let offer_download = !download::BIBLES.iter().all(|bible| bibles.iter().any(|b| b.1 == bible.name));
        // A button's own label keeps its width, and the panel may be 256 pt wide.
        let name = |name: &str| div().min_w_0().truncate().child(name.to_string());
        let caret = || Icon::new(IconName::ChevronDown).xsmall().flex_none();
        let second_name = second.map_or(t!("Second translation").into_owned(), |id| self.bible_name(id).to_string());
        let second_translation = Button::new("second-translation")
            .ghost()
            .h(scaled(parts::SMALL))
            .px(px(6.))
            .w_full()
            .accessibility_label(format!("{}, {second_name}", t!("Second translation")))
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .text_xs()
                    .text_color(crate::look::secondary(false, cx))
                    .child(Icon::new(IconName::Languages).xsmall().flex_none())
                    .child(name(&second_name))
                    .child(caret()),
            )
            .tooltip(t!("A second translation under each verse"))
            .dropdown_menu(move |menu, _, _| {
                let others = others.iter().map(|(id, name)| (Some(*id), name.clone()));
                std::iter::once((None, t!("None").into_owned())).chain(others).fold(menu, |menu, (id, name)| {
                    let picker = picker.clone();
                    menu.item(PopupMenuItem::new(name).checked(id == second).on_click(move |_, window, cx| {
                        _ = picker.update(cx, |this, cx| this.set_second_bible(id, window, cx));
                    }))
                })
            });
        let translation = Button::new("translation")
            .ghost()
            .w_full()
            .accessibility_label(format!("{}, {current_name}", t!("Bible")))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(name(&current_name).text_size(scaled(18.)).line_height(relative(1.3)).font_extrabold())
                    .child(caret()),
            )
            .dropdown_menu(move |menu, window, _| {
                // Scrolls: with a long licence in Large text it is taller than a small window.
                let menu = menu.scrollable(true).max_h(window.viewport_size().height - px(140.));
                let menu = bibles.iter().enumerate().fold(menu, |menu, (ix, &(id, ref name))| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(name.clone()).checked(ix == current).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.reload_bibles(Some(id), window, cx));
                    }))
                });
                let (import, rename, remove, ask) = (entity.clone(), entity.clone(), entity.clone(), entity.clone());
                let menu = menu
                    .separator()
                    .item(PopupMenuItem::new(t!("Import Bible…")).on_click(move |_, window, cx| {
                        _ = import.update(cx, |this, cx| this.import_bible(window, cx));
                    }))
                    .when(offer_download, |menu| {
                        menu.item(PopupMenuItem::new(t!("Download a Bible…")).on_click(move |_, window, cx| {
                            _ = ask.update(cx, |this, cx| this.show_bible_list(window, cx));
                        }))
                    })
                    .item(PopupMenuItem::new(t!("Rename…")).on_click(move |_, window, cx| {
                        _ = rename.update(cx, |this, cx| this.rename_bible(window, cx));
                    }))
                    .item(PopupMenuItem::new(t!("Delete \"%{name}\"…", name = current_name)).on_click(move |_, window, cx| {
                        _ = remove.update(cx, |this, cx| this.confirm_remove_bible(window, cx));
                    }));
                if copyright.is_empty() {
                    return menu;
                }
                // The selected translation's licence: many free ones must be shown with it. Not the kit's label, which
                // keeps to one line; last, so that the commands are in sight when it is long.
                let line = copyright.clone();
                let licence = PopupMenuItem::element(move |_, _| {
                    div().w(rems(24.)).py_1().text_xs().whitespace_normal().child(line.clone())
                });
                menu.separator().item(licence.accessibility_label(copyright.clone()).disabled(true))
            });

        let hint = self.reference_hint.clone();
        let back = cx.entity();
        let recent = parts::round(Button::new("recent-passages"), true)
            .icon(IconName::Clock)
            .accessibility_label(t!("Recent passages"))
            .tooltip(t!("Recent passages"))
            .dropdown_menu(move |menu, _, cx| {
                // Read as it opens: the tab isn't drawn again when a slide goes up.
                let menu = menu.label(t!("Recent passages"));
                let passages = back.read(cx).recent_passages();
                if passages.is_empty() {
                    return menu.item(PopupMenuItem::new(t!("No passage was on screen before")).disabled(true));
                }
                passages.into_iter().fold(menu, |menu, (passage, name)| {
                    let back = back.clone();
                    menu.item(PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        back.update(cx, |this, cx| this.go_back_to(passage.clone(), window, cx));
                    }))
                })
            });

        let body = if self.suggestion.is_some() {
            self.render_suggestion(cx).into_any_element()
        } else if !self.verse_hits.is_empty() {
            self.render_verse_hits(cx).into_any_element()
        } else if let Some((book, count)) = self.browse_book {
            self.render_chapter_grid(book, count, cx).into_any_element()
        } else {
            self.render_book_grid(cx).into_any_element()
        };
        let theme = cx.theme();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .px(px(LIST_PAD))
                    .children(download_status(true, cx).map(|status| status.px(px(ROW_PAD)).pb_2()))
                    // The words start where the rows' do: a button has its own space before them. Blocks, not rows: only in
                    // one is the button as wide as the panel, so that a long name gives way to its arrow.
                    .child(div().ml(px(2.)).child(translation))
                    .when(self.bibles.len() > 1, |d| d.child(div().ml(px(7.)).child(second_translation)))
                    .child(
                        h_flex()
                            .pt_2()
                            .gap_1()
                            .child(div().flex_1().child(parts::search_field(&self.reference, t!("Bible reference or words"), parts::LARGE).w_full()))
                            .child(recent),
                    )
                    .child(
                        div()
                            .id("reference-hint")
                            .px(px(ROW_PAD))
                            .py(px(11.))
                            .text_xs()
                            .line_height(scaled(16.))
                            // Kept while it is empty: the list under it stays where it is.
                            .min_h(scaled_px(16., cx) + px(22.))
                            .text_color(crate::look::secondary(false, cx))
                            .map(|d| if hint.starts_with('↵') { d.truncate() } else { d.line_clamp(2) })
                            .when(!hint.is_empty(), |d| {
                                let hint = hint.clone();
                                d.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                            })
                            .map(|d| match self.found_nothing.is_some() {
                                true => d.child(gpui_kit::component::live_region::LiveRegion::new("found-nothing", hint)),
                                false => d.child(hint),
                            }),
                    ),
            )
            .child(div().mx(px(LIST_PAD)).h_px().flex_none().bg(theme.border))
            .child(div().id("bible-body").flex_1().min_h_0().overflow_y_scroll().child(body))
    }

    fn render_book_grid(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let section = |title: &'static str, books: Vec<&Book>, cx: &mut Context<Self>| {
            v_flex()
                .gap_2()
                .child(parts::section(t!(title), cx).px(px(ROW_PAD - 3.)))
                .child(div().grid().grid_cols(5).gap(px(6.)).children(books.into_iter().map(|b| {
                    let short = (b.number as usize)
                        .checked_sub(1)
                        .and_then(|i| BOOK_ABBREVIATIONS.get(i))
                        .map_or(b.name.clone(), |s| s.to_string());
                    let n = b.number;
                    grid_cell(("book", n), short, false, cx).h(scaled(34.)).rounded(px(11.)).text_xs()
                        .aria_label(b.name.clone())
                        .tooltip({
                            let name = b.name.clone();
                            move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.browse(n);
                            cx.notify();
                        }))
                })))
        };
        let (old, new): (Vec<&Book>, Vec<&Book>) = self.books.iter().partition(|b| b.number < 40);
        v_flex()
            .px(px(LIST_PAD + 3.))
            .py_3()
            .gap_4()
            .when(!old.is_empty(), |d| d.child(section(tk!("Old Testament"), old, cx)))
            .when(!new.is_empty(), |d| d.child(section(tk!("New Testament"), new, cx)))
    }

    fn render_chapter_grid(&mut self, book: u32, count: u32, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(&(bible, _)) = self.bibles.get(self.bible_ix) else { return v_flex() };
        let current = self.chapter.as_ref().filter(|c| c.reference.book == book && c.bible == bible).map(|c| c.reference.chapter);
        v_flex()
            .px(px(LIST_PAD + 3.))
            .py_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        parts::chip(Button::new("books"), false)
                            .ghost()
                            .icon(IconName::ChevronLeft)
                            .label(t!("Books"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.browse_book = None;
                                cx.notify();
                            })),
                    )
                    .child(div().text_size(scaled(15.)).font_bold().truncate().child(self.book_name(book).to_string())),
            )
            .child(div().grid().grid_cols(5).gap(px(7.)).children((1..=count).map(|c| {
                grid_cell(("chapter", c), c.to_string(), current == Some(c), cx)
                    .aria_label(t!("Chapter %{n}", n = c))
                    .aria_toggled(if current == Some(c) { Toggled::True } else { Toggled::False })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let r = Reference { book, chapter: c, ..Reference::default() };
                        this.cue_passage(r, true, window, cx);
                    }))
                    .context_menu(add_menu(cx.entity().downgrade(), book, c, None))
            })))
    }

    /// The line over what a search found, with the button that puts it away.
    fn found_header(&self, title: SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .justify_between()
            .pl(px(ROW_PAD))
            .child(parts::section(title, cx).flex_1().min_w_0())
            .child(
                parts::icon_button("clear-hits", IconName::X, t!("Clear results"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.verse_hits.clear();
                        this.suggestion = None;
                        this.refresh_hint(cx);
                        cx.notify();
                    })),
            )
    }

    fn render_suggestion(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let row = self.suggestion.as_ref().map(|s| {
            parts::list_row(v_flex().id("suggestion"), false, cx)
                .py(px(9.))
                .aria_label(s.label.clone())
                .child(div().text_sm().font_semibold().child(s.label.clone()))
                .child(div().text_xs().text_color(crate::look::secondary(false, cx)).line_clamp(2).text_ellipsis().child(s.words.clone()))
                .on_click(cx.listener(|this, _, window, cx| this.open_suggestion(window, cx)))
        });
        v_flex().px(px(LIST_PAD)).py_2().gap_1().child(self.found_header(t!("Did you mean").into(), cx)).children(row)
    }

    fn render_verse_hits(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.verse_hits.len();
        if self.hit_rows.item_count() != count {
            self.hit_rows.reset(count);
        }
        let title = match count {
            _ if let Some(words) = &self.hits_for => t!("Closest matches for \"%{words}\"", words = words),
            200.. => t!("First 200 matches"),
            1 => t!("1 match"),
            n => t!("%{count} matches", count = n),
        };
        v_flex()
            .size_full()
            .px(px(LIST_PAD))
            .pt_2()
            .child(self.found_header(title.into(), cx))
            .child(list(self.hit_rows.clone(), cx.processor(|this, ix, _, cx| this.render_verse_hit(ix, cx))).flex_1())
    }

    fn render_verse_hit(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = self.verse_hits.get(ix) else { return div().into_any_element() };
        let verse = v.clone();
        let reference = format!("{} {}:{}", self.book_name(v.book), v.chapter, v.label());
        let is_open = self.chapter.as_ref().is_some_and(|c| {
            (c.reference.book, c.reference.chapter, c.reference.verse_start) == (v.book, v.chapter, Some(v.verse))
        });
        let name = SharedString::from(reference.clone());
        let (key, menu) = (("hit", ix as u64), add_menu(cx.entity().downgrade(), v.book, v.chapter, Some(v.verse)));
        let row = parts::list_row(v_flex().id(key), is_open, cx)
            .py(px(9.))
            .aria_label(reference.clone())
            .child(
                div().text_size(scaled(13.)).font_bold().truncate().child(reference),
            )
            .child(div().text_xs().text_color(crate::look::secondary(is_open, cx)).line_clamp(2).text_ellipsis().child(v.text.clone()))
            .on_click(cx.listener(move |this, _, window, cx| this.open_verse(&verse, window, cx)));
        let row = self.with_menu(row, (key, name), is_open, None, menu, cx);
        // A list row is laid out on its own: as wide as the list, the column's gap as its padding.
        div().w_full().pt_0p5().child(row).into_any_element()
    }
}

fn add_menu(
    entity: WeakEntity<Operator>,
    book: u32,
    chapter: u32,
    verse: Option<u32>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static {
    move |menu, _, _| {
        let entity = entity.clone();
        menu.item(PopupMenuItem::new(t!("Add to service")).on_click(move |_, window, cx| {
            _ = entity.update(cx, |this, cx| {
                if let Some(item) = this.passage(&Reference { book, chapter, verse_start: verse, ..Reference::default() }) {
                    this.add_to_service(item, window, cx);
                }
            });
        }))
    }
}

fn grid_cell(id: impl Into<ElementId>, label: String, active: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .role(Role::Button)
        .min_w_0()
        .h(scaled(42.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(13.))
        .text_sm()
        .font_semibold()
        .cursor_pointer()
        .bg(if active { theme.primary } else { theme.secondary })
        .text_color(if active { theme.primary_foreground } else { theme.secondary_foreground })
        .hover(|d| d.bg(if active { theme.primary_hover } else { theme.secondary_hover }))
        .child(label)
}

pub(super) fn versions(primary: &str, second: Option<&str>) -> String {
    second.map_or(primary.to_string(), |second| format!("{primary} / {second}"))
}

fn with_second(text: Option<&String>, second: Option<&String>) -> String {
    match (text, second) {
        (Some(text), Some(second)) => format!("{text}\n{SECONDARY}{second}"),
        (Some(text), None) => text.clone(),
        (None, second) => second.map_or(String::new(), |second| format!("{SECONDARY}{second}")),
    }
}

fn superscript(v: &Verse) -> String {
    let raise = |c: char| match c.to_digit(10) {
        Some(d) => "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().nth(d as usize).unwrap_or(c),
        None => '⁻',
    };
    v.label().chars().map(raise).collect()
}

fn not_there(book: &str, r: &Reference, verses: &[Verse]) -> Option<String> {
    let (chapter, verse) = r.missing(verses)?;
    Some(if verses.is_empty() {
        t!("That chapter isn't in this Bible").into()
    } else {
        t!("%{place} has no verse %{verse}", place = format!("{book} {chapter}"), verse = verse).into()
    })
}

fn opening_words(book: &str, r: &Reference, verses: &[Verse]) -> Result<String, String> {
    if let Some(missing) = not_there(book, r, verses) {
        return Err(missing);
    }
    let verse = verses.get(merged_range(verses, r).map_or(0, |m| m.start));
    Ok(verse.map_or(String::new(), |v| super::palette::excerpt(&v.text.replace('\n', " "), 70)))
}

/// Indices of the verses `r` names, from its first part to its last, in `verses` (`Db::passage_verses`), shown
/// together. None for a whole chapter.
pub(super) fn merged_range(verses: &[Verse], r: &Reference) -> Option<Range<usize>> {
    let start = r.verse_start?;
    let first = verses.iter().position(|v| v.chapter == r.chapter && v.last >= start)?;
    let (chapter, _, end) = r.parts().last()?;
    let last = verses.iter().rposition(|v| v.chapter == chapter && v.verse <= end).unwrap_or(first).max(first);
    Some(first..last + 1)
}

pub(super) fn slide_with_verse(slides: &[SlideItem], verse_ix: usize) -> Option<usize> {
    slides.iter().position(|s| s.verses.as_ref().is_some_and(|r| r.contains(&verse_ix)))
}

/// One slide per verse, except `merged`, where each part of the reference flows onto as few slides as fit
/// MAX_SLIDE_CHARS. Single verses longer than that are split. With `second`, each verse has those
/// of it that hold any of its numbers under it, and both count towards MAX_SLIDE_CHARS: merged verses take a line pair each, a long pair splits both halves.
pub(super) fn chapter_slides(ch: &Chapter, version: &str) -> Vec<SlideItem> {
    let (verses, r, book) = (&ch.verses, &ch.reference, &ch.book_name);
    let second = ch.second.as_ref().map(|s| &s.1);
    // Verses pair by number: a translation numbered differently (e.g. Psalm titles as verse 1) pairs off by one.
    // A verse that joins two has both of the other translation's under it, and one the other translation joins has
    // the joined verse, unless `before`, the verse above it on its slide, has it already.
    let other = |v: &Verse, before: Option<&Verse>| {
        let under = |w: &&Verse| {
            w.chapter == v.chapter && w.verse <= v.last && w.last >= v.verse && before.is_none_or(|b| w.verse > b.last)
        };
        let texts: Vec<&str> = second?.iter().filter(under).map(|w| w.text.as_str()).collect();
        (!texts.is_empty()).then(|| texts.join(" "))
    };
    let len = |v: &Verse, before: Option<&Verse>| v.text.chars().count() + other(v, before).map_or(0, |t| t.chars().count());
    let caption = |first: &Verse, last: &Verse| -> SharedString {
        format!("{book} {}:{} ({version})", first.chapter, bible::numbers(first.verse, last.last)).into()
    };
    let chapters = r.last_chapter() != r.chapter;
    let label = |first: &Verse, last: &Verse| {
        let numbers = bible::numbers(first.verse, last.last);
        if chapters { format!("{}:{numbers}", first.chapter) } else { numbers }
    };
    let mut slides = vec![];
    let mut i = 0;
    while i < verses.len() {
        let part = |i: usize| ch.merged.as_ref().filter(|m| m.contains(&i)).and_then(|_| r.part_of(&verses[i]));
        let end = part(i).map_or(i + 1, |p| (i + 1..verses.len()).find(|&j| part(j) != Some(p)).unwrap_or(verses.len()));
        if end > i + 1 {
            // Greedily fill each slide, always taking at least one verse.
            let mut start = i;
            let run = end;
            while start < run {
                let mut end = start + 1;
                let mut chars = len(&verses[start], None);
                while end < run {
                    chars += len(&verses[end], Some(&verses[end - 1]));
                    if chars > MAX_SLIDE_CHARS {
                        break;
                    }
                    end += 1;
                }
                let part = &verses[start..end];
                let (first, last) = (&part[0], &part[part.len() - 1]);
                slides.push(SlideItem {
                    label: label(first, last).into(),
                    text: part
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            let before = i.checked_sub(1).map(|i| &part[i]);
                            with_second(Some(&format!("{} {}", superscript(v), v.text)), other(v, before).as_ref())
                        })
                        .collect::<Vec<_>>()
                        .join(if second.is_some() { "\n" } else { " " })
                        .into(),
                    caption: caption(first, last),
                    verses: Some(start..end),
                    chords: "".into(),
                });
                start = end;
            }
            i = run;
            continue;
        }
        let v = &verses[i];
        let parts = match other(v, None) {
            None => bible::split_text(&v.text, MAX_SLIDE_CHARS),
            Some(other) => {
                let k = len(v, None).div_ceil(MAX_SLIDE_CHARS).max(1);
                let split = |t: &str| bible::split_text(t, t.chars().count().div_ceil(k));
                let (a, b) = (split(&v.text), split(&other));
                (0..a.len().max(b.len())).map(|j| with_second(a.get(j), b.get(j))).collect()
            }
        };
        let n = parts.len();
        for (k, part) in parts.into_iter().enumerate() {
            slides.push(SlideItem {
                label: if n == 1 { label(v, v) } else { format!("{} ({}/{n})", label(v, v), k + 1) }.into(),
                text: part.into(),
                caption: caption(v, v),
                verses: Some(i..i + 1),
                chords: "".into(),
            });
        }
        i += 1;
    }
    slides
}

#[cfg(test)]
mod tests {
    use super::{Asked, Chapter, Duration, Instant, Range, Reference, SECONDARY, SlideItem, Verse, merged_range, opening_words, superscript};

    fn verses(lens: &[usize]) -> Vec<Verse> {
        words(lens, "a")
    }

    fn slides_of(
        verses: &[Verse],
        merged: Option<Range<usize>>,
        book: &str,
        version: &str,
        second: Option<&[Verse]>,
    ) -> Vec<SlideItem> {
        let mut ch = Chapter {
            bible: 1,
            reference: Reference { book: verses[0].book, chapter: verses[0].chapter, ..Reference::default() },
            book_name: book.into(),
            verses: verses.to_vec(),
            merged: None,
            second: second.map(|verses| (2, verses.to_vec())),
        };
        ch.merge(merged);
        super::chapter_slides(&ch, version)
    }

    fn words(lens: &[usize], word: &str) -> Vec<Verse> {
        lens.iter()
            .enumerate()
            .map(|(i, &n)| Verse { book: 43, chapter: 3, verse: i as u32 + 1, last: i as u32 + 1, text: format!("{word} ").repeat(n / 2).trim().into() })
            .collect()
    }

    #[test]
    fn a_guess_is_taken_by_an_enter_of_its_own() {
        let mut asked = Asked::now();
        let up_for = |asked: &mut Asked, ms| asked.since = Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
        // The press it came up with, held down however long.
        up_for(&mut asked, 5000);
        assert!(!asked.enter() && !asked.enter() && asked.again);
        // Let go, but pressed again before it could be read; and that press held until it could.
        up_for(&mut asked, 300);
        asked.let_go();
        assert!(!asked.enter());
        up_for(&mut asked, 700);
        assert!(!asked.enter());
        asked.let_go();
        assert!(asked.enter());

        // The first of two asks, also when a key let go before it had armed it.
        let mut asked = Asked::now();
        up_for(&mut asked, 700);
        asked.let_go();
        assert!(!asked.second_enter() && asked.again);
        asked.let_go();
        assert!(asked.second_enter());
    }

    #[test]
    fn second_translation_pairs_each_verse() {
        let m = SECONDARY;
        let (kjv, adb) = (words(&[80, 80, 80, 900], "a"), words(&[80, 80, 80, 300], "b"));
        let adb: Vec<Verse> = adb.into_iter().filter(|v| v.verse != 3).collect();
        let slides = slides_of(&kjv, None, "John", "KJV / ADB", Some(&adb));
        assert_eq!(slides[0].text.as_ref(), format!("{}\n{m}{}", kjv[0].text, adb[0].text));
        assert_eq!(slides[0].caption.as_ref(), "John 3:1 (KJV / ADB)");
        assert_eq!(slides[2].text.as_ref(), kjv[2].text);
        let long: Vec<_> = slides.iter().filter(|s| s.verses == Some(3..4)).collect();
        assert_eq!(long.len(), 4);
        assert!(long.iter().all(|s| s.text.starts_with('a') && s.text.contains(&format!("\n{m}b"))));
        assert!(long[0].label.ends_with("(1/4)"));
        let merged = slides_of(&kjv[..3], Some(0..3), "John", "KJV / ADB", Some(&adb));
        let labels: Vec<_> = merged.iter().map(|s| s.label.to_string()).collect();
        assert_eq!(labels, ["1–2", "3"]);
        let b = &adb[0].text;
        assert_eq!(merged[0].text.as_ref(), format!("¹ {}\n{m}{b}\n² {}\n{m}{b}", kjv[0].text, kjv[1].text));
        let alone = slides_of(&kjv[..3], Some(0..3), "John", "KJV", None);
        assert_eq!(alone[0].text.as_ref(), format!("¹ {} ² {} ³ {}", kjv[0].text, kjv[1].text, kjv[2].text));
    }

    #[test]
    fn a_typed_reference_says_its_first_words_or_what_is_missing() {
        let mut verses = verses(&[10, 10, 10]);
        verses[1].text = "For God\nso loved".into();
        let words = |verse_start| {
            let r = Reference { book: 43, chapter: verses[0].chapter, verse_start, ..Reference::default() };
            opening_words("John", &r, &verses)
        };
        assert_eq!(words(Some(2)), Ok("For God so loved".to_string()));
        assert_eq!(words(None), Ok(verses[0].text.clone()));
        assert_eq!(words(Some(40)), Err(format!("John {} has no verse 40", verses[0].chapter)));
        let r = Reference { book: 43, chapter: 99, ..Reference::default() };
        assert_eq!(opening_words("John", &r, &[]), Err("That chapter isn't in this Bible".to_string()));
    }

    #[test]
    fn single_verses_and_merged_range() {
        let vs = verses(&[100, 100, 100, 100, 100]);
        let slides = slides_of(&vs, Some(1..4), "John", "KJV", None);
        // 1, then 2–4 flows as 2–4 (300 chars fit), then 5.
        let labels: Vec<_> = slides.iter().map(|s| s.label.to_string()).collect();
        assert_eq!(labels, ["1", "2–4", "5"]);
        assert_eq!(slides[1].caption.as_ref(), "John 3:2–4 (KJV)");
        assert!(slides[1].text.starts_with("² "));
        assert_eq!(slides[1].verses, Some(1..4));
    }

    #[test]
    fn merged_range_flows_onto_more_slides() {
        let vs = verses(&[200, 200, 200]);
        let slides = slides_of(&vs, Some(0..3), "John", "KJV", None);
        let labels: Vec<_> = slides.iter().map(|s| s.label.to_string()).collect();
        assert_eq!(labels, ["1", "2", "3"]);
        assert!(slides.iter().all(|s| s.text.starts_with(|c: char| "¹²³".contains(c))));
    }

    #[test]
    fn long_single_verse_splits() {
        let vs = verses(&[900]);
        let slides = slides_of(&vs, None, "Esther", "KJV", None);
        assert!(slides.len() >= 3);
        assert!(slides[0].label.ends_with(&format!("/{})", slides.len())));
        assert!(slides.iter().all(|s| s.caption.as_ref() == "Esther 3:1 (KJV)"));
    }

    #[test]
    fn joined_verses_are_found_by_every_number_they_hold() {
        let v = |verse, last| Verse { book: 1, chapter: 1, verse, last, text: format!("text {verse}") };
        // 2 and 3 are one verse, 5 isn't in this translation, and 6 and 7 end the chapter as one.
        let vs = [v(1, 1), v(2, 3), v(4, 4), v(6, 7)];
        let found = |start, end| {
            merged_range(&vs, &Reference { book: 1, chapter: 1, verse_start: Some(start), verse_end: end, ..Reference::default() })
        };
        assert_eq!([found(2, None), found(3, None), found(7, None)], [Some(1..2), Some(1..2), Some(3..4)]);
        assert_eq!([found(3, Some(4)), found(1, Some(2)), found(8, None)], [Some(1..3), Some(0..2), None]);
        let slides = slides_of(&vs, found(3, None), "Gen", "T", None);
        assert_eq!((slides[1].label.as_ref(), slides[1].caption.as_ref()), ("2–3", "Gen 1:2–3 (T)"));
        let slides = slides_of(&vs, found(1, Some(3)), "Gen", "T", None);
        assert_eq!((slides[0].label.as_ref(), slides[0].text.as_ref()), ("1–3", "¹ text 1 ²⁻³ text 2"));
        let slides = slides_of(&vs, None, "Gen", "T / U", Some(&[v(2, 2), v(3, 3)]));
        assert_eq!(slides[1].text.as_ref(), format!("text 2\n{SECONDARY}text 2 text 3"));
    }

    #[test]
    fn a_verse_joined_in_the_second_translation_is_under_each_it_holds() {
        let v = |verse, last| Verse { book: 1, chapter: 1, verse, last, text: format!("text {verse}") };
        let m = SECONDARY;
        let (first, second) = ([v(16, 16), v(17, 17), v(18, 18), v(19, 20)], [v(16, 16), v(17, 18), v(20, 21)]);
        let slides = slides_of(&first, None, "Gen", "T / U", Some(&second));
        let texts: Vec<_> = slides.iter().map(|s| s.text.to_string()).collect();
        assert_eq!(texts[1..], [format!("text 17\n{m}text 17"), format!("text 18\n{m}text 17"), format!("text 19\n{m}text 20")]);
        let slides = slides_of(&first, Some(0..4), "Gen", "T / U", Some(&second));
        let expected = format!("¹⁶ text 16\n{m}text 16\n¹⁷ text 17\n{m}text 17\n¹⁸ text 18\n¹⁹⁻²⁰ text 19\n{m}text 20");
        assert_eq!((slides.len(), slides[0].text.as_ref()), (1, expected.as_str()));
        // On two slides, each has it: a slide never shows a verse without the translation it names.
        let long = |verse| Verse { text: "a".repeat(200), ..v(verse, verse) };
        let slides = slides_of(&[long(17), long(18)], Some(0..2), "Gen", "T / U", Some(&second));
        assert_eq!(slides.len(), 2);
        assert!(slides.iter().all(|s| s.text.ends_with(&format!("\n{m}text 17"))), "{:?}", slides[1].text);
    }

    /// `input` loaded from John 3 (36 verses) and 4 (5), as slides: label, caption and text.
    fn loaded(input: &str, text: impl Fn(u32, u32) -> String, second: Option<Vec<Verse>>) -> Vec<(String, String, String)> {
        let books = [crate::bible::Book { number: 43, name: "John".into() }];
        let reference = crate::bible::parse_reference(input, &books).unwrap();
        let verse = |chapter, verse| Verse { book: 43, chapter, verse, last: verse, text: text(chapter, verse) };
        let bible = crate::bible::ParsedBible {
            name: "T".into(),
            copyright: String::new(),
            books: books.to_vec(),
            verses: (1..=36).map(|v| verse(3, v)).chain((1..=5).map(|v| verse(4, v))).collect(),
        };
        let db = crate::db::Db::open_in_memory().unwrap();
        let id = db.import_bible(&bible).unwrap();
        let verses = db.passage_verses(id, &reference).unwrap();
        let merged = merged_range(&verses, &reference);
        let second = second.map(|s| (2, s));
        let mut ch = Chapter { bible: id, reference, book_name: "John".into(), verses, merged: None, second };
        ch.merge(merged);
        let slides = super::chapter_slides(&ch, "T");
        let m = ch.merged.unwrap();
        let shown = slides.into_iter().filter(|s| m.contains(&s.verses.as_ref().unwrap().start));
        shown.map(|s| (s.label.to_string(), s.caption.to_string(), s.text.to_string())).collect()
    }

    #[test]
    fn each_part_of_a_list_starts_a_slide() {
        let short = |c, v| format!("text {c}:{v}");
        let slides = |input| loaded(input, short, None);
        let row = |label: &str, caption: &str, text: &str| (label.to_string(), format!("John {caption} (T)"), text.to_string());
        assert_eq!(slides("jn 3:16,18"), [row("16", "3:16", "text 3:16"), row("18", "3:18", "text 3:18")]);
        assert_eq!(slides("jn 3:16,17").len(), 2);
        assert_eq!(slides("jn 3:16-17, 20"), [row("16–17", "3:16–17", "¹⁶ text 3:16 ¹⁷ text 3:17"), row("20", "3:20", "text 3:20")]);
        assert_eq!(slides("jn 3:35-4:2"), [
            row("3:35–36", "3:35–36", "³⁵ text 3:35 ³⁶ text 3:36"),
            row("4:1–2", "4:1–2", "¹ text 4:1 ² text 4:2"),
        ]);
        let long = |_, v| if v == 18 { "word ".repeat(150) } else { short(3, v) };
        let labels: Vec<String> = loaded("jn 3:16,18", long, None).into_iter().map(|s| s.0).collect();
        assert_eq!(labels, ["16", "18 (1/3)", "18 (2/3)", "18 (3/3)"]);
    }

    #[test]
    fn a_second_translation_pairs_by_chapter_and_verse() {
        let m = SECONDARY;
        let verse = |chapter, verse| Verse { book: 43, chapter, verse, last: verse, text: format!("otro {chapter}:{verse}") };
        let second = (1..=36).map(|v| verse(3, v)).chain((1..=5).map(|v| verse(4, v))).collect();
        let texts: Vec<String> = loaded("jn 3:1; 4:1", |c, v| format!("text {c}:{v}"), Some(second)).into_iter().map(|s| s.2).collect();
        assert_eq!(texts, [format!("text 3:1\n{m}otro 3:1"), format!("text 4:1\n{m}otro 4:1")]);
    }

    #[test]
    fn superscripts() {
        let raised = |verse, last| superscript(&Verse { book: 1, chapter: 1, verse, last, text: String::new() });
        assert_eq!((raised(16, 16), raised(120, 120)), ("¹⁶".into(), "¹²⁰".into()));
        assert_eq!(raised(17, 18), "¹⁷⁻¹⁸");
    }
}
