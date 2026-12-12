//! The stage display: a plain, high-contrast window facing the band and singers with the slide
//! on screen now, the next one and a clock. It only reads the operator's state, so the audience
//! output never changes because of it.
use super::output_window::{display_uuid, projection_window, screen_list};
use super::*;
use crate::output::render_text;
use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Labels and the next slide: light grey, 8:1 on black.
const DIM: u32 = 0xa3a3a3;

/// Lets a newer stage notice replace the last one.
struct StageNotice;

/// The stage window, while open or opening.
pub(super) struct StageWindow {
    /// None until it has opened.
    handle: Option<AnyWindowHandle>,
    /// UUID of the display it was opened on.
    display: String,
    /// Borderless over that display, rather than a normal window on the operator's screen.
    cover: bool,
}

/// Index in `screens` (UUID, is the operator's screen) of the display the stage opens on:
/// `chosen` if connected, else with nothing chosen the first display that is neither the
/// operator's nor the audience output's (`output_on`), else the operator's. Never the output's
/// display, unless that is the operator's own screen, where both are plain windows.
fn stage_screen(chosen: Option<&str>, output_on: Option<&str>, screens: &[(Option<String>, bool)]) -> Option<usize> {
    let free = |(uuid, primary): &(Option<String>, bool)| *primary || uuid.as_deref() != output_on;
    match chosen {
        Some(chosen) => screens.iter().position(|(u, _)| u.as_deref() == Some(chosen)).filter(|&ix| free(&screens[ix])),
        None => screens.iter().position(|s| !s.1 && free(s)).or_else(|| screens.iter().position(|s| s.1)),
    }
}

/// The time of day in the user's locale and time zone, short style ("9:41 AM", "09:41").
fn time_of_day(at: &NSDate) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setDateStyle(NSDateFormatterStyle::NoStyle);
    formatter.setTimeStyle(NSDateFormatterStyle::ShortStyle);
    formatter.stringFromDate(at).to_string()
}

/// Time until just after the wall clock's next whole second.
fn until_next_second() -> Duration {
    let into = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
    Duration::from_nanos(u64::from(1_000_000_000 - into)) + Duration::from_millis(5)
}

/// Slide text on the stage: plain and centred in the system font, no shadow.
fn stage_theme(text_color: u32, bold: bool) -> Arc<Theme> {
    let (max_text_size, margin_x, margin_y) = (24., 3., 4.);
    Arc::new(Theme { text_color, bold, max_text_size, margin_x, margin_y, shadow: None, ..Theme::default() })
}

impl Operator {
    /// ⌘⇧M: turns the stage display off, or on, on the display `stage_screen` picks.
    pub(super) fn toggle_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uuid = match self.stage_display {
            Some(_) => None,
            None => {
                let (screens, output_on) = self.screens(&cx.displays(), cx);
                let pick = stage_screen(None, output_on.as_deref(), &screens).and_then(|ix| screens[ix].0.clone());
                let Some(uuid) = pick else { return };
                Some(uuid)
            }
        };
        self.choose_stage(uuid, window, cx);
    }

    /// The toolbar's stage menu: a display's UUID, or None for off. Remembered in settings.
    pub(super) fn choose_stage(&mut self, uuid: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (screens, output_on) = self.screens(&cx.displays(), cx);
        if let Some(uuid) = &uuid
            && stage_screen(Some(uuid), output_on.as_deref(), &screens).is_none()
        {
            let notice = "That display shows the audience output. Pick another one for the stage display.";
            window.push_notification(Notification::warning(notice).id::<StageNotice>(), cx);
            return;
        }
        let saved = self.db.set_setting("stage_display", uuid.as_deref().unwrap_or(""));
        self.report(saved, window, cx);
        self.stage_display = uuid;
        self.sync_stage(window, cx);
    }

    /// Each display's UUID and whether it is the operator's screen, and the UUID of the display
    /// the audience output covers, or opens on next.
    fn screens(
        &self,
        displays: &[Rc<dyn PlatformDisplay>],
        cx: &mut App,
    ) -> (Vec<(Option<String>, bool)>, Option<String>) {
        let output_on = match &self.output_cover {
            Some(cover) if self.output_open(cx) => Some(cover.clone()),
            _ => self.output_display.clone().or_else(|| self.output_target(cx).as_ref().and_then(display_uuid)),
        };
        (screen_list(displays, cx), output_on)
    }

    /// Opens, moves or closes the stage window to match its display as displays come and go and
    /// the audience output moves: never over the output's display or the operator's controls.
    /// Only ever changes the stage window.
    pub(super) fn sync_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let displays = cx.displays();
        let (screens, output_on) = self.screens(&displays, cx);
        let target = self.stage_display.as_deref().and_then(|c| stage_screen(Some(c), output_on.as_deref(), &screens));
        let want = target.and_then(|ix| screens[ix].0.as_deref());
        if let Some(stage) = self.stage.take() {
            // Where it is now: an error once it is closed, None while it opens.
            let now_on =
                stage.handle.map(|h| h.update(cx, |_, window, cx| window.display(cx).as_ref().and_then(display_uuid)));
            // macOS moves a window off a screen that goes away, maybe over the operator's controls.
            let in_place = match &now_on {
                Some(Ok(on)) => !stage.cover || on.as_deref() == Some(stage.display.as_str()),
                Some(Err(_)) => false,
                None => true,
            };
            if in_place && want == Some(stage.display.as_str()) {
                // Its display may have changed size: cover it again.
                if let Some(handle) = stage.handle.filter(|_| stage.cover) {
                    _ = handle.update(cx, |_, window, _| crate::output::cover_screen(window));
                }
                self.stage = Some(stage);
            } else {
                if let Some(handle) = stage.handle {
                    _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                if let (Some(Ok(_)), None, Some(chosen)) = (&now_on, want, &self.stage_display) {
                    let notice = match screens.iter().any(|(u, _)| u.as_ref() == Some(chosen)) {
                        true => "Stage display hidden: its display now shows the audience output.",
                        false => "Stage display disconnected. It comes back when the display reconnects.",
                    };
                    window.push_notification(Notification::warning(notice).id::<StageNotice>(), cx);
                }
            }
        }
        if self.stage.is_none()
            && let Some(ix) = target
        {
            self.open_stage(&displays[ix], window, cx);
        }
        cx.notify();
    }

    fn open_stage(&mut self, display: &Rc<dyn PlatformDisplay>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uuid) = display_uuid(display) else { return };
        let (options, cover) = projection_window(display, "Stage display", cx);
        let this = cx.entity().downgrade();
        let sync = Self::from_outside(window, cx, Self::sync_stage);
        let task = cx.open_window(options, move |window, cx| {
            if cover {
                crate::output::cover_screen(window);
                window.observe_window_display(move |_, cx| cx.defer(sync.clone())).detach();
            }
            // Closing the plain window on the operator's screen turns the stage display off.
            let off = this.clone();
            window.on_window_should_close(cx, move |_, cx| {
                _ = off.update(cx, |this, cx| this.stage_closed(cx));
                true
            });
            cx.new(|cx| StageView::new(this, cx))
        });
        self.stage = Some(StageWindow { handle: None, display: uuid.clone(), cover });
        cx.spawn_in(window, async move |this, cx| {
            let handle = task.await;
            this.update_in(cx, |this, window, cx| {
                let opened = this.report(handle, window, cx);
                let pending = this.stage.as_mut().filter(|s| s.handle.is_none() && s.display == uuid);
                match (opened, pending) {
                    (Some(handle), Some(stage)) => stage.handle = Some(handle.into()),
                    // Switched off or moved while it opened.
                    (Some(handle), None) => _ = handle.update(cx, |_, window, _| window.remove_window()),
                    // The next display change tries again.
                    (None, Some(_)) => this.stage = None,
                    (None, None) => {}
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// The stage window was closed by hand.
    fn stage_closed(&mut self, cx: &mut Context<Self>) {
        self.stage = None;
        self.stage_display = None;
        if let Err(e) = self.db.set_setting("stage_display", "") {
            log::error!("{e:#}");
        }
        cx.notify();
    }

    /// The toolbar's stage display menu: off, or any display but the audience output's.
    pub(super) fn render_stage_menu(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let displays = cx.displays();
        let (screens, output_on) = self.screens(&displays, cx);
        let primary = cx.primary_display().map(|d| d.id());
        let chosen = self.stage_display.clone();
        let shown = chosen.as_ref().and_then(|c| screens.iter().position(|(u, _)| u.as_ref() == Some(c)));
        let label = match (&chosen, shown.filter(|_| self.stage.is_some())) {
            (None, _) => "Stage off".to_string(),
            (Some(_), Some(ix)) => format!("Stage · Display {}", ix + 1),
            (Some(_), None) => "Stage · waiting".to_string(),
        };
        let entity = cx.entity().downgrade();
        Button::new("stage")
            .small()
            .ghost()
            .icon(IconName::MonitorSpeaker)
            .label(label)
            .tooltip("Stage display for the band: the slide now and next, and a clock (⌘⇧M)")
            .dropdown_menu(move |menu, _, _| {
                let off = entity.clone();
                let menu = menu.item(PopupMenuItem::new("Off").checked(chosen.is_none()).on_click(move |_, window, cx| {
                    _ = off.update(cx, |this, cx| this.choose_stage(None, window, cx));
                }));
                displays.iter().enumerate().fold(menu.separator(), |menu, (ix, d)| {
                    let Some(uuid) = display_uuid(d) else { return menu };
                    // The audience output's display is listed, so the reason is plain, but can't be picked.
                    let free = stage_screen(Some(&uuid), output_on.as_deref(), &screens).is_some();
                    let name = display_name(ix, d, primary);
                    let label = if free { name } else { format!("{name} · audience output") };
                    let entity = entity.clone();
                    let checked = chosen.as_deref() == Some(uuid.as_str());
                    menu.item(PopupMenuItem::new(label).checked(checked).disabled(!free).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_stage(Some(uuid.clone()), window, cx));
                    }))
                })
            })
    }

    /// What the stage display shows now.
    fn stage_info(&self, cx: &App) -> StageInfo {
        let live = self.live.read(cx);
        let entry = |id: Option<i64>| self.service.iter().find(|e| Some(e.id) == id).map(|e| e.label.clone());
        let (next, next_section) = self.up_next(cx);
        // The band keeps the words while the audience's text is cleared.
        let cleared_slide = self.live_ix.filter(|_| self.cleared).and_then(|ix| self.slide_live(ix));
        let now = cleared_slide.unwrap_or_else(|| live.clone());
        StageInfo {
            countdown: now.countdown.map(|end| service::clock(end).into()),
            now,
            // The loaded item while its slide is on screen, else the service item still showing.
            title: match self.live_ix {
                Some(_) => self.item_title.clone(),
                None => entry(self.live_item).unwrap_or_default(),
            },
            section: self.live_ix.and_then(|ix| self.slides.get(ix)).map(|s| s.label.clone()).unwrap_or_default(),
            cleared: self.cleared,
            black: live.black,
            logo: self.logo_up(),
            next,
            next_section,
            // A loaded item with nothing of it on screen yet comes next, else the one `]` loads.
            next_item: match (self.loaded_item, self.live_ix) {
                (Some(id), None) => entry(Some(id)),
                _ => self.item_at(1).map(|ix| self.service[ix].label.clone()),
            }
            .unwrap_or_default(),
        }
    }
}

/// What the stage display shows, gathered from the operator.
#[derive(Clone, Default, PartialEq)]
struct StageInfo {
    /// The slide on screen, cleared text included.
    now: Live,
    /// Its item's title and section label.
    title: SharedString,
    section: SharedString,
    /// A live countdown's time left.
    countdown: Option<SharedString>,
    cleared: bool,
    black: bool,
    /// The audience sees the logo screen.
    logo: bool,
    /// What NEXT previews, and its section label.
    next: Live,
    next_section: SharedString,
    /// The service item that comes next.
    next_item: SharedString,
}

pub(super) struct StageView {
    operator: WeakEntity<Operator>,
    info: StageInfo,
    clock: SharedString,
    now_theme: Arc<Theme>,
    next_theme: Arc<Theme>,
    _tick: Task<()>,
}

impl StageView {
    fn new(operator: WeakEntity<Operator>, cx: &mut Context<Self>) -> Self {
        let mut info = StageInfo::default();
        if let Some(op) = operator.upgrade() {
            info = op.read(cx).stage_info(cx);
            let live = op.read(cx).live.clone();
            cx.observe(&op, |this, _, cx| this.refresh(cx)).detach();
            cx.observe(&live, |this, _, cx| this.refresh(cx)).detach();
        }
        // Once a second, just after it turns: the clock, and a cleared countdown's time left.
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(until_next_second()).await;
                let ticked = this.update(cx, |this, cx| {
                    let clock: SharedString = time_of_day(&NSDate::now()).into();
                    if clock != this.clock {
                        this.clock = clock;
                        cx.notify();
                    }
                    this.refresh(cx);
                });
                if ticked.is_err() {
                    break;
                }
            }
        });
        Self {
            operator,
            info,
            clock: time_of_day(&NSDate::now()).into(),
            now_theme: stage_theme(0xffffff, true),
            next_theme: stage_theme(DIM, false),
            _tick: tick,
        }
    }

    /// Redraws only when what it shows changed: the operator notifies at a video's frame rate.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(op) = self.operator.upgrade() else { return };
        let info = op.read(cx).stage_info(cx);
        if info != self.info {
            self.info = info;
            cx.notify();
        }
    }
}

impl Render for StageView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        // Sizes are shares of the window's height, so it reads the same on any screen.
        let vh = f32::from(viewport.height) / 100.;
        let info = &self.info;
        let slide = |live: &Live, theme: &Arc<Theme>, height: f32, window: &mut Window| {
            let (text, group, theme) = (live.text.clone(), live.group.clone(), theme.clone());
            let live = Live { text, group, theme, ..Live::default() };
            let area = size(viewport.width, px(height * vh));
            div().flex_none().h(area.height).child(render_text(&live, area, window))
        };
        let joined = |parts: [&SharedString; 2]| {
            parts.into_iter().filter(|p| !p.is_empty()).map(|p| p.as_ref()).collect::<Vec<&str>>().join(" · ")
        };
        let now_line = joined([&info.title, &info.section]);
        let badge = match (info.black, info.cleared) {
            (true, _) => Some(("BLACK", rgb(0x525252), white())),
            _ if info.logo => Some(("LOGO", rgb(0x2563eb), white())),
            (false, true) => Some(("CLEARED", rgb(0xfbbf24), black())),
            _ => None,
        };
        let bar = |height: f32| h_flex().flex_none().h(px(height * vh)).px(px(2. * vh)).gap(px(2. * vh));
        v_flex()
            .size_full()
            .bg(black())
            .font_family(".SystemUIFont")
            .text_size(px(3.6 * vh))
            .text_color(rgb(DIM))
            .child(
                bar(8.)
                    .child(div().flex_1().min_w_0().truncate().text_color(white()).child(now_line))
                    .when_some(badge, |d, (text, bg, fg)| {
                        let pill = div().px(px(1.2 * vh)).rounded(px(0.6 * vh)).font_weight(FontWeight::BOLD);
                        d.child(pill.bg(bg).text_color(fg).child(text))
                    })
                    .when_some(info.countdown.clone(), |d, left| d.child(format!("Countdown {left}")))
                    .child(div().font_weight(FontWeight::BOLD).text_color(white()).child(self.clock.clone())),
            )
            .child(slide(&info.now, &self.now_theme, 60., window))
            .child(
                bar(6.)
                    .border_t_1()
                    .border_color(rgb(0x404040))
                    .text_size(px(3. * vh))
                    .child(div().flex_none().font_weight(FontWeight::BOLD).child("NEXT"))
                    .child(div().flex_1().min_w_0().truncate().child(info.next_section.clone()))
                    .when(!info.next_item.is_empty(), |d| {
                        d.child(div().min_w_0().truncate().child(format!("Then: {}", info.next_item)))
                    }),
            )
            .child(slide(&info.next, &self.next_theme, 26., window))
    }
}

#[cfg(test)]
mod tests {
    use super::{NSDate, stage_screen, time_of_day, until_next_second};

    fn screens(list: &[(&str, bool)]) -> Vec<(Option<String>, bool)> {
        list.iter().map(|(u, primary)| (Some(u.to_string()), *primary)).collect()
    }

    #[test]
    fn the_stage_never_shares_the_output_display() {
        let three = screens(&[("laptop", true), ("projector", false), ("stage", false)]);
        assert_eq!(stage_screen(Some("stage"), Some("projector"), &three), Some(2));
        assert_eq!(stage_screen(Some("projector"), Some("projector"), &three), None);
        // Gone: nothing until it comes back.
        assert_eq!(stage_screen(Some("tv"), Some("projector"), &three), None);
        // The operator's screen is a plain window, beside an output window there too.
        let laptop = screens(&[("laptop", true)]);
        assert_eq!(stage_screen(Some("laptop"), Some("laptop"), &laptop), Some(0));
    }

    #[test]
    fn with_nothing_chosen_the_stage_takes_a_free_display() {
        let three = screens(&[("laptop", true), ("projector", false), ("stage", false)]);
        assert_eq!(stage_screen(None, Some("projector"), &three), Some(2));
        let two = screens(&[("laptop", true), ("projector", false)]);
        assert_eq!(stage_screen(None, Some("projector"), &two), Some(0));
        assert_eq!(stage_screen(None, Some("laptop"), &screens(&[("laptop", true)])), Some(0));
        assert_eq!(stage_screen(None, None, &[]), None);
    }

    #[test]
    fn the_clock_reads_the_time_of_day() {
        let now = time_of_day(&NSDate::now());
        assert!(now.chars().any(char::is_numeric), "{now}");
        assert_ne!(now, time_of_day(&NSDate::dateWithTimeIntervalSinceNow(3600.)));
        let wait = until_next_second();
        assert!(wait.as_millis() > 0 && wait.as_millis() <= 1005, "{wait:?}");
    }
}
