use super::*;
use crate::command_url::UrlCommand;
use crate::remote::command::{Answer, Command, Refusal, Timer, To};
use crate::remote::{self, Asked, Counts, Server, Status, wire};
use futures::StreamExt as _;

actions!(operator, [ConnectDevices]);

const UNDOS: usize = 8;

#[derive(Default)]
pub(super) struct RemoteServer {
    /// The settings it was started with: `Some(port typed)` while on. A failed start is kept too, so an unrelated
    /// change of the prefs doesn't try again.
    choice: Option<Option<u16>>,
    feed: Option<Entity<RemoteFeed>>,
    /// While a phone's command runs: Some, and true once it met the unsaved-edits prompt (`unless_unsaved`).
    pub(super) asking: Option<bool>,
    /// Removals from phones, by the number their answer gave, for Undo on the phone.
    undos: Vec<(u32, service::Undo)>,
    removals: u32,
    kept: std::cell::RefCell<Kept>,
}

/// Each event kept with the inputs it was made from, so a refresh that changed none of them doesn't make it again.
/// Inputs are compared by content, never by address.
#[derive(Default)]
pub(super) struct Kept {
    slides: Option<(SlidesFrom, u32, Rc<str>)>,
    service: Option<(ServiceFrom, u32, Rc<str>)>,
    song: Option<(SongFrom, u32, Rc<str>)>,
}

type SlidesFrom = (SharedString, SharedString, Vec<(SharedString, SharedString)>);
type SongFrom = (i32, String, Vec<(SharedString, SharedString, SharedString)>);
type RowFrom = (i64, SharedString, SharedString, std::mem::Discriminant<Item>, bool);
type ServiceFrom = (Option<i64>, String, Option<i64>, Vec<RowFrom>);

fn row_from(e: &service::Entry) -> RowFrom {
    (e.id, e.label.clone(), e.detail.clone(), std::mem::discriminant(&e.item), e.available)
}

/// Publishes event `name`, and says so, unless it is what `sent` says was sent last (or empty, an error).
fn send(sent: &mut Vec<(&'static str, Rc<str>)>, server: &Server, name: &'static str, json: Rc<str>) -> bool {
    if json.is_empty() {
        return false;
    }
    match sent.iter_mut().find(|(n, _)| *n == name) {
        Some((_, was)) if *was == json => return false,
        Some((_, was)) => *was = json.clone(),
        None => sent.push((name, json.clone())),
    }
    server.publish(name, json.to_string());
    true
}

/// `value` as JSON; an error (none is expected) is logged and sent as nothing.
fn json(name: &str, value: &impl serde::Serialize) -> Rc<str> {
    serde_json::to_string(value).inspect_err(|e| log::error!("can't send {name}: {e}")).unwrap_or_default().into()
}

impl Operator {
    /// The first start makes the PIN.
    pub(super) fn sync_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = self.prefs.read(cx);
        let (choice, pin, words) = (prefs.remote.then_some(prefs.remote_port), prefs.remote_pin.clone(), prefs.remote_words);
        if choice.is_some() && pin.is_empty() {
            let pin = remote::guard::new_pin();
            if self.report(self.db.set_setting("remote_pin", &pin), window, cx).is_some() {
                // Observed: this runs again with the PIN.
                self.prefs.update(cx, |p, cx| {
                    p.remote_pin = pin;
                    cx.notify();
                });
            }
            return;
        }
        if choice == self.remote.choice {
            if let Some(feed) = &self.remote.feed {
                feed.update(cx, |feed, cx| {
                    feed.pin(pin);
                    feed.words(words);
                    feed.soon(cx);
                });
            }
            return;
        }
        // Stopped now, not when GPUI releases the entity: a restart takes its port again.
        if let Some(feed) = self.remote.feed.take() {
            feed.update(cx, |feed, _| feed.server = None);
        }
        self.remote.choice = choice;
        let status = match choice {
            None => Status::default(),
            Some(port) => {
                let qa = crate::qa::on();
                let (tell, counts) = futures::channel::mpsc::unbounded();
                let (ask, asks) = futures::channel::mpsc::unbounded();
                let started = remote::bind(&remote::ports(port, qa), qa)
                    .and_then(|listener| Server::start(listener, self.db.file(), pin.clone(), tell, ask).map_err(|e| e.to_string()));
                match started {
                    Ok(server) => {
                        let port = server.port();
                        server.set_words(words);
                        let answers = self.answer_phones(asks, window, cx);
                        let (operator, live) = (cx.entity(), self.live.clone());
                        let feed = cx.new(|cx| RemoteFeed::new(&operator, &live, server, (pin, words), counts, answers, cx));
                        self.remote.feed = Some(feed);
                        Status { port: Some(port), ..Status::default() }
                    }
                    Err(error) => Status { error: Some(error), ..Status::default() },
                }
            }
        };
        cx.set_global(status);
        cx.notify();
    }

    fn answer_phones(
        &self,
        mut asks: futures::channel::mpsc::UnboundedReceiver<Asked>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(asked) = asks.next().await {
                // The phone was told `busy` already: a press from seconds ago must not land now.
                if asked.at.elapsed() > remote::ANSWER_TIMEOUT {
                    continue;
                }
                // Answered inside the update, before its effects run: the observers (the screens' and phones' events
                // gathered and sent, among others) would otherwise hold the answer back after the screen changed.
                let ran = this.update_in(cx, |this, window, cx| {
                    _ = asked.answer.send(this.remote_command(asked.command, window, cx));
                });
                if ran.is_err() {
                    break;
                }
            }
        })
    }

    pub(super) fn remote_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> Answer {
        if command.shows() && self.output_locked {
            return Err(Refusal::Locked);
        }
        self.remote.asking = Some(false);
        let answer = self.run_phone_command(command, window, cx);
        match (self.remote.asking.take(), answer) {
            (Some(true), Ok(_)) => Err(Refusal::Waiting),
            (_, answer) => answer,
        }
    }

    fn run_phone_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> Answer {
        use Command::*;
        match command {
            Captions => {
                let was = self.layers(cx).captions.is_some();
                self.run_command(UrlCommand::Captions, window, cx);
                // Turning on can fail at once (no speech on this system, no permission): the computer says why.
                if !was && self.layers(cx).captions.is_none() {
                    return Err(Refusal::NoCaptions);
                }
            }
            Hello | Next | Previous | First | Last | Black | Clear | Logo | NextItem | PreviousItem
            | Overlay => {
                if let Some(url) = command.url() {
                    self.run_command(url, window, cx);
                }
            }
            Slide { index, token } => {
                if token != self.kept_slides().0 || index >= self.slides.len() {
                    return Err(Refusal::Stale);
                }
                self.show(index, cx);
            }
            Load { id, version } => {
                let ix = self.phone_entry(id, version)?;
                let n = service::item_numbers(&self.service)[ix].ok_or(Refusal::NotFound)?;
                self.run_command(UrlCommand::Item(n), window, cx);
            }
            Move { id, by, version } => {
                let ix = self.phone_entry(id, version)?;
                let name = self.service[ix].label.clone();
                // The computer's selection stays: its Remove is about that item.
                let selected = self.service_sel;
                self.shift_item(id, by.into(), window, cx);
                self.service_sel = selected;
                let note = Notice::info(t!("A phone moved \"%{name}\"", name = name)).id::<PhoneMoved>();
                note.show(window, cx);
            }
            Remove { id, version } => {
                let ix = self.phone_entry(id, version)?;
                // The computer's selection stays, none included: its own Remove must not take the next row along.
                let selected = self.service_sel;
                let undo = self.remove_at(ix, tk!("A phone removed \"%{name}\""), window, cx).ok_or(Refusal::NotFound)?;
                if selected != Some(id) {
                    self.service_sel = selected;
                }
                self.remote.removals += 1;
                let removal = self.remote.removals;
                self.remote.undos.push((removal, undo));
                if self.remote.undos.len() > UNDOS {
                    self.remote.undos.remove(0);
                }
                return Ok(Some(serde_json::json!({ "removal": removal })));
            }
            Undo { removal } => {
                let at = self.remote.undos.iter().position(|(n, _)| *n == removal).ok_or(Refusal::NotFound)?;
                let (_, undo) = self.remote.undos.remove(at);
                // Pressed on the computer already: it is back.
                let selected = self.service_sel;
                if !self.undo_removal(&undo, window, cx) {
                    return Err(Refusal::NotFound);
                }
                self.service_sel = selected;
            }
            // Here only for a library without a file (tests): else the server's thread answers them itself.
            Books { .. } | FindVerses { .. } | FindSongs { .. } => return remote::search::run(&self.db, &command),
            Passage { bible, book, chapter, start, end, more, to } => {
                // The phone has the new translation from its stream.
                if self.bibles.get(self.bible_ix).map(|b| b.0) != Some(bible) {
                    return Err(Refusal::Stale);
                }
                let r = crate::bible::Reference { book, chapter, verse_start: start, verse_end: end, more };
                let verses = self.db.passage_verses(bible, &r).inspect_err(|e| log::error!("a phone's passage: {e:#}"));
                if !verses.is_ok_and(|verses| r.missing(&verses).is_none()) {
                    return Err(Refusal::NotFound);
                }
                if to == To::Add {
                    let item = self.passage(&r).ok_or(Refusal::NotFound)?;
                    return self.phone_adds(item, window, cx);
                }
                self.cue_passage(r, false, window, cx);
                if self.remote.asking == Some(true) {
                    return Ok(None);
                }
                let loaded = self.chapter.as_ref().is_some_and(|c| (c.bible, c.reference.book, c.reference.chapter) == (bible, book, chapter));
                if !loaded {
                    return Err(Refusal::NotFound);
                }
                if let Some(cue) = self.cue.filter(|_| to == To::Show) {
                    self.show(cue, cx);
                }
            }
            Song { id, to } => {
                let song = self.db.song(id).inspect_err(|e| log::error!("a phone's song: {e:#}")).ok().flatten();
                let song = song.ok_or(Refusal::NotFound)?;
                if to == To::Add {
                    return self.phone_adds(Item::song(song.id, song.title.clone()), window, cx);
                }
                self.cue_song(song, None, false, window, cx);
                // Behind the unsaved-edits prompt it only loads, once the operator answers: never shown later.
                if to == To::Show && self.remote.asking == Some(false) && !self.slides.is_empty() {
                    self.show(0, cx);
                }
            }
            MoreVerse => {
                let on_verse = self.live_ix.and_then(|ix| self.slides.get(ix)).is_some_and(|s| s.verses.is_some());
                if self.chapter.is_none() || !on_verse {
                    return Err(Refusal::NotFound);
                }
                self.extend_passage(false, cx);
            }
            Translation { bible } => {
                // As the translation menu does, so the Bible tab follows.
                self.bibles.iter().find(|b| b.0 == bible).ok_or(Refusal::NotFound)?;
                self.reload_bibles(Some(bible), window, cx);
            }

            StartTimer { timer } => self.run_timer(timer == Timer::Sermon, true, cx),
            PauseTimer { timer } => self.run_timer(timer == Timer::Sermon, false, cx),
            ResetTimer { timer } => self.reset_timer(timer == Timer::Sermon, cx),
            StageMessage { text } => self.send_stage_message(&text, cx),
            ItemTheme { id, version, theme } => {
                self.phone_entry(id, version)?;
                // Another item is loaded now, or one with no theme of its own: the phone has the new state.
                self.phone_item_theme().filter(|&(loaded, _)| loaded == id).ok_or(Refusal::Stale)?;
                let name = match theme {
                    Some(theme) => self.theme_name(theme, cx)?,
                    None => self.own_theme_label(cx),
                };
                // The item's own choice, as the computer's theme menu and item editor make it; `choose_theme` would
                // save the library song itself.
                if self.song.is_some() {
                    self.choose_song_item_theme(theme, window, cx);
                } else {
                    self.choose_item_theme(theme, window, cx);
                }
                let item = self.item_title.to_string();
                let note = t!("A phone set the theme for \"%{item}\" to \"%{theme}\"", item = item, theme = name);
                Notice::info(note).id::<PhoneMoved>().show(window, cx);
            }
            SongTheme { theme } => return self.phone_uses_theme("song_theme", theme, window, cx),
            BibleTheme { theme } => return self.phone_uses_theme("bible_theme", theme, window, cx),
        }
        Ok(None)
    }

    fn phone_uses_theme(&mut self, key: &str, id: i64, window: &mut Window, cx: &mut Context<Self>) -> Answer {
        let name = self.theme_name(id, cx)?;
        let used = crate::library::use_theme(&self.db, &self.prefs, key, id, cx);
        self.report(used, window, cx).ok_or(Refusal::NotFound)?;
        let note = match key {
            "song_theme" => t!("A phone set the theme for songs to \"%{theme}\"", theme = name),
            _ => t!("A phone set the theme for Bible passages to \"%{theme}\"", theme = name),
        };
        Notice::info(note).id::<PhoneMoved>().show(window, cx);
        Ok(None)
    }

    fn theme_name(&self, id: i64, cx: &App) -> Result<String, Refusal> {
        let themes = &self.prefs.read(cx).themes;
        themes.iter().find(|t| t.id == id).map(|t| t.name.clone()).ok_or(Refusal::NotFound)
    }

    fn phone_item_theme(&self) -> Option<(i64, Option<i64>)> {
        let id = self.loaded_item.filter(|_| self.ix_of(self.loaded_item).is_some())?;
        Some((id, own_theme(self.song.is_some(), self.song_item.as_ref(), self.custom.as_ref())?))
    }

    fn own_theme_label(&self, cx: &App) -> String {
        if self.song.is_some() {
            return t!("The song's theme").into_owned();
        }
        let prefs = self.prefs.read(cx);
        t!("Song default: %{theme}", theme = theme::pick(&prefs.themes, &[prefs.song_theme]).name).into_owned()
    }

    fn phone_adds(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) -> Answer {
        let name = match &item {
            Item::Song { title, .. } => title.clone(),
            Item::Passage { label, .. } => label.clone(),
            _ => String::new(),
        };
        let selected = self.service_sel.take();
        let added = self.add_item(crate::db::ServiceItem::new(item), window, cx);
        self.service_sel = selected;
        added.ok_or(Refusal::NotFound)?;
        let note = Notice::info(t!("A phone added \"%{name}\"", name = name)).id::<PhoneMoved>();
        note.show(window, cx);
        Ok(Some(serde_json::json!({ "service": self.service_label() })))
    }

    fn phone_entry(&self, id: i64, version: u32) -> Result<usize, Refusal> {
        if self.kept_service().0 != version {
            return Err(Refusal::Stale);
        }
        self.service.iter().position(|e| e.id == id).ok_or(Refusal::NotFound)
    }

    /// `slides` comes before `live`, so a phone has the slides a position is about.
    fn phone_events(&self, cx: &App) -> Vec<(&'static str, Rc<str>)> {
        let (token, slides) = self.kept_slides();
        let live = wire::Live {
            token,
            live: self.live_ix,
            next: self.tagged_next().filter(|&ix| self.live_ix != Some(ix)),
            went_back: self.went_back(),
            item: self.live_item,
            up_next: self.marked_up_next().map(|ix| self.service[ix].id),
            resume: self.service_resume,
            locked: self.output_locked,
            off: self.off_air(cx),
            hidden: !self.output_shown(cx),
        };
        vec![
            ("slides", slides),
            ("live", json("live", &live)),
            ("service", self.kept_service().1),
            ("bible", json("bible", &self.bible_wire())),

            ("tools", json("tools", &self.tools_wire(cx))),
            ("themes", json("themes", &self.themes_wire(cx))),
        ]
    }

    fn kept_slides(&self) -> (u32, Rc<str>) {
        let (title, subtitle) = (&self.item_title, &self.item_subtitle);
        let mut kept = self.remote.kept.borrow_mut();
        let (token, made) = match &kept.slides {
            Some(((was_title, was_subtitle, slides), token, made))
                if was_title == title
                    && was_subtitle == subtitle
                    && slides.len() == self.slides.len()
                    && slides.iter().zip(&self.slides).all(|((label, text), s)| *label == s.label && *text == s.text) =>
            {
                (*token, made.clone())
            }
            _ => {
                let wire = slides_wire(title, subtitle, &self.slides);
                let from = self.slides.iter().map(|s| (s.label.clone(), s.text.clone())).collect();
                let made = json("slides", &wire);
                kept.slides = Some(((title.clone(), subtitle.clone(), from), wire.token, made.clone()));
                (wire.token, made)
            }
        };
        // Every debug run (the e2e scenarios) checks that nothing they are made from was left out.
        debug_assert_eq!(*made, *json("slides", &slides_wire(title, subtitle, &self.slides)));
        (token, made)
    }

    fn kept_song(&self, cx: &App) -> Option<((u32, usize), Rc<str>)> {
        let (slides, ix) = self.whole_song(cx)?;
        let song = self.item_on_screen().and_then(|on| on.song);
        let (transpose, key) = (self.stage_controls.transpose, song.map_or("", |s| s.key.as_str()));
        let mut kept = self.remote.kept.borrow_mut();
        let same = |(was_transpose, was_key, from): &SongFrom| {
            *was_transpose == transpose
                && was_key == key
                && from.len() == slides.len()
                && from.iter().zip(slides).all(|((label, text, chords), s)| *label == s.label && *text == s.text && *chords == s.chords)
        };
        if !kept.song.as_ref().is_some_and(|(from, ..)| same(from)) {
            let from = slides.iter().map(|s| (s.label.clone(), s.text.clone(), s.chords.clone())).collect();
            let chart = |s| self.slide_chart(s, song).map(|chart| self.wire_chart(&chart, song));
            let wire = wire::Song::new(slides.iter().map(|s| wire::SongSlide::new(&s.label, &s.text, chart(s))).collect());
            kept.song = Some(((transpose, key.to_string(), from), wire.token, json("song", &wire)));
        }
        kept.song.as_ref().map(|(_, token, made)| ((*token, ix), made.clone()))
    }

    fn kept_service(&self) -> (u32, Rc<str>) {
        let loaded = self.loaded_item.filter(|_| self.ix_of(self.loaded_item).is_some());
        let (id, name) = (self.service_id, self.service_label());
        let mut kept = self.remote.kept.borrow_mut();
        let (version, made) = match &kept.service {
            Some(((was_id, was_name, was_loaded, rows), version, made))
                if *was_id == id
                    && *was_name == name
                    && *was_loaded == loaded
                    && rows.len() == self.service.len()
                    && rows.iter().zip(&self.service).all(|(row, e)| *row == row_from(e)) =>
            {
                (*version, made.clone())
            }
            _ => {
                let wire = service_wire(id, name.clone(), loaded, &self.service);
                let rows = self.service.iter().map(row_from).collect();
                let made = json("service", &wire);
                kept.service = Some(((id, name.clone(), loaded, rows), wire.version, made.clone()));
                (wire.version, made)
            }
        };
        debug_assert_eq!(*made, *json("service", &service_wire(id, name, loaded, &self.service)));
        (version, made)
    }

    fn bible_wire(&self) -> serde_json::Value {
        let on_verse = self.live_ix.and_then(|ix| self.slides.get(ix)).is_some_and(|s| s.verses.is_some());
        serde_json::json!({
            "id": self.bibles.get(self.bible_ix).map(|b| b.0),
            "bibles": self.bibles,
            "passage": self.chapter.as_ref().map(|ch| crate::bible::reference_label(&ch.book_name, &ch.reference)),
            "more": self.chapter.is_some() && on_verse,
        })
    }

    fn tools_wire(&self, cx: &App) -> wire::Tools {
        let layers = self.layers(cx);
        wire::Tools {
            overlay: layers.overlay.is_some(),
            overlay_ready: self.prefs.read(cx).overlay.has_image(),
            captions: crate::platform::SPEECH.then_some(layers.captions.is_some()),
            presets: super::stage::MESSAGE_PRESETS.iter().map(|&p| t!(p).into_owned()).collect(),
            max_text: crate::remote::command::MAX_TEXT,
        }
    }

    fn themes_wire(&self, cx: &App) -> wire::Themes {
        let prefs = self.prefs.read(cx);
        let item = self.phone_item_theme().map(|(id, theme)| wire::ItemTheme {
            id,
            title: self.item_title.to_string(),
            theme: theme.filter(|&id| prefs.themes.iter().any(|t| t.id == id)),
            own: self.own_theme_label(cx),
        });
        wire::Themes {
            themes: prefs.themes.iter().map(|t| (t.id, t.name.clone())).collect(),
            song: theme::pick(&prefs.themes, &[prefs.song_theme]).id,
            bible: theme::pick(&prefs.themes, &[prefs.bible_theme]).id,
            item,
        }
    }
}

fn slides_wire(title: &SharedString, subtitle: &SharedString, slides: &[SlideItem]) -> wire::Slides {
    let short = |text: &str| {
        let text: String = text
            .lines()
            .filter(|line| !line.starts_with(crate::output::SECONDARY))
            .collect::<Vec<_>>()
            .join("\n");
        match text.char_indices().nth(160) {
            Some((at, _)) => format!("{}…", text[..at].trim_end()),
            None => text,
        }
    };
    let slides = slides.iter().map(|s| (s.label.to_string(), short(&s.text))).collect();
    wire::Slides::new(title.to_string(), subtitle.to_string(), slides)
}

fn service_wire(id: Option<i64>, name: String, loaded: Option<i64>, entries: &[service::Entry]) -> wire::Service {
    let numbers = service::item_numbers(entries);
    let rows = entries.iter().zip(numbers).map(|(e, number)| wire::Row {
        id: e.id,
        number,
        title: e.label.to_string(),
        detail: e.detail.to_string(),
        kind: match e.item {
            Item::Song { .. } => "song",
            Item::Passage { .. } => "passage",
            Item::Custom { .. } => "custom",
            Item::Countdown { .. } => "countdown",
            Item::Media { .. } => "media",
            Item::Header { .. } => "header",
            Item::Unknown(_) => "unknown",
        },
        available: e.available,
    });
    wire::Service::new(id, name, loaded, rows.collect())
}

/// The loaded item's own theme choice, if it may have one: a song loaded from the service (its item's, not the
/// song's), a custom slide or a countdown. A song from Songs has no service item; a passage or media none at all.
fn own_theme(song: bool, song_item: Option<&Item>, custom: Option<&Item>) -> Option<Option<i64>> {
    match (song, song_item, custom) {
        (true, Some(Item::Song { theme_id, .. }), _) => Some(*theme_id),
        (false, _, Some(item @ (Item::Custom { .. } | Item::Countdown { .. }))) => Some(service::item_theme(item)),
        _ => None,
    }
}

impl Operator {
    /// The words pages' only source, read by anybody on the network: whatever must be kept off them belongs here.
    /// Practice is not for the audience.
    fn pages_live(&self, cx: &App) -> Live {
        if self.practice.is_some() { Live::default() } else { self.live.read(cx).clone() }
    }

    /// `pages_live` for people's phones, which are empty while the output is hidden, unless the church wants otherwise.
    fn phones_live(&self, cx: &App) -> Live {
        match self.output_shown(cx) || self.prefs.read(cx).remote_words_hidden {
            true => self.pages_live(cx),
            false => Live::default(),
        }
    }

    fn phones_words(&self, cx: &App) -> wire::Words {
        let prefs = self.prefs.read(cx);
        wire::Words::for_phones(&self.phones_live(cx), prefs.remote_words_colors, &prefs.church_name)
    }

    /// `output_open`, without the windows themselves.
    fn output_shown(&self, cx: &App) -> bool {
        (0..self.outputs.len()).any(|i| self.shows_output(i, cx))
    }

    pub fn shows_output(&self, i: usize, cx: &App) -> bool {
        self.outputs.get(i).and_then(|w| w.handle).is_some_and(|handle| cx.windows().contains(&handle))
    }

    /// The audience sees this theme: at least its background.
    pub fn shows_theme(&self, id: i64, cx: &App) -> bool {
        let started = *self.live.read(cx) != Live::default();
        started && self.output_shown(cx) && self.qa_outputs(cx).any(|live| live.theme.id == id && !wire::hidden(live))
    }

    fn off_air(&self, cx: &App) -> Option<wire::Off> {
        let (live, prefs) = (self.live.read(cx), self.prefs.read(cx));
        let phones = prefs.remote_words && prefs.remote_words_hidden;
        match &self.over {
            _ if self.practice.is_some() => Some(wire::Off::Practice),
            _ if !phones && !self.output_shown(cx) => Some(wire::Off::Hidden),
            _ if live.black => Some(wire::Off::Black),
            _ if live.test_pattern => Some(wire::Off::Covered),
            Some(controls::Override::Logo { .. }) => Some(wire::Off::Logo),
            Some(_) => Some(wire::Off::Covered),
            None => self.cleared.then_some(wire::Off::Cleared),
        }
    }

    /// None when off, or hidden on the screen.
    fn pages_captions(&self, cx: &App) -> Option<String> {
        let live = self.phones_live(cx);
        let captions = live.layers.captions.as_ref().filter(|_| !wire::hidden(&live))?;
        Some(super::stage::caption_text(&captions.previous, &captions.current))
    }

    fn stream_words(&self, cx: &App) -> wire::Words {
        let prefs = self.prefs.read(cx);
        let looks = prefs.all_looks();
        let look = crate::outputs::find(&looks, crate::outputs::LOWER_THIRD);
        wire::Words::for_stream(&look.apply(&self.pages_live(cx), &prefs.themes))
    }
}

/// The notification of a phone's move: each replaces the one before.
struct PhoneMoved;

/// Readers' captions go out at most this often: each is a small write to every phone that asked, at speech rate.
const CAPTIONS_EVERY: Duration = Duration::from_millis(500);

/// Refreshes after every change of the operator or `Live`, and once a second for what changes by itself (the clock's
/// minute, a media file's position).
pub(super) struct RemoteFeed {
    operator: WeakEntity<Operator>,
    /// None once stopped.
    server: Option<Server>,
    pin: String,
    words: bool,
    sent: Option<wire::Stage>,
    sent_phone: Vec<(&'static str, Rc<str>)>,
    sent_screens: Vec<(&'static str, Rc<str>)>,
    sent_pages: Vec<(&'static str, Rc<str>)>,
    /// Readers' captions were sent less than `CAPTIONS_EVERY` ago: the newest go when it ends.
    captions_wait: Option<Task<()>>,
    /// `Status.readers` follows soon: a room joining at once redraws the operator's windows once a second, not 200 times.
    readers_wait: Option<Task<()>>,
    tick: Option<Task<()>>,
    due: bool,
    _subscriptions: [Subscription; 2],
    _counts: Task<()>,
    _answers: Task<()>,
}

impl RemoteFeed {
    fn new(
        operator: &Entity<Operator>,
        live: &Entity<Live>,
        server: Server,
        (pin, words): (String, bool),
        mut counts: futures::channel::mpsc::UnboundedReceiver<Counts>,
        answers: Task<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions =
            [cx.observe(operator, |this, _, cx| this.soon(cx)), cx.observe(live, |this, _, cx| this.soon(cx))];
        let counts = cx.spawn(async move |this, cx| {
            while let Some(counts) = counts.next().await {
                if this.update(cx, |this, cx| this.counted(counts, cx)).is_err() {
                    break;
                }
            }
        });
        let operator = operator.downgrade();
        Self {
            operator,
            server: Some(server),
            pin,
            words,
            sent: None,
            sent_phone: vec![],
            sent_screens: vec![],
            sent_pages: vec![],
            captions_wait: None,
            readers_wait: None,
            tick: None,
            due: false,
            _subscriptions: subscriptions,
            _counts: counts,
            _answers: answers,
        }
    }

    /// A refresh at the end of this effect cycle, once however many notified: showing a slide notifies both the
    /// operator and `Live`.
    fn soon(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.due, true) {
            return;
        }
        let feed = cx.entity().downgrade();
        cx.defer(move |cx| {
            _ = feed.update(cx, |feed, cx| {
                feed.due = false;
                feed.refresh(cx);
            });
        });
    }

    fn pin(&mut self, pin: String) {
        if let Some(server) = self.server.as_ref().filter(|_| pin != self.pin) {
            server.set_pin(pin.clone());
            self.pin = pin;
        }
    }

    fn words(&mut self, on: bool) {
        if let Some(server) = self.server.as_ref().filter(|_| on != self.words) {
            server.set_words(on);
            self.words = on;
        }
    }

    fn counted(&mut self, counts: Counts, cx: &mut Context<Self>) {
        // A count still on its way from a server just stopped must not land on the next one's status.
        if self.server.is_none() {
            return;
        }
        let (screens, phones) = (counts.screens + counts.streams, counts.phones);
        let status = cx.global::<Status>();
        let (devices, readers) = ((status.screens, status.phones) != (screens, phones), status.readers != counts.readers);
        if devices {
            cx.update_global::<Status, _>(|status, _| (status.screens, status.phones) = (screens, phones));
        }
        if readers && self.readers_wait.is_none() {
            self.readers_wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                _ = this.update(cx, |this, cx| {
                    this.readers_wait = None;
                    let Some(server) = &this.server else { return };
                    let readers = server.counts().readers;
                    cx.update_global::<Status, _>(|status, _| status.readers = readers);
                });
            }));
        }
        // The server forgot what it sent to those gone; the next to come gets it all again.
        if counts.phones == 0 {
            self.sent_phone.clear();
        }
        self.sent_pages.retain(|(name, _)| match *name {
            "words" => counts.readers > 0,
            "words_captions" => counts.captioned > 0,
            _ => counts.streams > 0,
        });
        if counts.screens == 0 {
            self.sent_screens.retain(|(name, _)| !remote::screens_only(name));
        }
        if counts.screens + counts.phones == 0 {
            (self.tick, self.sent) = (None, None);
            self.sent_screens.clear();
        } else if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(super::stage::until_next_second()).await;
                    if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
        self.refresh(cx);
    }

    /// Nothing is gathered for nobody.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        crate::qa::render("remote_feed", cx);
        let Some(counts) = self.server.as_ref().map(Server::counts) else { return };
        if counts.screens + counts.phones > 0 {
            self.refresh_stage(counts, cx);
        }
        // Last, so a room full of readers never holds back the stage or a phone's answer.
        if counts.readers + counts.streams > 0 {
            self.refresh_pages(counts, cx);
        }
    }

    fn refresh_pages(&mut self, counts: Counts, cx: &mut Context<Self>) {
        let (Some(server), Some(operator)) = (&self.server, self.operator.upgrade()) else { return };
        let operator = operator.read(cx);
        if counts.streams > 0 {
            send(&mut self.sent_pages, server, "stream", json("stream", &operator.stream_words(cx)));
        }
        if counts.readers > 0 {
            send(&mut self.sent_pages, server, "words", json("words", &operator.phones_words(cx)));
        }
        if counts.captioned == 0 {
            return;
        }
        let captions = operator.pages_captions(cx);
        if self.captions_wait.is_some() && captions.is_some() {
            return;
        }
        if send(&mut self.sent_pages, server, "words_captions", json("words_captions", &captions)) {
            self.captions_wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CAPTIONS_EVERY).await;
                _ = this.update(cx, |this, cx| {
                    this.captions_wait = None;
                    this.refresh(cx);
                });
            }));
        }
    }

    fn refresh_stage(&mut self, counts: Counts, cx: &mut Context<Self>) {
        let (Some(server), Some(operator)) = (&self.server, self.operator.upgrade()) else { return };
        let operator = operator.read(cx);
        let mut stage = operator.stage_wire(cx);
        // The time of day and the captions go as events of their own: a minute or a word doesn't send the slides.
        let clock = json("clock", &std::mem::take(&mut stage.clock));
        let captions = json("captions", &stage.captions.take());
        let note = json("note", &std::mem::take(&mut stage.note));
        if counts.screens > 0 {
            send(&mut self.sent_screens, server, "note", note);
        }
        // Before the stage, whose `at` names it.
        if let Some((at, song)) = operator.kept_song(cx).filter(|_| counts.screens > 0) {
            stage.at = Some(at);
            send(&mut self.sent_screens, server, "song", song);
        }
        let changed = match &self.sent {
            Some(sent) => {
                wire::steady(sent, &mut stage);
                *sent != stage
            }
            None => true,
        };
        if changed {
            match serde_json::to_string(&stage) {
                Ok(json) => server.publish("stage", json),
                Err(e) => log::error!("can't send the stage: {e}"),
            }
            self.sent = Some(stage);
        }
        send(&mut self.sent_screens, server, "clock", clock);
        send(&mut self.sent_screens, server, "captions", captions);
        if counts.phones == 0 {
            return;
        }
        for (name, json) in operator.phone_events(cx) {
            send(&mut self.sent_phone, server, name, json);
        }
    }
}

impl Operator {
    pub(super) fn qa_remote(state: &mut crate::qa::State, cx: &App) {
        let status = cx.try_global::<Status>().cloned().unwrap_or_default();
        state.remote_url = status.port.map(|port| format!("http://127.0.0.1:{port}"));
        state.remote_screens = status.screens;
        state.remote_phones = status.phones;
        state.remote_readers = status.readers;
    }
}

#[cfg(test)]
mod tests {
    use crate::db::Item;
    use crate::remote::server_tests::{next_event, phone_stream, serve, stream};

    #[test]
    fn only_a_service_song_custom_slide_or_countdown_has_its_own_theme() {
        let mut song = Item::song(1, "Joy".into());
        if let Item::Song { theme_id, .. } = &mut song {
            *theme_id = Some(3);
        }
        assert_eq!(super::own_theme(true, Some(&song), None), Some(Some(3)));
        assert_eq!(super::own_theme(true, Some(&Item::song(1, "Joy".into())), None), Some(None));
        let custom = Item::Custom { title: "Welcome".into(), text: "Hi".into(), theme_id: Some(2), advance: None };
        assert_eq!(super::own_theme(false, None, Some(&custom)), Some(Some(2)));
        let countdown = Item::Countdown { label: "Soon".into(), minutes: 5, until: None, theme_id: None };
        assert_eq!(super::own_theme(false, None, Some(&countdown)), Some(None));
        assert_eq!(super::own_theme(true, None, None), None);
        assert_eq!(super::own_theme(false, None, None), None);
        let media = Item::Media { ids: vec![1], name: "Sunrise".into(), fill: false, advance: None, repeat: false };
        assert_eq!(super::own_theme(false, None, Some(&media)), None);
    }

    #[test]
    fn the_slides_and_service_events_are_as_before() {
        let slide = |label: &'static str, text: &str| super::SlideItem {
            label: label.into(),
            text: text.to_string().into(),
            caption: "".into(),
            verses: None,
            chords: "".into(),
        };
        let long = "word ".repeat(40);
        let slides = [slide("Verse 1", "Amazing grace\n\u{1f}Sublime gracia\nhow sweet"), slide("", &long)];
        let wire = super::slides_wire(&"Amazing Grace".into(), &"John Newton".into(), &slides);
        let json = super::json("slides", &wire);
        assert_eq!(
            &*json,
            r#"{"token":2464479230,"title":"Amazing Grace","subtitle":"John Newton","slides":[["Verse 1","Amazing grace\nhow sweet"],["","word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word…"]]}"#
        );
        let entry = |id, label: &'static str, item| super::service::Entry {
            id,
            item,
            label: label.into(),
            detail: "".into(),
            available: true,
            note: String::new(),
            arrangements: vec![],
            translated: false,
            planned_minutes: None,
            band_note: String::new(),
            stage_layout: None,
        };
        let rows = [entry(1, "Worship", Item::Header { title: "Worship".into() }), entry(2, "Joy", Item::song(4, "Joy".into()))];
        let json = super::json("service", &super::service_wire(Some(3), "Sunday".into(), Some(2), &rows));
        assert_eq!(
            &*json,
            r#"{"version":2600508668,"name":"Sunday","loaded":2,"rows":[{"id":1,"number":null,"title":"Worship","detail":"","kind":"header","available":true},{"id":2,"number":1,"title":"Joy","detail":"","kind":"song","available":true}]}"#
        );
    }

    #[test]
    fn a_published_stage_reaches_a_screen() {
        let (server, _counts, _asks) = serve();
        let mut screen = stream(server.port());
        let stage = crate::remote::wire::Stage { layout: "lyrics", clock: "9:41".into(), ..Default::default() };
        server.publish("stage", serde_json::to_string(&stage).unwrap());
        let (name, data) = next_event(&mut screen);
        assert_eq!(name, "stage");
        let back: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!((back["layout"].as_str(), back.get("clock")), (Some("lyrics"), None));
    }

    #[test]
    fn the_phones_events_are_private() {
        let (server, _counts, _asks) = serve();
        let mut screen = stream(server.port());
        let mut phone = phone_stream(server.port());
        for name in ["slides", "live", "service", "tools", "themes"] {
            server.publish(name, "{}".into());
            assert_eq!(next_event(&mut phone).0, name);
        }
        server.publish("stage", "{}".into());
        assert_eq!(next_event(&mut screen).0, "stage");
    }
}
