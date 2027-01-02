use super::{group, in_card, operator, row_title, scaled, scaled_px, setting_row, swatches};
use crate::look::parts::{self, OpensMenu, picker, segmented};
use crate::operator::{
    Operator, SERMON_LENGTHS, StageChoices, StageColor, StageLanguage, StageLayout, StageLook, StageNext, StagePreview, StageText,
};
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// The operator's own choices, which the Stage menu changes too.
pub struct StageGroups {
    shown: Option<(StageChoices, StagePreview)>,
    _subscription: Option<Subscription>,
}

/// The preview's, at the Normal text size.
const PREVIEW_W: f32 = 380.;

impl StageGroups {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let operator = operator(cx);
        // The operator notifies of much that isn't the stage's.
        let subscription = operator.as_ref().map(|operator| cx.observe(operator, |this, operator, cx| this.look(&operator, cx)));
        let mut this = Self { shown: None, _subscription: subscription };
        if let Some(operator) = operator {
            this.look(&operator, cx);
        }
        this
    }

    fn look(&mut self, operator: &Entity<Operator>, cx: &mut Context<Self>) {
        let choices = operator.read(cx).stage_choices();
        if self.shown.as_ref().is_none_or(|(shown, _)| *shown != choices) {
            self.shown = Some((choices, StagePreview::new(choices)));
            cx.notify();
        }
    }
}

fn set(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Operator, &mut Window, &mut Context<Operator>)) {
    if let Some(operator) = operator(cx) {
        operator.update(cx, |operator, cx| f(operator, window, cx));
    }
}

fn set_look(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut StageLook)) {
    set(window, cx, |operator, window, cx| {
        let mut look = operator.stage_choices().look;
        f(&mut look);
        operator.set_stage_look(look, window, cx);
    });
}

type Choose<T> = fn(&mut Operator, T, &mut Window, &mut Context<Operator>);

/// A menu of `choices`, each with its name.
fn menu<T: Copy + PartialEq + 'static>(
    (id, name): (&'static str, SharedString),
    choices: Vec<(T, SharedString)>,
    chosen: T,
    choose: Choose<T>,
    cx: &App,
) -> impl IntoElement + use<T> {
    let shown = choices.iter().find(|(choice, _)| *choice == chosen).map_or(SharedString::default(), |(_, name)| name.clone());
    picker(id, name, shown, parts::NORMAL, cx).max_w(scaled(super::PICKER_W)).dropdown_menu(move |menu, _, _| {
        choices.iter().fold(menu, |menu, &(choice, ref name)| {
            let item = PopupMenuItem::new(name.clone()).checked(choice == chosen);
            menu.item(item.on_click(move |_, window, cx| set(window, cx, |operator, window, cx| choose(operator, choice, window, cx))))
        })
    })
}

impl Render for StageGroups {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((choices, preview)) = &self.shown else { return div() };
        let StageChoices { layout, language, look, sermon_minutes } = *choices;
        let wide = scaled_px(PREVIEW_W, cx).min(px(460.));
        let screen = size(wide, (wide * (9. / 16.)).round());
        let picture = div()
            .id("stage-preview")
            .role(Role::Image)
            .aria_label(t!("An example of the stage display"))
            .flex_none()
            .w(screen.width)
            .h(screen.height)
            .rounded(parts::PICTURE)
            .overflow_hidden()
            .child(preview.draw(screen, window, cx));
        let about = row_title(
            t!("What the band sees"),
            t!("An example, with the choices below. They are for the stage display on a screen and for every tablet, phone or TV \
                that shows it, which can choose its own under This screen. The audience never sees any of it."),
            cx,
        );
        let top = in_card(h_flex().flex_wrap().p_5().gap_5().child(picture).child(about.flex_1().min_w(scaled(180.))));

        let used = |used: bool, help: std::borrow::Cow<'static, str>| if used { help } else { t!("No effect in this layout") };
        let layouts = StageLayout::ALL.iter().map(|&(layout, _, name)| (layout, t!(name).into())).collect();
        let layouts = menu(("stage-layout", t!("Layout").into()), layouts, layout, Operator::set_stage_layout, cx);
        let texts = segmented(
            "stage-text",
            t!("Text size"),
            &StageText::ALL.map(|(_, _, name)| t!(name)),
            StageText::ALL.iter().position(|(text, ..)| *text == look.text).unwrap_or(0),
            |ix, window, cx| set_look(window, cx, |look| look.text = StageText::ALL[*ix].0),
            cx,
        );
        let nexts = segmented(
            "stage-next",
            t!("Next slide"),
            &StageNext::ALL.map(|(_, _, name)| t!(name)),
            StageNext::ALL.iter().position(|(next, ..)| *next == look.next).unwrap_or(0),
            |ix, window, cx| set_look(window, cx, |look| look.next = StageNext::ALL[*ix].0),
            cx,
        );
        let colors = swatches(
            "stage-color",
            t!("Colour of the words"),
            StageColor::ALL.map(|(color, _, name)| (t!(name).into(), 0x000000, color.rgb())),
            StageColor::ALL.iter().position(|(color, ..)| *color == look.color).unwrap_or(0),
            |ix, window, cx| set_look(window, cx, |look| look.color = StageColor::ALL[ix].0),
            cx,
        );
        let languages = StageLanguage::ALL.iter().map(|&(language, _, name)| (language, t!(name).into())).collect();
        let languages = menu(("stage-language", t!("Language").into()), languages, language, Operator::set_stage_language, cx);
        let lengths = SERMON_LENGTHS.iter().map(|&minutes| (minutes, t!("%{minutes} minutes", minutes = minutes).into())).collect();
        let lengths = menu(("stage-sermon", t!("Sermon length").into()), lengths, sermon_minutes, Operator::set_sermon_minutes, cx);
        let rows = [
            setting_row(t!("Layout"), t!("Also in the Stage menu. An item of the service can have a layout of its own."), layouts, cx),
            setting_row(
                t!("Text size"),
                used(layout.sizes_text(), t!("Large breaks a long line in two instead of making the words smaller.")),
                texts,
                cx,
            ),
            setting_row(
                t!("Next slide"),
                used(layout.shortens_next(), t!("The first line alone leaves more room for the words being sung.")),
                nexts,
                cx,
            ),
            setting_row(
                t!("Colour of the words"),
                used(layout != StageLayout::Timer, t!("Chords, timers and messages keep their own colours.")),
                colors,
                cx,
            ),
            setting_row(t!("Language"), t!("For songs and passages in two languages."), languages, cx),
            setting_row(
                t!("Sermon length"),
                t!("The sermon timer turns amber in the last 5 minutes, and red when the time is up."),
                lengths,
                cx,
            ),
        ];
        div().flex().flex_col().gap(px(super::MARGIN)).child(group([top.into_any_element()], cx)).child(group(rows.map(IntoElement::into_any_element), cx))
    }
}
