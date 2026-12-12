//! Sermon Listener (⌘⇧L): the Mac's on-device speech recognizer listens to the preacher and the
//! Bible references they say queue up in the Listen tab, for the operator to load with one click.
//! Audio and transcripts stay in memory on this Mac: nothing is recorded, stored or sent. Loading
//! only cues, like Enter in the Bible field. Detection is in `crate::listener`. Captions (⌘⇧C) put
//! what is heard on the output as a layer ([layers](crate::layers::Captions)), in memory only.
use super::stage::time_of_day;
use super::*;
use crate::bible::STANDARD_BOOKS;
use crate::layers::Captions;
use crate::listener::{self, BookNames, Queue};
use gpui_kit::component::speech::{SpeechError, SpeechEvent, SpeechState, SpeechStatus, SystemRecognizer};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Disableable;
use gpui_kit::component::tooltip::Tooltip;
use objc2_foundation::{NSBundle, NSDate, NSString};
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
/// Recognized text kept of the previous request: the rolling transcript is two requests at most.
const KEEP_CHARS: usize = 2000;

pub(super) fn bind_keys(cx: &mut App) {
    // In `Operator`, so it works while a field has focus.
    cx.bind_keys([
        KeyBinding::new("cmd-shift-l", ToggleListening, Some("Operator")),
        KeyBinding::new("cmd-shift-c", ToggleCaptions, Some("Operator")),
    ]);
}

/// The palette's Listener rows (`palette_groups`): English keys, which the palette translates.
pub(super) fn palette_actions() -> [(&'static str, Option<Box<dyn Action>>); 3] {
    [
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
    speech: Option<(Entity<SpeechState>, Subscription)>,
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
    /// Renews the request at a pause.
    ticker: Option<Task<()>>,
}

/// Whether the app runs from its bundle: macOS lets only an app with a usage description ask for
/// speech recognition, and `cargo run` has no Info.plist.
fn bundled() -> bool {
    NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str("NSSpeechRecognitionUsageDescription")).is_some()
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
        let saved = self.db.setting(listener::LOCALE_SETTING).ok().flatten();
        // Asks the system about every language: only here, never per render.
        let on_device = SystemRecognizer::supported_locales();
        let tags: Vec<&str> = on_device.iter().map(|l| l.tag().as_ref()).collect();
        let locale = match listener::pick_locale(saved.as_deref(), &tags) {
            Ok(locale) => locale,
            Err(locale) => {
                let name = listener::language_name(&locale);
                let message = t!(
                    "%{name} can't be recognized on this Mac, and the Sermon Listener never sends audio to a server. \
                     Add it under System Settings → Keyboard → Dictation → Languages, or choose another language in \
                     Settings → General → Sermon Listener.",
                    name = name
                );
                return window.push_notification(Notification::warning(message), cx);
            }
        };
        if !bundled() {
            let message = t!(
                "The Sermon Listener works in the Worship Badi app only: macOS asks for speech recognition \
                 permission for an app bundle, not for a binary started with cargo run."
            );
            return window.push_notification(Notification::warning(message), cx);
        }
        let language = on_device.iter().find(|l| *l.tag() == locale).map_or_else(|| locale.clone(), |l| l.name().to_string());
        // shortcut: hints are the Bible tab's names at start; a translation switched mid-sermon keeps them until a restart.
        let recognizer = SystemRecognizer::new().locale(locale).expected_phrases(listener::contextual_strings(&self.books));
        let speech = cx.new(|cx| SpeechState::new(cx).recognizer(recognizer).stop_timeout(Duration::from_secs(1)));
        let events = cx.subscribe_in(&speech, window, Self::on_speech);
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
    fn stop_listening(&mut self, cx: &mut Context<Self>) {
        let l = &mut self.listener;
        if let Some((speech, _events)) = l.speech.take() {
            speech.update(cx, |speech, cx| speech.cancel(cx));
        }
        l.ticker = None;
        l.previous.clear();
        l.current.clear();
        (l.started, l.heard) = (None, None);
        // No words without listening: captions go too (an error stops them even while locked).
        if self.layers(cx).captions.is_some() {
            self.set_layers(cx, |l| l.captions = None);
        }
        cx.notify();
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
                self.listener.current = text.to_string();
                self.listener.heard = Some(Instant::now());
                self.detect();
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
        self.refresh_captions(cx);
        cx.notify();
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
        self.detect();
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

    /// Queues the references in the rolling transcript. One still being said at the end of a
    /// request queues when the next request adds a word: listening goes on.
    fn detect(&mut self) {
        let bible = self.bibles.get(self.bible_ix).map(|b| b.0);
        if self.listener.names.as_ref().is_none_or(|(id, _)| *id != bible) {
            self.listener.names = Some((bible, BookNames::new(&self.books)));
        }
        let Listener { names: Some((_, names)), queue, previous, current, .. } = &mut self.listener else { return };
        let text = format!("{previous} {current}");
        let now = Instant::now();
        for hit in listener::detect(&text, names) {
            if queue.is_new(&hit.reference, now) {
                queue.push(hit.reference, listener::snippet(&text, hit.span), time_of_day(&NSDate::now()), now);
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
        self.cue_passage(reference, window, cx);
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
                .find(|v| v.verse == verse)
                .map_or_else(|| t!("Not in %{version}", version = version).into_owned(), |v| v.text),
            Err(e) => {
                log::error!("{e:#}");
                String::new()
            }
        };
        self.listener.queue.entries[ix].text = Some((bible, text.clone()));
        text.into()
    }

    /// The toolbar's listen toggle: a quiet Listen button, or the red Listening pill while on.
    pub(super) fn render_listen_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.listener.speech.is_none() {
            return Button::new("listen")
                .small()
                .ghost()
                .icon(IconName::Mic)
                .label(t!("Listen"))
                .tooltip(t!("Sermon Listener: queue the Bible references the preacher says (⌘⇧L)"))
                .on_click(cx.listener(|this, _, window, cx| this.toggle_listening(window, cx)))
                .into_any_element();
        }
        let language = &self.listener.language;
        let tip: SharedString =
            t!("Listening in %{language}, on this Mac only. Click or ⌘⇧L to stop.", language = language).into();
        h_flex()
            .id("listening")
            .role(Role::Button)
            .aria_label(t!("Listening. Stop listening"))
            .gap_1p5()
            .px_2()
            .py_0p5()
            .rounded_full()
            .cursor_pointer()
            .bg(rgb(LIVE_RED))
            .text_xs()
            .font_bold()
            .text_color(white())
            .child(div().size_2().rounded_full().bg(white()))
            .child(t!("Listening"))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_listening(window, cx)))
            .into_any_element()
    }

    /// The Listen tab: start/stop, what is heard, and the queue, newest first.
    pub(super) fn render_listener(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let listening = self.listener.speech.is_some();
        let captions = self.layers(cx).captions.is_some();
        let rows: Vec<_> = (0..self.listener.queue.entries.len())
            .map(|ix| {
                let text = self.heard_text(ix);
                let e = &self.listener.queue.entries[ix];
                let book = self.books.iter().find(|b| b.number == e.reference.book).map(|b| b.name.as_str());
                let english = (e.reference.book as usize).checked_sub(1).and_then(|i| STANDARD_BOOKS.get(i).copied());
                let label = palette::reference_label(book.or(english).unwrap_or("?"), &e.reference);
                (e.id, label, text, e.snippet.clone(), e.clock.clone())
            })
            .collect();
        let selected = self.listener.selected;
        let heard = match self.listener.current.trim() {
            "" => self.listener.previous.as_str(),
            current => current,
        };
        let heard = listener::tail(heard, 90);
        let theme = cx.theme();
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
                        h_flex()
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
                            .child(div().flex_1())
                            .child(
                                Button::new("listen-clear")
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
                        d.child(empty_state(
                            IconName::Mic,
                            t!("No references yet"),
                            t!("Start listening during the sermon: the Bible references the preacher says appear here, \
                                newest first. Enter or a double click loads one, cued."),
                            cx,
                        ))
                    })
                    .children(rows.into_iter().map(|(id, label, text, snippet, clock)| {
                        let is_sel = selected == Some(id);
                        h_flex()
                            .id(("heard", id))
                            .role(Role::ListItem)
                            .aria_label(SharedString::from(label.clone()))
                            .aria_selected(is_sel)
                            .items_start()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme.list_active))
                            .when(!is_sel, |d| d.hover(|d| d.bg(theme.list_hover)))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(div().text_sm().font_semibold().truncate().child(label))
                                            .child(div().ml_auto().text_xs().text_color(theme.muted_foreground).child(clock)),
                                    )
                                    .child(div().text_xs().line_clamp(2).child(text))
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
