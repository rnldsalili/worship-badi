//! Sermon Listener (⌘⇧L): the Mac's on-device speech recognizer listens to the preacher and the
//! Bible references they say queue up in the Listen tab, for the operator to load with one click.
//! Audio and transcripts stay in memory on this Mac: nothing is recorded, stored or sent. Loading
//! only cues, like Enter in the Bible field. Detection is in `crate::listener`. Captions (⌘⇧C) put
//! what is heard on the output as a layer ([layers](crate::layers::Captions)), in memory only.
use super::stage::time_of_day;
use super::*;
use crate::bible::{Reference, STANDARD_BOOKS};
use crate::layers::Captions;
use crate::listener::{self, BookNames, Queue, Transcript};
use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{FromSample, Sample as _, SampleFormat, SizedSample, StreamConfig};
use gpui_kit::component::speech::{AudioFormat, AudioInput, AudioSink, SpeechError, SpeechEvent, SpeechState};
use gpui_kit::component::speech::{SpeechStatus, SystemRecognizer};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Disableable;
use std::time::Duration;

actions!(operator, [ToggleListening, ShowListener, ToggleCaptions]);

/// The Listen tab's index among the library tabs.
pub(super) const TAB: usize = 3;
/// macOS ends a recognition request after about a minute: renew it at the first pause after this.
const RENEW_AFTER: Duration = Duration::from_secs(50);
/// Silence that counts as a pause.
const PAUSE: Duration = Duration::from_millis(1200);
/// A request that ends sooner than this counts towards giving up, and the next waits a little.
const FAST_END: Duration = Duration::from_secs(2);
const MAX_FAST_ENDS: u32 = 5;
/// Steps of the Listen tab's level bar.
const LEVELS: u8 = 10;
/// Recognized text kept of the previous request: the rolling transcript is two requests at most.
const KEEP_CHARS: usize = 2000;

pub(super) fn bind_keys(cx: &mut App) {
    // Absent where speech can't be recognized: the Listener's every entry point is hidden there.
    if !crate::platform::SPEECH {
        return;
    }
    // In `Operator`, so it works while a field has focus.
    cx.bind_keys([
        binding("secondary-shift-l", ToggleListening, Some("Operator"), cx),
        binding("secondary-shift-c", ToggleCaptions, Some("Operator"), cx),
    ]);
}

/// The palette's Listener rows (`palette_groups`): English keys, which the palette translates.
/// None where speech can't be recognized.
pub(super) fn palette_actions() -> Vec<(&'static str, Option<Box<dyn Action>>)> {
    if !crate::platform::SPEECH {
        return vec![];
    }
    vec![
        (tk!("Start/stop listening (Sermon Listener)"), Some(Box::new(ToggleListening))),
        (tk!("Captions on the output (on/off)"), Some(Box::new(ToggleCaptions))),
        (tk!("Listen tab"), Some(Box::new(ShowListener))),
    ]
}

/// Said wherever captions are turned on.
const CAPTIONS_TIP: &str = tk!("Captions: what the preacher says, on the output (⌘⇧C). Machine-made on this Mac, so \
                                they can be wrong; nothing is recorded.");

#[derive(Default)]
pub(super) struct Listener {
    /// The recognizer and its events, while listening. Off at launch; never starts by itself.
    speech: Option<(Entity<SpeechState>, [Subscription; 2])>,
    /// How loud the microphone is, as the Listen tab's bar shows it: 0 to `LEVELS`.
    level: u8,
    /// The language listened in, by name.
    language: SharedString,
    /// What the request before this one heard, so a reference spoken across the two is found.
    previous: String,
    /// What the running request has heard so far.
    current: String,
    queue: Queue,
    /// Queue entry Enter loads; else the newest.
    selected: Option<u64>,
    /// When the running request started, and when it last heard something.
    started: Option<Instant>,
    heard: Option<Instant>,
    fast_ends: u32,
    /// Book names to look for, and the Bible they came from.
    names: Option<(Option<i64>, BookNames)>,
    /// `previous` and `current` as `detect` reads them.
    transcript: Transcript,
    /// Renews the request at a pause.
    ticker: Option<Task<()>>,
}

impl Listener {
    pub(super) fn listening(&self) -> bool {
        self.speech.is_some()
    }
}

impl Operator {
    /// The handlers of this module's actions, on the operator's root element.
    pub(super) fn listener_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ToggleListening, window, cx| this.toggle_listening(window, cx)))
            .on_action(cx.listener(|this, _: &ShowListener, window, cx| this.set_tab(TAB, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleCaptions, window, cx| this.toggle_captions(window, cx)))
    }

    /// ⌘⇧L and the toolbar's Listen: starts or stops listening. Stopping takes captions down, so
    /// with captions up it goes through the output lock.
    fn toggle_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.listener.speech {
            Some(_) if self.layers(cx).captions.is_some() && self.locked_out(window, cx) => {}
            Some(_) => self.stop_listening(cx),
            None => self.start_listening(window, cx),
        }
    }

    /// ⌘⇧C, the Listen tab, ⌘K and `worshipbadi://captions`: captions on the output on or off.
    /// Turning them on starts listening if needed; they are never saved as on.
    pub(super) fn toggle_captions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        if self.layers(cx).captions.is_some() {
            return self.set_layers(cx, |l| l.captions = None);
        }
        if self.listener.speech.is_none() {
            self.start_listening(window, cx);
        }
        // Not listening still: `start_listening` said why.
        if self.listener.speech.is_some() {
            let captions = self.captions(cx);
            self.set_layers(cx, |l| l.captions = Some(captions));
        }
    }

    /// What captions show now: the transcript in memory and the style from Settings.
    fn captions(&self, cx: &App) -> Arc<Captions> {
        let l = &self.listener;
        let style = self.prefs.read(cx).captions;
        Arc::new(Captions { previous: l.previous.clone().into(), current: l.current.clone().into(), style })
    }

    /// Shown captions follow what is heard and their settings. Not gated by the lock, like a
    /// countdown's ticks: the operator turned them on.
    // shortcut: the last words stay up through a silence until captions or listening go off; add an idle timeout if operators ask.
    pub(super) fn refresh_captions(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.layers(cx).captions else { return };
        let captions = self.captions(cx);
        if captions != shown {
            self.set_layers(cx, |l| l.captions = Some(captions));
        }
    }

    fn start_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::platform::SPEECH {
            let message = t!("Speech can't be recognized on this system, so the Sermon Listener and captions can't start.");
            return window.push_notification(Notification::warning(message), cx);
        }
        let saved = self.db.setting(listener::LOCALE_SETTING).ok().flatten();
        // Asks the system about every language: only here, never per render.
        let on_device = SystemRecognizer::supported_locales();
        let tags: Vec<&str> = on_device.iter().map(|l| l.tag().as_ref()).collect();
        let locale = match listener::pick_locale(saved.as_deref(), &tags) {
            Ok(locale) => locale,
            Err(locale) => {
                let name = crate::platform::language_name(&locale);
                let message = t!(
                    "%{name} can't be recognized on this Mac, and the Sermon Listener never sends audio to a server. \
                     Add it under System Settings → Keyboard → Dictation → Languages, or choose another language in \
                     Settings → Sermon Listener.",
                    name = name
                );
                return window.push_notification(Notification::warning(message), cx);
            }
        };
        if !crate::platform::speech_permitted() {
            let message = t!(
                "The Sermon Listener works in the Worship Badi app only: macOS asks for speech recognition \
                 permission for an app bundle, not for a binary started with cargo run."
            );
            return window.push_notification(Notification::warning(message), cx);
        }
        let saved = self.db.setting(listener::INPUT_SETTING).ok().flatten();
        let connected: Vec<String> = devices().filter_map(|d| d.name().ok()).collect();
        let microphone = listener::pick_input(saved, &connected).unwrap_or_else(|name| {
            let message = t!("%{name} isn't connected: listening with the system's default microphone instead.", name = name);
            window.push_notification(Notification::warning(message), cx);
            None
        });
        let language = on_device.iter().find(|l| *l.tag() == locale).map_or_else(|| locale.clone(), |l| l.name().to_string());
        // shortcut: hints are the Bible tab's names at start; a translation switched mid-sermon keeps them until a restart.
        let recognizer = SystemRecognizer::new().locale(locale).expected_phrases(listener::contextual_strings(&self.books));
        let speech = cx.new(|cx| SpeechState::new(cx).recognizer(recognizer).input(Microphone(microphone)).stop_timeout(Duration::from_secs(1)));
        let events = [cx.subscribe_in(&speech, window, Self::on_speech), cx.observe(&speech, Self::on_level)];
        let l = &mut self.listener;
        l.speech = Some((speech.clone(), events));
        l.language = language.into();
        l.fast_ends = 0;
        l.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                if this.update(cx, |this, cx| this.renew_at_pause(cx)).is_err() {
                    break;
                }
            }
        }));
        speech.update(cx, |speech, cx| speech.start(cx));
        cx.notify();
    }

    /// Stops listening at once; what was heard is dropped, the queue stays.
    pub(super) fn stop_listening(&mut self, cx: &mut Context<Self>) {
        let l = &mut self.listener;
        if let Some((speech, _events)) = l.speech.take() {
            speech.update(cx, |speech, cx| speech.cancel(cx));
        }
        l.ticker = None;
        l.previous.clear();
        l.current.clear();
        l.transcript = Transcript::default();
        (l.started, l.heard, l.level) = (None, None, 0);
        // No words without listening: captions go too (an error stops them even while locked).
        if self.layers(cx).captions.is_some() {
            self.set_layers(cx, |l| l.captions = None);
        }
        cx.notify();
    }

    /// The speech session measured the microphone again (12 times a second): the bar redraws when it moves a step.
    fn on_level(&mut self, speech: Entity<SpeechState>, cx: &mut Context<Self>) {
        // A new request starts with none: the bar stays where it is until there is one.
        let Some(level) = speech.read(cx).levels().last().map(level_step) else { return };
        if std::mem::replace(&mut self.listener.level, level) != level && self.tab == TAB {
            self.redraw([Some(&self.panes.library)], cx);
        }
    }

    /// Ends a request that has run long, at a pause, so the next one starts before macOS cuts it.
    fn renew_at_pause(&mut self, cx: &mut Context<Self>) {
        let l = &self.listener;
        let Some((speech, _)) = &l.speech else { return };
        let due = l.started.is_some_and(|t| t.elapsed() >= RENEW_AFTER) && l.heard.is_none_or(|t| t.elapsed() >= PAUSE);
        if due && speech.read(cx).status() == SpeechStatus::Recording {
            // `Final` follows, and `on_speech` starts the next request.
            speech.update(cx, |speech, cx| speech.stop(cx));
        }
    }

    fn on_speech(&mut self, speech: &Entity<SpeechState>, event: &SpeechEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SpeechEvent::Started => (self.listener.started, self.listener.heard) = (Some(Instant::now()), None),
            SpeechEvent::Partial(text) => {
                self.listener.heard = Some(Instant::now());
                self.hear(text);
            }
            SpeechEvent::Final(text) => {
                self.listener.current = text.to_string();
                self.request_ended(speech, None, window, cx);
            }
            SpeechEvent::Cancelled => {}
            // The recognizer gave up on this request (silence, a hiccup): listen on with a new one.
            SpeechEvent::Error(SpeechError::Recognizer(error)) => {
                self.request_ended(speech, Some(format!("{error:#}")), window, cx)
            }
            SpeechEvent::Error(error) => {
                log::error!("Sermon Listener: {error}");
                self.stop_listening(cx);
                let language = &self.listener.language;
                let message = match error {
                    SpeechError::PermissionDenied => t!(
                        "Worship Badi isn't allowed to listen. Allow it under System Settings → Privacy & Security → \
                         Microphone and → Speech Recognition, then press ⌘⇧L again."
                    ),
                    SpeechError::NoInputDevice => {
                        t!("No microphone found. Connect one, or pick an input in System Settings → Sound.")
                    }
                    SpeechError::Unsupported => t!(
                        "Speech recognition in %{language} isn't available on this Mac right now. Check that it is \
                         listed under System Settings → Keyboard → Dictation → Languages.",
                        language = language
                    ),
                    error => t!("The Sermon Listener stopped: %{error}", error = error.to_string()),
                };
                window.push_notification(Notification::warning(message), cx);
            }
        }
        // Shown captions redraw through `set_layers`.
        self.refresh_captions(cx);
        // Words heard and the queue they add to show only on the Listen tab, in the library: a word said
        // while another tab shows changes nothing on screen.
        match event {
            SpeechEvent::Partial(_) if self.tab == TAB => self.redraw([Some(&self.panes.library)], cx),
            SpeechEvent::Partial(_) => {}
            _ => cx.notify(),
        }
    }

    /// A request ended: its last words count, then the next request starts, unless requests keep
    /// ending at once (`failed` says why the last one did), which stops listening.
    fn request_ended(
        &mut self,
        speech: &Entity<SpeechState>,
        failed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detect(true);
        let l = &mut self.listener;
        l.previous = listener::tail(&std::mem::take(&mut l.current), KEEP_CHARS);
        let fast = l.started.is_none_or(|t| t.elapsed() < FAST_END);
        l.fast_ends = if fast { l.fast_ends + 1 } else { 0 };
        if l.fast_ends >= MAX_FAST_ENDS {
            let message = match &failed {
                Some(why) => t!("The Sermon Listener stopped: %{error}", error = why),
                None => t!("The Sermon Listener stopped: speech recognition keeps ending."),
            };
            let why = failed.unwrap_or_else(|| "speech recognition keeps ending".into());
            log::error!("Sermon Listener stopped: {why}");
            self.stop_listening(cx);
            return window.push_notification(Notification::error(message), cx);
        }
        if !fast {
            return speech.update(cx, |speech, cx| speech.start(cx));
        }
        let speech = speech.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            _ = this.update(cx, |this, cx| {
                if this.listener.speech.as_ref().is_some_and(|(s, _)| *s == speech) {
                    speech.update(cx, |speech, cx| speech.start(cx));
                }
            });
        })
        .detach();
    }

    /// `text` is all the running request has heard so far (a partial result); the QA channel's `hear/` comes here too.
    pub(crate) fn hear(&mut self, text: &str) {
        self.listener.current = text.to_string();
        self.detect(false);
    }

    /// The verses of the live slide, else of the cued one, when a Bible passage is loaded.
    fn loaded_verses(&self) -> Option<Reference> {
        let ch = self.chapter.as_ref()?;
        let range = self.slides.get(self.live_ix.or(self.cue)?)?.verses.clone()?;
        // One slide is never of two chapters.
        let (first, last) = (ch.verses.get(range.start)?, ch.verses.get(range.end.checked_sub(1)?)?.verse);
        let (book, chapter) = (ch.reference.book, first.chapter);
        Some(Reference { book, chapter, verse_start: Some(first.verse), verse_end: Some(last), ..Reference::default() })
    }

    /// Queues the references in the rolling transcript, then the verses quoted without one. A reference still being said
    /// at the end of a request queues when the next request adds a word: listening goes on. `whole`: the request ended,
    /// so its last word is final.
    fn detect(&mut self, whole: bool) {
        let bible = self.bibles.get(self.bible_ix).map(|b| b.0);
        if self.listener.names.as_ref().is_none_or(|(id, _)| *id != bible) {
            self.listener.names = Some((bible, BookNames::new(&self.books)));
        }
        let loaded = self.loaded_verses();
        let db = &self.db;
        let last_verse = |book, chapter| db.last_verse(bible?, book, chapter).ok().flatten();
        let Listener { names: Some((_, names)), queue, previous, current, transcript, .. } = &mut self.listener else {
            return;
        };
        let hits = transcript.detect(previous, current, loaded, names, &last_verse);
        let now = Instant::now();
        for hit in hits {
            if queue.is_new(&hit.reference, now) {
                let snippet = listener::snippet(&transcript.text, hit.span);
                queue.push(hit.reference, false, snippet, time_of_day(crate::platform::now()), now);
            }
        }
        for quote in transcript.quotes(whole, &**db) {
            // The loaded chapter's verses are in the slide list already, but for those a list of verses leaves out.
            let listed = |c: &scripture::Chapter| {
                let there = |v: &Verse| {
                    let here = |p: &listener::Place| (p.0, p.1) == (c.reference.book, v.chapter) && (v.verse..=v.last).contains(&p.2);
                    quote.places.iter().any(here)
                };
                c.verses.iter().any(there)
            };
            if self.chapter.as_ref().is_some_and(listed) {
                continue;
            }
            if let Some(reference) = queue.quote(&quote.places, now) {
                let snippet = listener::snippet(&transcript.text, quote.span);
                queue.push(reference, true, snippet, time_of_day(crate::platform::now()), now);
            }
        }
    }

    /// Loads queue entry `id` (else the selected one, else the newest) cued, like Enter in the
    /// Bible field. Enter on the Listen tab with nothing queued goes on to whoever had it.
    pub(super) fn load_heard(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let entries = &self.listener.queue.entries;
        let id = id.or(self.listener.selected);
        let Some(entry) = entries.iter().find(|e| Some(e.id) == id).or(entries.first()) else { return cx.propagate() };
        self.listener.selected = Some(entry.id);
        let reference = entry.reference.clone();
        self.cue_passage(reference, true, window, cx);
    }

    fn heard_label(&self, r: &Reference) -> String {
        let book = self.books.iter().find(|b| b.number == r.book).map(|b| b.name.as_str());
        let english = (r.book as usize).checked_sub(1).and_then(|i| STANDARD_BOOKS.get(i).copied());
        palette::reference_label(book.or(english).unwrap_or("?"), r)
    }

    /// The queue's references as the Listen tab shows them, for the QA channel.
    pub(super) fn qa_heard(&self) -> Vec<String> {
        let label = |e: &listener::Entry| self.heard_label(&e.reference) + if e.quoted { " (quoted)" } else { "" };
        self.listener.queue.entries.iter().map(label).collect()
    }

    /// Every heard verse is read again when it next shows: its Bible may have been replaced.
    pub(super) fn forget_heard_texts(&mut self) {
        self.listener.queue.entries.iter_mut().for_each(|e| e.text = None);
    }

    /// The verse text of queue entry `ix` in the Bible tab's translation, read once per translation.
    fn heard_text(&mut self, ix: usize) -> SharedString {
        let Some((bible, version)) = self.bibles.get(self.bible_ix).cloned() else {
            return t!("Import a Bible to see the verse").into();
        };
        let entry = &self.listener.queue.entries[ix];
        if let Some((b, text)) = &entry.text
            && *b == bible
        {
            return text.clone().into();
        }
        let (r, verse) = (entry.reference.clone(), entry.reference.verse_start.unwrap_or(1));
        let text = match self.db.verses(bible, r.book, r.chapter) {
            Ok(verses) => verses
                .into_iter()
                .find(|v| (v.verse..=v.last).contains(&verse))
                .map_or_else(|| t!("Not in %{version}", version = version).into_owned(), |v| v.text),
            Err(e) => {
                log::error!("{e:#}");
                String::new()
            }
        };
        self.listener.queue.entries[ix].text = Some((bible, text.clone()));
        text.into()
    }

    /// The toolbar's Listen toggle, filled red while listening. `short`: only its icon.
    pub(super) fn render_listen_toggle(&self, short: bool, cx: &mut Context<Self>) -> Button {
        let (listening, language) = (self.listener.speech.is_some(), &self.listener.language);
        filled(Button::new("listen").small().icon(IconName::Mic), listening, rgb(LIVE_RED).into(), white(), cx)
            .when(!short, |b| b.label(t!("Listen")))
            .accessibility_label(if listening { t!("Listening. Stop listening") } else { t!("Listen") })
            .toggled(listening)
            .tooltip(if listening {
                t!("Listening in %{language}, on this Mac only. Click or ⌘⇧L to stop.", language = language)
            } else {
                t!("Sermon Listener: queue the Bible references the preacher says (⌘⇧L)")
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_listening(window, cx)))
    }

    /// The Listen tab: start/stop, what is heard, and the queue, newest first.
    pub(super) fn render_listener(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let listening = self.listener.speech.is_some();
        let captions = self.layers(cx).captions.is_some();
        let rows: Vec<_> = (0..self.listener.queue.entries.len())
            .map(|ix| {
                let text = self.heard_text(ix);
                let e = &self.listener.queue.entries[ix];
                let label = self.heard_label(&e.reference);
                (e.id, label, e.quoted, text, e.snippet.clone(), e.clock.clone())
            })
            .collect();
        let (selected, level) = (self.listener.selected, self.listener.level);
        let heard = match self.listener.current.trim() {
            "" => self.listener.previous.as_str(),
            current => current,
        };
        let heard = listener::tail(heard, 90);
        let theme = cx.theme();
        let large = large_text(cx);
        let status: SharedString = match listening {
            true => t!("Listening in %{language}", language = self.listener.language).into(),
            false => t!("Not listening. Audio stays on this Mac; nothing is recorded.").into(),
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .px_2()
                    .pb_2()
                    .gap_1()
                    .child(
                        // With larger text the bin goes under the switch when the words leave it no room.
                        h_flex()
                            .when(large, |d| d.flex_wrap())
                            .gap_1()
                            .child(
                                Button::new("listen-toggle")
                                    .small()
                                    .icon(IconName::Mic)
                                    .label(if listening { t!("Stop listening") } else { t!("Start listening") })
                                    .when(!listening, |b| b.primary())
                                    .tooltip(t!("Start or stop the Sermon Listener (⌘⇧L)"))
                                    .on_click(cx.listener(|this, _, window, cx| this.toggle_listening(window, cx))),
                            )
                            .child(
                                Switch::new("captions")
                                    .checked(captions)
                                    .label(SharedString::from(t!("Captions")))
                                    .accessibility_label(t!("Captions on the output"))
                                    .tooltip(t!(CAPTIONS_TIP))
                                    .on_click(cx.listener(|this, _: &bool, window, cx| this.toggle_captions(window, cx))),
                            )
                            .when(!large, |d| d.child(div().flex_1()))
                            .child(
                                Button::new("listen-clear")
                                    .when(large, |b| b.ml_auto())
                                    .small()
                                    .ghost()
                                    .icon(IconName::Trash)
                                    .accessibility_label(t!("Clear queue"))
                                    .tooltip(t!("Clear queue"))
                                    .disabled(rows.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.listener.queue.entries.clear();
                                        this.listener.selected = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(div().px_1().text_xs().text_color(theme.muted_foreground).child(status))
                    .when(listening, |d| {
                        let full = f32::from(level) / f32::from(LEVELS);
                        d.child(
                            div()
                                .id("listen-level")
                                .role(Role::Meter)
                                .aria_label(t!("Microphone level"))
                                .aria_min_numeric_value(0.)
                                .aria_max_numeric_value(LEVELS.into())
                                .aria_numeric_value(level.into())
                                .mx_1()
                                .h_1()
                                .rounded_full()
                                .bg(theme.muted)
                                .child(div().h_full().w(relative(full)).rounded_full().bg(theme.success)),
                        )
                    })
                    .when(captions, |d| {
                        let note = t!("Captions are on the output. They are machine-made and can be wrong.");
                        d.child(div().px_1().text_xs().text_color(theme.warning).child(note))
                    })
                    .when(listening && !heard.is_empty(), |d| {
                        d.child(div().px_1().text_xs().italic().text_color(theme.muted_foreground).line_clamp(2).child(heard))
                    }),
            )
            .child(
                v_flex()
                    .id("listen-queue")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(theme.border)
                    .p_1()
                    .gap_0p5()
                    .when(rows.is_empty(), |d| {
                        // Its action, Start listening, is the tab's own first button.
                        d.child(super::songs::library_empty(
                            IconName::Mic,
                            t!("No references yet"),
                            t!("Start listening during the sermon: the Bible references the preacher says appear here, \
                                newest first. Enter or a double click loads one, cued."),
                            vec![],
                            cx,
                        ))
                    })
                    .children(rows.into_iter().map(|(id, label, quoted, text, snippet, clock)| {
                        let is_sel = selected == Some(id);
                        super::songs::list_row(h_flex().id(("heard", id)), is_sel, cx)
                            .role(Role::ListItem)
                            .aria_label(match quoted {
                                true => SharedString::from(format!("{label}, {}", t!("Quoted"))),
                                false => label.clone().into(),
                            })
                            .aria_selected(is_sel)
                            .items_start()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(div().min_w_0().text_sm().font_semibold().truncate().child(label))
                                            // Found by its words alone, so less sure than a reference.
                                            .when(quoted, |d| {
                                                d.child(div().flex_shrink_0().text_xs().text_color(theme.muted_foreground).child(t!("Quoted")))
                                            })
                                            // A long reference gives way; the time never wraps or clips.
                                            .child(div().ml_auto().flex_shrink_0().whitespace_nowrap().text_xs().text_color(theme.muted_foreground).child(clock)),
                                    )
                                    .child(div().text_xs().line_clamp(2).text_ellipsis().child(text))
                                    .child(
                                        div().text_xs().italic().truncate().text_color(theme.muted_foreground).child(snippet),
                                    ),
                            )
                            .child(
                                Button::new(("heard-load", id))
                                    .xsmall()
                                    .outline()
                                    .label(t!("Load"))
                                    .tooltip(t!("Load this passage, cued (Enter)"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.load_heard(Some(id), window, cx);
                                    })),
                            )
                            // One click selects, a double click loads: a click never shows anything.
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.listener.selected = Some(id);
                                if event.click_count() > 1 {
                                    this.load_heard(Some(id), window, cx);
                                }
                                cx.notify();
                            }))
                    })),
            )
    }
}

/// Audio gathered on the audio thread before it wakes the main thread, where gpui-kit's recognizer takes it.
const BATCH: Duration = Duration::from_millis(100);

/// The step of the level bar for a `SpeechState` level (0 to 1 over 50 dB, room noise 0). The level fades without ever
/// reaching 0, so the last of it shows as none.
fn level_step(level: f32) -> u8 {
    (level * f32::from(LEVELS)).round() as u8
}

/// Every audio device, speakers too. Never cpal's `input_devices` or a device's configurations just to list them: those
/// open each device, so macOS asks for the microphone and the call waits for the answer.
fn devices() -> impl Iterator<Item = cpal::Device> {
    cpal::default_host().devices().inspect_err(|e| log::error!("audio devices: {e}")).into_iter().flatten()
}

/// The input device of this name, else the system's default, as gpui-kit's own `Microphone` captures that one (same
/// mixdown, resampling and errors), but mixed, resampled and gathered into `BATCH`es on the audio thread: about 10
/// main-thread wake-ups a second where the kit's took about 100 (one per ~10 ms Core Audio buffer), for a whole sermon.
struct Microphone(Option<String>);

impl AudioInput for Microphone {
    fn start(&self, format: AudioFormat, sink: AudioSink, cx: &mut App) -> Result<Subscription, SpeechError> {
        if crate::platform::microphone_denied() {
            return Err(SpeechError::PermissionDenied);
        }
        // A headset's microphone and speakers are two devices of one name: the one that opens as an input.
        let open = |d: cpal::Device| d.default_input_config().map(|config| (d, config));
        let named = |name: &String| devices().filter(|d| d.name().is_ok_and(|n| n == *name)).find_map(|d| open(d).ok());
        let (device, supported) = match self.0.as_ref().and_then(named) {
            Some(opened) => opened,
            None => {
                let device = cpal::default_host().default_input_device().ok_or(SpeechError::NoInputDevice)?;
                open(device).map_err(SpeechError::input)?
            }
        };
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let batcher = Batcher::new(config.sample_rate.0, config.channels, format);
        let (tx, rx) = smol::channel::unbounded();
        let stream = match sample_format {
            SampleFormat::F32 => input_stream::<f32>(&device, &config, batcher, tx),
            SampleFormat::I16 => input_stream::<i16>(&device, &config, batcher, tx),
            SampleFormat::U16 => input_stream::<u16>(&device, &config, batcher, tx),
            SampleFormat::I32 => input_stream::<i32>(&device, &config, batcher, tx),
            other => return Err(SpeechError::input(anyhow::anyhow!("unsupported sample format {other}"))),
        }?;
        stream.play().map_err(SpeechError::input)?;
        let task = cx.spawn(async move |cx| {
            while let Ok(capture) = rx.recv().await {
                cx.update(|cx| match capture {
                    Ok(samples) => sink.push(samples, cx),
                    Err(message) => sink.error(SpeechError::input(anyhow::anyhow!(message)), cx),
                });
            }
        });
        Ok(Subscription::new(move || drop((stream, task))))
    }
}

/// Opens `device`'s input stream; its callback, on the audio thread, hands `batcher` each buffer and sends what
/// it gives back. A stream error is sent at once.
fn input_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut batcher: Batcher,
    tx: smol::channel::Sender<Result<Vec<i16>, String>>,
) -> Result<cpal::Stream, SpeechError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let errors = tx.clone();
    let data = move |data: &[T], _: &cpal::InputCallbackInfo| {
        if let Some(batch) = batcher.push(data) {
            _ = tx.try_send(Ok(batch));
        }
    };
    let error = move |error: cpal::StreamError| _ = errors.try_send(Err(error.to_string()));
    device.build_input_stream(config, data, error, None).map_err(|error| match error {
        cpal::BuildStreamError::DeviceNotAvailable => SpeechError::NoInputDevice,
        error => SpeechError::input(error),
    })
}

/// Mixes the device's frames down to mono, converts them to the recognizer's format and gathers a `BATCH`.
/// Its buffers are reused, so the audio thread allocates once per batch.
struct Batcher {
    channels: usize,
    mono: Vec<f32>,
    converter: Converter,
    batch: Vec<i16>,
    /// Samples in a `BATCH` of the recognizer's format.
    size: usize,
}

impl Batcher {
    fn new(source_rate: u32, channels: u16, format: AudioFormat) -> Self {
        let size = (format.sample_rate() as u128 * BATCH.as_millis() / 1000) as usize * format.channels().max(1) as usize;
        let converter = Converter::new(source_rate, format);
        Self { channels: channels.max(1) as usize, mono: Vec::new(), converter, batch: Vec::with_capacity(size * 2), size }
    }

    // shortcut: every channel counts the same, so one live input of a 16-channel mixer arrives 24 dB quieter; let the
    // operator pick the channel if a real mixer needs it.
    /// Takes one buffer of interleaved frames; returns a batch once one is full.
    fn push<T>(&mut self, data: &[T]) -> Option<Vec<i16>>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        self.mono.clear();
        let frame = |frame: &[T]| frame.iter().map(|&x| f32::from_sample(x)).sum::<f32>() / frame.len() as f32;
        self.mono.extend(data.chunks(self.channels).map(frame));
        self.converter.convert(&mut self.mono, &mut self.batch);
        (self.batch.len() >= self.size).then(|| std::mem::replace(&mut self.batch, Vec::with_capacity(self.size * 2)))
    }
}

/// gpui-kit's `Converter` (gpui-component `speech/microphone.rs`, private there), unchanged but for filtering in
/// place and appending to the caller's buffer: mono `f32` at the device rate to interleaved `i16` in the
/// recognizer's format, carrying state across buffers.
struct Converter {
    /// Source samples per output sample.
    step: f64,
    /// Position of the next output sample, in source samples, where 0 is the last sample of the previous buffer.
    position: f64,
    previous: f32,
    low_pass: Option<LowPass>,
    channels: usize,
}

impl Converter {
    fn new(source_rate: u32, format: AudioFormat) -> Self {
        let target_rate = format.sample_rate().max(1);
        let source_rate = source_rate.max(1);
        Self {
            step: source_rate as f64 / target_rate as f64,
            position: 1.,
            previous: 0.,
            // Downsampling folds everything above the new Nyquist rate back into speech's band: filter it first.
            low_pass: (source_rate > target_rate).then(|| LowPass::new(target_rate as f32 * 0.45, source_rate as f32)),
            channels: format.channels().max(1) as usize,
        }
    }

    fn convert(&mut self, input: &mut [f32], output: &mut Vec<i16>) {
        if input.is_empty() {
            return;
        }
        if let Some(low_pass) = self.low_pass.as_mut() {
            input.iter_mut().for_each(|x| *x = low_pass.process(*x));
        }
        let input = &*input;
        let previous = self.previous;
        let sample = |ix: usize| if ix == 0 { previous } else { input[ix - 1] };
        let last = input.len();
        let len = last as f64;
        while self.position <= len {
            let ix = self.position.floor() as usize;
            let frac = (self.position - ix as f64) as f32;
            let value = sample(ix) * (1. - frac) + sample((ix + 1).min(last)) * frac;
            output.extend(std::iter::repeat_n((value.clamp(-1., 1.) * i16::MAX as f32) as i16, self.channels));
            self.position += self.step;
        }
        self.position -= len;
        self.previous = input[last - 1];
    }
}

/// Two cascaded one-pole low-pass filters, 12 dB per octave.
struct LowPass {
    alpha: f32,
    stages: [f32; 2],
}

impl LowPass {
    fn new(cutoff: f32, sample_rate: f32) -> Self {
        Self { alpha: 1. - (-std::f32::consts::TAU * cutoff / sample_rate).exp(), stages: [0.; 2] }
    }

    fn process(&mut self, mut x: f32) -> f32 {
        for stage in &mut self.stages {
            *stage += self.alpha * (x - *stage);
            x = *stage;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's `test` attribute would shadow the standard one.
    use super::{AudioFormat, Batcher, Converter, LEVELS, level_step};

    fn convert(converter: &mut Converter, input: &[f32]) -> Vec<i16> {
        let mut output = Vec::new();
        converter.convert(&mut input.to_vec(), &mut output);
        output
    }

    // The kit's own converter tests, with its expected samples.
    #[test]
    fn converter_matches_the_kits() {
        let mut converter = Converter::new(16_000, AudioFormat::new(16_000, 2));
        assert_eq!(convert(&mut converter, &[0., 0.5, -0.5]), [0, 0, 16383, 16383, -16383, -16383]);
        let mut converter = Converter::new(48_000, AudioFormat::default());
        assert_eq!((0..10).map(|_| convert(&mut converter, &[0.; 480]).len()).sum::<usize>(), 1_600);
        let mut converter = Converter::new(8_000, AudioFormat::default());
        assert_eq!((0..10).map(|_| convert(&mut converter, &[0.; 80]).len()).sum::<usize>(), 1_599);
    }

    #[test]
    fn the_level_bar_shows_quiet_sound_and_empties() {
        assert_eq!([0., 0.04, 0.06, 0.5, 1.].map(level_step), [0, 0, 1, 5, LEVELS]);
    }

    /// A second of 48 kHz stereo in 10 ms buffers comes out as 10 batches of 100 ms, the same samples the kit's
    /// path made by mixing each buffer down and converting what had queued on the main thread.
    #[test]
    fn batches_hold_the_kits_samples() {
        let frames: Vec<f32> = (0..96_000).map(|i| ((i / 2) as f32 * 0.05).sin() * if i % 2 == 0 { 0.9 } else { 0.3 }).collect();
        let mut batcher = Batcher::new(48_000, 2, AudioFormat::default());
        let batches: Vec<Vec<i16>> = frames.chunks(960).filter_map(|buffer| batcher.push(buffer)).collect();
        assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [1_600; 10]);
        let mono: Vec<f32> = frames.chunks(2).map(|f| (f[0] + f[1]) / 2.).collect();
        let old = convert(&mut Converter::new(48_000, AudioFormat::default()), &mono);
        assert_eq!(batches.concat(), old);
    }

    /// 44.1 kHz in 512-frame buffers: the step is not whole and no batch ends on 1,600, so samples carry over
    /// from one buffer and one batch to the next. All but the unsent last batch match the kit's path.
    #[test]
    fn batches_carry_samples_across_buffers() {
        let frames: Vec<f32> = (0..88_200).map(|i| ((i / 2) as f32 * 0.05).sin() * if i % 2 == 0 { 0.9 } else { 0.3 }).collect();
        let mut batcher = Batcher::new(44_100, 2, AudioFormat::default());
        let sent = frames.chunks(1_024).filter_map(|buffer| batcher.push(buffer)).collect::<Vec<_>>().concat();
        let mono: Vec<f32> = frames.chunks(2).map(|f| (f[0] + f[1]) / 2.).collect();
        let mut kit = Converter::new(44_100, AudioFormat::default());
        let old: Vec<i16> = mono.chunks(512).flat_map(|buffer| convert(&mut kit, buffer)).collect();
        assert!(sent.len() > 14_000 && sent.len() < old.len(), "{} of {}", sent.len(), old.len());
        assert_eq!(sent, old[..sent.len()]);
    }
}
