//! The loaded item's slides, as a list of words or a grid of pictures. Only those in view are built. A slide change
//! glides (`glide`): the frame moves to the slide now live while its words grow and the last one's shrink.
use super::glide::{Glide, Pose, Rows, framed, in_view, mix, reveal_ahead, word_scale};
use super::*;
use crate::look::palette::Palette;

/// In points at the Normal text size, but the radius and the outline.
struct Sizes {
    small: bool,
    pad_x: f32,
    pad_y: f32,
    large_pad_y: f32,
    /// Of the column with a slide's name, and the gap after it; at the smallest size the name is over the words.
    column: f32,
    gap: f32,
    words: f32,
    words_line: f32,
    large: f32,
    large_line: f32,
    radius: f32,
}

const WIDE: Sizes = Sizes {
    small: false, pad_x: 24., pad_y: 8., large_pad_y: 16., column: 66., gap: 20., words: 16., words_line: 1.42,
    large: 19., large_line: 1.52, radius: 24.,
};
const SMALL: Sizes = Sizes {
    small: true, pad_x: 16., pad_y: 8., large_pad_y: 13., column: 0., gap: 0., words: 14.5, words_line: 1.42,
    large: 15., large_line: 1.52, radius: 20.,
};

/// Over the words at the smallest size, with the space under it.
const LABEL_LINE: f32 = 21.;
/// Holds a slide's name with its tag under it, inside the outline at the Small text size too, whose pads are not smaller.
const LEAST_ROW: f32 = 60.;
/// From the top of a slide's words to its name beside them, while they are small and while they are large.
const NAME_DOWN: (f32, f32) = (3., 5.);
/// Between a slide's name and the tag under it.
const TAG_GAP: f32 = 4.;
const OUTLINE: f32 = 2.;
const BELOW: f32 = 8.;

/// A thumbnail's outline, and between it and the next.
const THUMB_LINE: f32 = 3.;
const THUMB_RADIUS: Pixels = px(parts::RADIUS + THUMB_LINE);
const THUMB_GAP: f32 = 15.;
const THUMB_ROW_GAP: f32 = 18.;
const CAPTION: f32 = 27.;
const MIN_THUMB: f32 = 190.;
const SMALL_MIN_THUMB: f32 = 160.;

/// The least height of a row while its words are small, and while they are large.
fn least_rows(sizes: &Sizes, k: f32) -> (f32, f32) {
    match sizes.small {
        true => (0., 0.),
        false => (LEAST_ROW * k, (LEAST_ROW + NAME_DOWN.1 - NAME_DOWN.0) * k + sizes.large_pad_y - sizes.pad_y),
    }
}

/// No output takes longer to draw a change, unless something covers it.
const HOLD: Duration = Duration::from_millis(50);

/// A second press this soon and this near is the end of a double click, also when the OS doesn't count it as one.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const NEAR: f32 = 10.;

fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a - b).magnitude() <= f64::from(NEAR)
}

/// What the rows were laid out for.
#[derive(Clone, Copy, PartialEq)]
struct Laid {
    width: f32,
    view: f32,
    k: f32,
    small: bool,
    /// None: a list.
    columns: Option<usize>,
    aspect: f32,
}

#[derive(Default)]
pub(super) struct Slides {
    glide: Glide,
    /// While an output has yet to draw the last change, no frame of a motion makes its frame late.
    held: Option<Task<()>>,
    scroll: ScrollHandle,
    rows: Rows,
    laid: Option<Laid>,
    /// The words are others than the rows were laid out for.
    changed: bool,
    /// Each slide's words as they break at the large size, which they keep while they grow or shrink.
    lines: Vec<Rc<[SharedString]>>,
    /// The top row in view and how much of it is above, to stay there when the rows change.
    top: (usize, f32),
    /// `Operator::too_small`, asked once in a motion.
    too_small: HashMap<usize, bool>,
    /// The slide the left button went down on, and where.
    pressed: Option<(usize, Point<Pixels>)>,
    /// When and where a slide was clicked last.
    clicked: Option<(Instant, Point<Pixels>)>,
    /// The slide whose menu the keyboard asked for: it opens once the slide is drawn in view.
    menu_asked: Option<usize>,
    /// `Operator::seen`, asked once a frame.
    seen: Tally,
    went_back: bool,
    /// The slide with that menu, and where in the pane it opened. A menu goes when its place does, so this one stays put
    /// while the slides move.
    menu: Option<(usize, Point<Pixels>)>,
}

impl Slides {
    /// The second press of a double click is none: the rows moved, so it is on another slide than the first.
    fn press(&mut self, ix: usize, e: &MouseDownEvent) {
        let again = |&(at, place): &(Instant, Point<Pixels>)| {
            near(place, e.position) && (e.click_count > 1 || at.elapsed() < DOUBLE_CLICK)
        };
        self.pressed = Some((ix, e.position));
        if self.clicked.as_ref().is_some_and(again) {
            (self.pressed, self.clicked) = (None, Some((Instant::now(), e.position)));
        }
    }

    /// The words changed: laid out again, still at the row they were at.
    pub(super) fn changed(&mut self) {
        self.changed = true;
        self.pressed = None;
    }

    /// How many slides are side by side.
    pub(super) fn columns(&self) -> usize {
        self.laid.and_then(|laid| laid.columns).unwrap_or(1)
    }

    /// Where the motion under way ends, at once.
    fn finish(&mut self, view: f32) {
        self.glide.finish();
        let (tops, y) = (self.rows.tops(&self.glide.pose), self.glide.y);
        let first = in_view(&tops, y, y + view).start;
        self.top = (first, y - tops[first]);
    }

    pub(super) fn start_at_top(&mut self) {
        self.laid = None;
        self.top = (0, 0.);
        self.pressed = None;
    }

    pub(super) fn qa_shows(&self, ix: usize) -> Option<bool> {
        self.laid.filter(|laid| laid.columns.is_none()).map(|_| self.shows(ix, 1.))
    }

    fn shows(&self, ix: usize, but: f32) -> bool {
        let Some(laid) = self.laid else { return false };
        let (row, tops) = (ix / laid.columns.unwrap_or(1), self.rows.tops(&self.glide.pose));
        tops.get(row).is_some_and(|&top| top >= self.glide.y - but) && tops.get(row + 1).is_some_and(|&end| end <= self.glide.y + laid.view + but)
    }

    fn frame(&self) -> f32 {
        let columns = self.laid.and_then(|laid| laid.columns).unwrap_or(1) as f32;
        self.glide.pose.row * columns + self.glide.pose.column
    }

    /// The slide the frame is on or on its way from, and whether anything still moves.
    pub(super) fn qa_frame(&self) -> (Option<f32>, bool) {
        ((self.glide.pose.shown > 0.).then_some(self.frame()), self.glide.moving() || self.changed || self.laid.is_none())
    }
}

impl Operator {
    /// The outputs with these feeds have a change to draw, which no frame of a motion may make late.
    pub(super) fn let_outputs_draw(&mut self, feeds: Vec<EntityId>, cx: &mut Context<Self>) {
        if feeds.is_empty() {
            return;
        }
        let go_on = |this: &mut Self, cx: &mut Context<Self>| {
            if this.slide_pane.held.take().is_some() && this.slide_pane.glide.moving() {
                this.redraw([Some(&this.panes.slides)], cx);
            }
        };
        let this = cx.weak_entity();
        output::once_drawn(feeds, move |cx| _ = this.update(cx, go_on), cx);
        self.slide_pane.held = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            _ = this.update(cx, go_on);
        }));
    }

    /// The slides' pane where the center's leaves room for it (`slides_at`), over that one and not in it: a frame of a
    /// motion draws the slides alone, and GPUI draws a view again with any inside it.
    pub(super) fn slides_in_place(&self) -> Canvas<Option<AnyElement>> {
        let (at, pane) = (self.slides_at.clone(), self.panes.slides.clone());
        canvas(
            move |_, window, cx| {
                let at = at.get()?;
                let mut slides = cached_pane(&pane, window);
                slides.prepaint_as_root(at.origin, at.size.into(), window, cx);
                Some(slides)
            },
            |_, slides, window, cx| {
                if let Some(mut slides) = slides {
                    slides.paint(window, cx);
                }
            },
        )
        .absolute()
        .size_0()
    }

    pub(super) fn render_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (operator, this) = (cx.entity(), cx.weak_entity());
        let slides = container_query(move |size, window, cx| {
            operator.update(cx, |this, cx| this.render_slides_in(size, window, cx))
        });
        // One menu for them all, so a slide costs no more to draw.
        let menu = move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
            match this.update(cx, |this, _| this.menu_slide.take()) {
                Ok(Some(ix)) => slide_menu(menu, this.clone(), ix, cx),
                _ => menu,
            }
        };
        v_flex()
            .id("slides")
            .relative()
            .size_full()
            .role(Role::List)
            .aria_label(t!("Slides"))
            .track_focus(&self.slides_focus)
            .key_context(KeyContext::parse("Rows SlideRows").unwrap())
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_cue(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_cue(-1, cx)))
            .on_action(cx.listener(|this, _: &ShowSelected, window, cx| {
                if !this.locked_out(window, cx) {
                    this.show_unless_up(this.cue.or(this.live_ix).unwrap_or(0), cx);
                }
            }))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
                window.prevent_default();
            }))
            .child(slides)
            .children(frame::rows_ring(&self.slides_focus, window, cx))
            .context_menu(menu)
    }

    fn render_slides_in(&mut self, size: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = f32::from(scaled_px(1., cx));
        let small = Frame::of(window).small();
        let sizes = if small { SMALL } else { WIDE };
        let (width, view, aspect) = (f32::from(size.width), f32::from(size.height), self.output_aspect(cx));
        let columns = self.thumbnails.then(|| grid_layout(width - 2. * sizes.pad_x, small).0);
        let laid = Laid { width, view, k, small, columns, aspect };
        let (seen, went_back) = (self.seen(cx), self.went_back());
        let pane = &mut self.slide_pane;
        (pane.seen, pane.went_back) = (seen, went_back);
        let new = pane.changed || pane.laid != Some(laid) || pane.rows.0.len() != self.slides.len().div_ceil(columns.unwrap_or(1));
        // The live row stays in view when the rows change, unless the operator had scrolled away from it.
        let framed_ix = self.live_ix.or(self.cue);
        let mut was_shown = false;
        if let Some(old) = pane.laid.filter(|_| new) {
            was_shown = pane.glide.ends_in_view(&pane.rows, old.view);
            pane.finish(old.view);
        }
        if new {
            self.lay_out(laid, &sizes, window, cx);
        }

        let next = self.tagged_next();
        let per_row = columns.unwrap_or(1);
        let to = Pose::of(self.live_ix, next, seen == Tally::Live, per_row);
        let target = self.scroll_target.take().or(framed_ix.filter(|_| was_shown));
        let pane = &mut self.slide_pane;
        let y = -f32::from(pane.scroll.offset().y);
        if (y - pane.glide.y).abs() > 0.5 && !new {
            pane.glide.scrolled(y);
        }
        let end = pane.rows.tops(&to);
        let now = Instant::now();
        let place = |pose: &Pose| pose.row * per_row as f32 + pose.column;
        let ahead = pane.glide.soon(now).map(|_| place(&to) >= place(pane.glide.goal()));
        let last = self.slides.len().saturating_sub(1);
        let shows = |ix: usize, y: f32| {
            let next = next.filter(|&next| next > ix && next / per_row <= ix / per_row + 1).unwrap_or(ix);
            let ahead = match ahead {
                Some(true) => (next + per_row).min(last),
                Some(false) => ix.saturating_sub(1 + per_row),
                None => return glide::reveal(&end, ix / per_row, next / per_row, y, view),
            };
            reveal_ahead(&end, ix / per_row, next / per_row, ahead / per_row, y, view)
        };
        if new {
            let y = glide::clamp_scroll(&end, end[pane.top.0.min(end.len() - 1)] + pane.top.1, view);
            pane.glide.rest(to, target.map_or(y, |ix| shows(ix, y)));
        } else if target.is_some() || pane.glide.goal() != &to {
            let y = match target {
                Some(ix) => shows(ix, pane.glide.y),
                None => glide::clamp_scroll(&end, pane.glide.goal_y(), view),
            };
            if pane.glide.goal() != &to || pane.glide.goal_y() != y {
                if target.is_some() && pane.glide.soon(now).is_some() && !cx.reduce_motion() {
                    pane.glide.keep_up(&to, per_row, &pane.rows, view);
                }
                let tops = pane.rows.tops(&pane.glide.pose);
                pane.glide.go(to, y, view, |y| in_view(&tops, y, y + view), cx.reduce_motion(), now);
            }
        }
        let menu = pane.menu_asked.take().filter(|&ix| ix <= last);
        if let Some(ix) = menu {
            pane.glide.finish();
            pane.glide.y = glide::reveal(&end, ix / per_row, ix / per_row, pane.glide.y, view);
        }
        if !pane.glide.travels() {
            pane.too_small.clear();
        }
        pane.glide.step(now, pane.held.is_some());
        if pane.held.is_none() {
            crate::qa::glide(pane.glide.moving(), pane.glide.travels());
            if pane.glide.moving() {
                window.request_animation_frame();
            }
        }

        if let Some(live) = self.live_ix {
            crate::qa::live_drawn(|| (live, (pane.frame() - live as f32).abs(), pane.shows(live, 4.)));
        }

        let tops = pane.rows.tops(&pane.glide.pose);
        let y = pane.glide.y;
        pane.scroll.set_offset(point(px(0.), px(-y)));
        let rows = in_view(&tops, y, y + view);
        pane.top = (rows.start, y - tops[rows.start]);
        if let Some(ix) = menu {
            let (left, gap) = match columns {
                Some(columns) => {
                    let (_, w) = grid_layout(width - 2. * sizes.pad_x, small);
                    ((ix % columns) as f32 * (w + THUMB_GAP), THUMB_ROW_GAP)
                }
                None => (0., 0.),
            };
            let under = (tops[ix / per_row + 1] - gap - y).min(view);
            pane.menu = Some((ix, point(px(sizes.pad_x + left), px(under - 1.))));
            let slide = self.row_menu.slide.clone();
            window.defer(cx, move |window, cx| slide.dispatch_action(&ShowContextMenu, window, cx));
        } else if self.focus.is_focused(window) {
            pane.menu = None;
        }
        // After the slides' own: GPUI drops the click of a slide that moved from under the pointer since the press, or
        // with a key pressed in between.
        let up = cx.listener(|this, e: &MouseUpEvent, window, cx| this.click_pressed(|_, at| near(at, e.position), window, cx));
        let up = Rc::new(up);
        let content = div().relative().w_full().h(px(*tops.last().unwrap_or(&0.) + BELOW)).map(|d| match columns {
            Some(columns) => self.grid_content(d, &laid, columns, rows, &tops, window, cx),
            None => self.list_content(d, &laid, &sizes, rows, &tops, window, cx),
        });
        let this = cx.weak_entity();
        let menu = self.slide_pane.menu.map(|(ix, at)| {
            div()
                .id("slide-menu")
                .track_focus(&self.row_menu.slide)
                .absolute()
                .left(at.x)
                .top(at.y)
                .size(px(1.))
                .context_menu(move |menu, _, cx| slide_menu(menu, this.clone(), ix, cx))
        });
        let rows = div()
            .id("slide-rows")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.slide_pane.scroll)
            .on_mouse_up(MouseButton::Left, { let up = up.clone(); move |e, window, cx| up(e, window, cx) })
            .on_mouse_up_out(MouseButton::Left, move |e, window, cx| up(e, window, cx))
            .child(content);
        div().relative().size_full().child(rows).children(menu).into_any_element()
    }

    /// The live slide's menu, or the first one's, as a right click on it opens it.
    pub(super) fn open_slide_menu(&mut self, cx: &mut Context<Self>) {
        if !self.slides.is_empty() && self.slides_editable() && !self.editing() {
            self.slide_pane.menu_asked = Some(self.live_ix.unwrap_or(0));
            self.redraw([Some(&self.panes.slides)], cx);
        }
    }

    fn lay_out(&mut self, laid: Laid, sizes: &Sizes, window: &Window, cx: &App) {
        let k = laid.k;
        let pane = &mut self.slide_pane;
        (pane.laid, pane.changed) = (Some(laid), false);
        pane.lines.clear();
        if let Some(columns) = laid.columns {
            let height = thumb_height(&laid, sizes) + THUMB_ROW_GAP;
            pane.rows = Rows(vec![(height, height); self.slides.len().div_ceil(columns)]);
            return;
        }
        let room = px(laid.width - 2. * sizes.pad_x - (sizes.column + sizes.gap) * k);
        let font = Font { weight: FontWeight::EXTRA_BOLD, ..font(cx.theme().font_family.clone()) };
        let mut wrapper = window.text_system().line_wrapper(font, px(sizes.large * k));
        let mut lines = |text: &str| -> Rc<[SharedString]> {
            let mut lines: Vec<SharedString> = vec![];
            for line in plain_text(text).lines() {
                let mut from = 0;
                for end in wrapper.wrap_line(&[LineFragment::text(line)], room, IndentAdjustment::NoIndent) {
                    lines.push(line[from..end.ix].trim_end().to_string().into());
                    from = end.ix;
                }
                lines.push(line[from..].to_string().into());
            }
            lines.into()
        };
        pane.lines = self.slides.iter().map(|slide| match slide.text.is_empty() {
            true => Rc::from([SharedString::from(t!("Background only"))]),
            false => lines(&slide.text),
        }).collect();
        let over = if sizes.small { LABEL_LINE * k } else { 0. };
        let (least, least_large) = least_rows(sizes, k);
        pane.rows = Rows(pane.lines.iter().map(|lines| {
            let height = |size: f32, line: f32, pad: f32| over + lines.len() as f32 * size * line * k + 2. * pad;
            (
                height(sizes.words, sizes.words_line, sizes.pad_y).max(least),
                height(sizes.large, sizes.large_line, sizes.large_pad_y).max(least_large),
            )
        }).collect());
    }

    fn is_too_small(&mut self, ix: usize, window: &Window, cx: &App) -> bool {
        if let Some(&small) = self.slide_pane.too_small.get(&ix) {
            return small;
        }
        let small = self.too_small(ix, window, cx);
        self.slide_pane.too_small.insert(ix, small);
        small
    }

    /// A slide as a screen reader and a click have it, `id` its element's.
    fn slide_button(&self, id: &'static str, ix: usize, small: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let cued = self.slide_pane.glide.goal().lit(ix).next == 1.;
        let tally = Tally::of(Some(ix) == self.live_ix, cued, self.slide_pane.seen, self.slide_pane.went_back);
        div()
            .id((id, ix))
            .role(Role::Button)
            .aria_label(slide_name(&self.slides[ix], small, tally))
            .absolute()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, _| this.menu_slide = Some(ix)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, e, _, _| this.slide_pane.press(ix, e)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| match e.mouse_position() {
                Some(_) => this.click_pressed(|pressed, _| pressed == ix, window, cx),
                None => this.click_slide(ix, window, cx),
            }))
    }

    /// Shows the slide the button went down on, if `is` it.
    fn click_pressed(&mut self, is: impl Fn(usize, Point<Pixels>) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((ix, at)) = self.slide_pane.pressed.take().filter(|&(ix, at)| is(ix, at)) {
            self.slide_pane.clicked = Some((Instant::now(), at));
            self.click_slide(ix, window, cx);
        }
    }

    fn click_slide(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.row_menu.in_library = false;
        if !self.locked_out(window, cx) {
            self.show(ix, cx);
        }
    }

    /// LIVE (or why it isn't seen), NEXT or READY.
    fn slide_tag(&self, ix: usize, cx: &App) -> Option<Div> {
        let glide = &self.slide_pane.glide;
        let tally = Tally::of(glide.pose.live == Some(ix), glide.pose.next == Some(ix), self.slide_pane.seen, self.slide_pane.went_back)?;
        // In a row of its own: in a column a word wider than it would break.
        Some(div().flex_none().flex().child(tally.tag(cx).opacity(glide.opacity)))
    }

    #[expect(clippy::too_many_arguments)]
    fn list_content(
        &mut self,
        content: Div,
        laid: &Laid,
        sizes: &Sizes,
        rows: Range<usize>,
        tops: &[f32],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = crate::look::palette(cx);
        let pose = &self.slide_pane.glide.pose;
        let (top, height) = framed(tops, pose.row);
        let frame = (pose.shown > 0.).then(|| {
            div().absolute().left_0().right_0().top(px(top)).h(px(height)).rounded(px(sizes.radius)).bg(palette.panel)
                .border(px(OUTLINE)).border_color(frame_color(pose.red, palette))
                .opacity(pose.shown * self.slide_pane.glide.opacity)
        });
        let content = content.children(frame);
        let parts = if sizes.small { section_parts(&self.slides) } else { vec![] };
        rows.fold(content, |content, ix| {
            let small = self.is_too_small(ix, window, cx);
            let part = parts.get(ix).copied().flatten();
            let row = self.slide_row(ix, part, small, laid.k, sizes, cx).top(px(tops[ix])).h(px(tops[ix + 1] - tops[ix]));
            content.child(row)
        })
    }

    fn slide_row(
        &self,
        ix: usize,
        part: Option<(usize, usize)>,
        small: bool,
        k: f32,
        sizes: &Sizes,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::look::palette(cx);
        let (slide, lit) = (&self.slides[ix], self.slide_pane.glide.pose.lit(ix));
        let strong = lit.large.max(lit.next);
        let pad = mix(sizes.pad_y, sizes.large_pad_y, lit.large);
        let starts = ix == 0 || self.slides[ix - 1].label != slide.label;
        let label = (!slide.label.is_empty() && (starts || sizes.small)).then(|| {
            div()
                .typed(Type::Label)
                .text_color(mix_color(palette.secondary, palette.text, lit.large))
                .truncate()
                .child(slide.label.clone())
        });
        let tag = self.slide_tag(ix, cx);
        let head = match sizes.small {
            true => h_flex()
                .top(px(pad))
                .right(px(sizes.pad_x))
                .h(px((LABEL_LINE - 3.) * k))
                .gap_2()
                .children(label.map(|label| label.min_w_0()))
                .children(part.map(|(n, of)| {
                    div().flex_none().typed(Type::Small).text_color(palette.secondary).child(format!("{n}/{of}"))
                }))
                .children(tag),
            false => v_flex()
                .top(px(pad + mix(NAME_DOWN.0, NAME_DOWN.1, lit.large) * k))
                .w(px((sizes.column + sizes.gap - 4.) * k))
                .items_start()
                .gap(px(TAG_GAP))
                .children(label.map(|label| label.max_w_full()))
                .children(tag),
        };
        let (size, line) = match lit.large {
            0. => (sizes.words * k, sizes.words * sizes.words_line * k),
            large => (
                sizes.large * k * word_scale(sizes.words / sizes.large, large),
                mix(sizes.words * sizes.words_line, sizes.large * sizes.large_line, large) * k,
            ),
        };
        // The weight it ends with, from the start: there is none between the two.
        let grows = self.slide_pane.glide.goal().lit(ix).large == 1.;
        let words = Words {
            lines: self.slide_pane.lines[ix].clone(),
            font: Font {
                weight: if grows { FontWeight::EXTRA_BOLD } else { FontWeight::BOLD },
                style: if slide.text.is_empty() { FontStyle::Italic } else { FontStyle::Normal },
                ..font(cx.theme().font_family.clone())
            },
            size: px(size),
            line: px(line),
        };
        let above = if sizes.small { LABEL_LINE * k } else { 0. };
        let (hover, hover_words) = (palette.hover, palette.secondary);
        self.slide_button("slide", ix, small, cx)
            .left_0()
            .right_0()
            .rounded(px(sizes.radius))
            .text_color(mix_color(palette.faded, palette.text, strong))
            .when(strong == 0., |d| d.hover(move |d| d.bg(hover).text_color(hover_words)))
            .when(strong > 0. && lit.large == 0., |d| d.hover(move |d| d.bg(hover)))
            .child(head.absolute().left(px(sizes.pad_x)))
            .child(
                words
                    .paint()
                    .absolute()
                    .top(px(pad + above))
                    .left(px(sizes.pad_x + (sizes.column + sizes.gap) * k))
                    .right(px(sizes.pad_x))
                    .h(px(line * self.slide_pane.lines[ix].len() as f32)),
            )
            .when(small, |d| d.child(div().absolute().top(px(pad + 4.)).right(px(5.)).child(small_text_icon(ix, cx))))
    }

    #[expect(clippy::too_many_arguments)]
    fn grid_content(
        &mut self,
        content: Div,
        laid: &Laid,
        columns: usize,
        rows: Range<usize>,
        tops: &[f32],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let sizes = if laid.small { SMALL } else { WIDE };
        let palette = crate::look::palette(cx);
        let (_, w) = grid_layout(laid.width - 2. * sizes.pad_x, laid.small);
        let picture = size(px(w - 2. * THUMB_LINE), px((w - 2. * THUMB_LINE) / laid.aspect));
        let left = |column: f32| px(sizes.pad_x + column * (w + THUMB_GAP));
        let parts = section_parts(&self.slides);
        let content = (rows.start * columns..(rows.end * columns).min(self.slides.len())).fold(content, |content, ix| {
            let small = self.is_too_small(ix, window, cx);
            let thumb = self.render_thumb(ix, parts[ix], small, picture, window, cx);
            content.child(thumb.w(px(w)).top(px(tops[ix / columns])).left(left((ix % columns) as f32)))
        });
        let pose = &self.slide_pane.glide.pose;
        // Over the pictures: they are opaque, and it crosses them.
        content.when(pose.shown > 0., |d| {
            d.child(
                div()
                    .absolute()
                    .left(left(pose.column))
                    .top(px(framed(tops, pose.row).0))
                    .w(px(w))
                    .h(picture.height + px(2. * THUMB_LINE))
                    .rounded(THUMB_RADIUS)
                    .border(px(THUMB_LINE))
                    .border_color(frame_color(pose.red, palette))
                    .opacity(pose.shown * self.slide_pane.glide.opacity),
            )
        })
    }

    /// `part`: (n, of) for one slide of a section split over several.
    fn render_thumb(
        &self,
        ix: usize,
        part: Option<(usize, usize)>,
        small: bool,
        picture: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
                let slide = render_rounded(&self.slide_live(ix).unwrap_or_default(), picture, Motion::Still, parts::PICTURE, window, cx);
        let palette = crate::look::palette(cx);
        let (goal, lit) = (self.slide_pane.glide.goal(), self.slide_pane.glide.pose.lit(ix));
        // The frame itself is on it when nothing of this item is live.
        let next = if goal.lit(ix).large == 1. { 0. } else { lit.next };
        let outline = Rgba { a: palette.ring.a * next, ..palette.ring };
        let hover = palette.line;
        self.slide_button("thumb", ix, small, cx)
            .flex()
            .flex_col()
            .child(
                div()
                    // GPUI redraws a view for a hover only of an element with an id.
                    .id("picture")
                    .h(picture.height + px(2. * THUMB_LINE))
                    .rounded(THUMB_RADIUS)
                    .border(px(THUMB_LINE))
                    .border_color(outline)
                    .when(next == 0., |d| d.hover(move |d| d.border_color(hover)))
                    .child(slide),
            )
            .child(
                h_flex()
                    .h(scaled(CAPTION))
                    .pt_2()
                    .px_1()
                    .gap_2()
                    .typed(Type::Label)
                    .child(div().flex_none().text_color(palette.secondary).child((ix + 1).to_string()))
                    .child(div().min_w_0().truncate().child(self.slides[ix].label.clone()))
                    .children(part.map(|(n, of)| {
                        div().flex_none().typed(Type::Small).text_color(palette.secondary).child(format!("{n}/{of}"))
                    }))
                    .child(div().flex_1())
                    .when(small, |d| d.child(small_text_icon(ix, cx)))
                    .children(self.slide_tag(ix, cx)),
            )
    }
}

/// Nothing to offer, no menu.
pub(super) fn slide_menu(menu: PopupMenu, this: WeakEntity<Operator>, ix: usize, cx: &App) -> PopupMenu {
    if !this.upgrade().is_some_and(|this| this.read(cx).slides_editable()) {
        return menu;
    }
    menu.item(PopupMenuItem::new(t!("Edit this slide")).on_click(move |_, window, cx| {
        _ = this.update(cx, |this, cx| this.edit_slide(ix, window, cx));
    }))
}

/// A slide's words, a line each, at any size.
struct Words {
    lines: Rc<[SharedString]>,
    font: Font,
    size: Pixels,
    line: Pixels,
}

impl Words {
    /// In the colour of the element around it, which the pointer may change.
    fn paint(self) -> Canvas<()> {
        let Words { lines, font, size, line } = self;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let color = window.text_style().color;
                for (n, text) in lines.iter().enumerate() {
                    let run = TextRun {
                        len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(text.clone(), size, &[run], None);
                    let at = bounds.origin + point(px(0.), line * n as f32);
                    if let Err(e) = shaped.paint(at, line, TextAlign::Left, None, window, cx) {
                        log::error!("can't draw a slide's words: {e:#}");
                    }
                }
            },
        )
    }
}

fn mix_color(a: Rgba, b: Rgba, t: f32) -> Hsla {
    Rgba { r: mix(a.r, b.r, t), g: mix(a.g, b.g, t), b: mix(a.b, b.b, t), a: mix(a.a, b.a, t) }.into()
}

fn frame_color(red: f32, palette: &Palette) -> Hsla {
    mix_color(palette.ring, palette.live, red)
}

/// How many thumbnails are side by side in `width`, and how wide each is.
fn grid_layout(width: f32, small: bool) -> (usize, f32) {
    let least = if small { SMALL_MIN_THUMB } else { MIN_THUMB };
    let columns = ((width + THUMB_GAP) / (least + THUMB_GAP)).floor().max(1.) as usize;
    (columns, ((width - THUMB_GAP * (columns - 1) as f32) / columns as f32).max(least / 4.))
}

fn thumb_height(laid: &Laid, sizes: &Sizes) -> f32 {
    let (_, w) = grid_layout(laid.width - 2. * sizes.pad_x, laid.small);
    (w - 2. * THUMB_LINE) / laid.aspect + 2. * THUMB_LINE + CAPTION * laid.k
}

#[cfg(test)]
mod tests {
    use super::{MIN_THUMB, NAME_DOWN, OUTLINE, TAG_GAP, THUMB_GAP, Type, WIDE, grid_layout, least_rows};

    #[test]
    fn a_name_and_its_tag_fit_beside_one_line() {
        // At the Small, Normal and Large text sizes.
        for k in [0.875, 1., 1.25] {
            // `parts::tag`: its text, a point of padding and a border.
            let name_and_tag = Type::Label.line() * k + TAG_GAP + Type::Tag.line() * k + 4.;
            let (small, large) = least_rows(&WIDE, k);
            for (row, pad, down) in [(small, WIDE.pad_y, NAME_DOWN.0), (large, WIDE.large_pad_y, NAME_DOWN.1)] {
                let left = row - OUTLINE - (pad + down * k + name_and_tag);
                assert!(left >= 2., "{k}: {left} points under the tag");
            }
        }
    }

    #[test]
    fn grid_fills_the_width() {
        for width in [120., 190., 394., 395., 600., 1000., 1700.] {
            let (columns, w) = grid_layout(width, false);
            assert!(columns == 1 || w >= MIN_THUMB, "{width}: {columns} x {w}");
            assert!((w * columns as f32 + THUMB_GAP * (columns - 1) as f32 - width).abs() < 0.01 || width < MIN_THUMB);
        }
        assert_eq!(grid_layout(394., false).0, 1);
        assert_eq!(grid_layout(395., false).0, 2);
        // The middle part at 1440 by 900, and at 980 by 600.
        assert_eq!(grid_layout(626., false).0, 3);
        assert_eq!(grid_layout(350., true).0, 2);
    }
}
