use super::{PICKER_W, group, in_card, library, over_group, report, row_title, scaled, scaled_px};
use crate::library::OperatorWindow;
use crate::look::double_click::repeated;
use crate::look::dialog::{self, Question, TextQuestion, ask_final};
use crate::look::notice::Notice;
use crate::look::parts::{self, OpensMenu, Tag, Type, Typed, icon_button, picker, pill, quiet_danger, switch, tag, words};
use crate::operator::{ToggleOutput, lines_label};
use crate::outputs::{self, Backdrop, KEY_COLOURS, Look, Output, Target};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::Cell;

thread_local! {
    /// The output just added: its *Where it shows* takes the focus when it is first drawn.
    static ADDED: Cell<Option<usize>> = const { Cell::new(None) };
}

const SWITCH_W: f32 = 44.;
const TARGET_W: f32 = 130.;
/// The display menu's width when the row has room: a display's full name fits.
const TARGET_WIDE: f32 = 260.;
const NAME_MIN_W: f32 = 96.;
const LOOK_W: f32 = 140.;
const ACTIONS_W: f32 = 60.;
const ROW_PAD: f32 = 20.;
const GAP: f32 = 12.;

fn target_cell() -> Div {
    div().w(px(TARGET_WIDE)).min_w(scaled(TARGET_W))
}

/// An output's name, menus and buttons fit beside each other; else its menus go below its name.
fn in_columns(window: &Window, cx: &App) -> bool {
    let words = scaled_px(TARGET_W + LOOK_W + ACTIONS_W, cx);
    let need = words + px(2. * ROW_PAD + SWITCH_W + NAME_MIN_W + 4. * GAP + 2.);
    need <= window.viewport_size().width - super::sidebar_w(cx) - px(super::MARGIN + 2.)
}

fn column_name(text: Cow<'static, str>, cx: &App) -> Div {
    div().typed(Type::Label).text_color(crate::look::secondary(false, cx)).truncate().child(words(text))
}

const LOOK_LABEL_W: f32 = 112.;

fn edit_outputs(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Vec<Output>)) {
    let (db, prefs) = library(cx);
    let mut list = prefs.read(cx).outputs.clone();
    f(&mut list);
    if report(db.set_setting("outputs", &outputs::to_setting(&list)), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.outputs = list;
            cx.notify();
        });
    }
}

/// Asks first if the audience sees it: its window closes at once.
fn remove_output(i: usize, window: &mut Window, cx: &mut App) {
    let outputs = &library(cx).1.read(cx).outputs;
    let Some(name) = outputs.get(i).map(|o| o.name.clone()) else { return };
    if !super::operator(cx).is_some_and(|operator| operator.read(cx).shows_output(i, cx)) {
        return take_output_away(i, false, window, cx);
    }
    let question = Question::new(
        t!("Remove \"%{name}\"?", name = name),
        t!("It is showing now. Its window closes at once."),
        t!("Remove"),
    );
    ask_final(question, window, cx, move |window, cx| take_output_away(i, true, window, cx));
}

fn take_output_away(i: usize, showing: bool, window: &mut Window, cx: &mut App) {
    let Some(output) = library(cx).1.read(cx).outputs.get(i).cloned() else { return };
    let text = t!("Removed \"%{name}\"", name = output.name);
    edit_outputs(window, cx, |list| _ = list.remove(i));
    Notice::undo(text, move |window, cx| {
        let output = output.clone();
        edit_outputs(window, cx, move |list| list.insert(i.min(list.len()), output));
        // It opens by itself beside another that is showing; after the only one, the outputs were hidden.
        window.defer(cx, move |_, cx| {
            let Some(operator) = super::operator(cx).filter(|_| showing) else { return };
            if !operator.update(cx, |operator, cx| operator.output_in_use(cx))
                && let Some(operator) = cx.try_global::<OperatorWindow>().map(|w| w.0)
            {
                _ = operator.update(cx, |_, window, cx| window.dispatch_action(Box::new(ToggleOutput), cx));
            }
        });
    })
    .show(window, cx);
}

fn edit_looks(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Vec<Look>, &mut Vec<Output>)) {
    let (db, prefs) = library(cx);
    let (mut looks, mut list) = (prefs.read(cx).looks.clone(), prefs.read(cx).outputs.clone());
    f(&mut looks, &mut list);
    let saved = db
        .set_setting("looks", &outputs::to_setting(&looks))
        .and_then(|()| db.set_setting("outputs", &outputs::to_setting(&list)));
    if report(saved, window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            (p.looks, p.outputs) = (looks, list);
            cx.notify();
        });
    }
}

fn edit_look(name: &str, window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Look)) {
    edit_looks(window, cx, |looks, _| {
        if let Some(look) = looks.iter_mut().find(|l| l.name == name) {
            f(look)
        }
    });
}

fn ask_name(
    title: Cow<'static, str>,
    current: &str,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(String, &mut Window, &mut App) -> Result<(), SharedString> + 'static,
) {
    let value = current.to_string();
    let question = TextQuestion { title: title.into(), sample: SharedString::default(), value, main: t!("Rename").into() };
    dialog::ask_text(question, window, cx, move |name, window, cx| {
        let name = name.chars().take(60).collect::<String>();
        if name.is_empty() { Err(t!("It needs a name.").into()) } else { done(name, window, cx) }
    });
}

fn free_name(wanted: &str, looks: &[Look]) -> String {
    let taken = |n: &str| looks.iter().any(|l| l.name == n);
    std::iter::once(wanted.to_string())
        .chain((2..).map(|n| format!("{wanted} {n}")))
        .find(|n| !taken(n))
        .expect("an unused number")
}

fn describe(look: &Look, themes: &[std::sync::Arc<crate::theme::Theme>]) -> String {
    let theme = look.theme.and_then(|id| themes.iter().find(|t| t.id == id));
    let theme = theme.map_or(t!("Slide's own theme"), |t| t!("%{theme} theme", theme = t.name));
    let background = match look.background {
        Backdrop::Chroma => t!("%{colour} background", colour = key_name(look.chroma)),
        b => t!(b.label()),
    };
    let shown: Vec<_> = [
        (look.text, t!("text")),
        (look.media, t!("media")),
        (look.message, t!("message")),
        (look.overlay, t!("overlay")),
        (look.captions && crate::platform::SPEECH, t!("captions")),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    let shown = if shown.is_empty() { t!("nothing").into_owned() } else { shown.join(", ") };
    format!("{theme} · {background} · {shown}")
}

fn key_name(chroma: u32) -> String {
    KEY_COLOURS.iter().find(|(c, _)| *c == chroma).map_or(format!("#{chroma:06X}"), |&(_, name)| t!(name).into_owned())
}

/// The page's first part, the outputs, and its last, their looks.
pub fn render(window: &mut Window, cx: &mut App) -> [AnyElement; 2] {
    let columns = in_columns(window, cx);
    let prefs = library(cx).1.read(cx).clone();
    let looks = prefs.all_looks();
    let primary = crate::platform::primary_display(cx).map(|d| d.id());
    let displays: Vec<(Option<String>, String)> = cx
        .displays()
        .iter()
        .enumerate()
        .map(|(ix, d)| (d.uuid().ok().map(|u| u.to_string()), crate::operator::display_name(ix, d, primary)))
        .collect();
    let output_rows: Vec<AnyElement> =
        prefs.outputs.iter().enumerate().map(|(i, o)| output_row(i, o, &displays, &looks, columns, window, cx)).collect();
    let looks_open = window.use_keyed_state("looks-open", cx, |_, _| false);
    let folded = !*looks_open.read(cx);
    let section = |title: Option<Cow<'static, str>>, help: Cow<'static, str>, add: AnyElement, body: Div| {
        v_flex().gap_3().child(over_group(title.map(Into::into), Some(help.into()), Some(add), cx)).child(body).into_any_element()
    };
    let add_output = pill(Button::new("add-output"), true).icon(IconName::Plus).label(t!("Add output")).on_click(|click, window, cx| {
        if repeated(click) {
            return;
        }
        edit_outputs(window, cx, |list| {
            let name = t!("Output %{n}", n = list.len() + 1).into_owned();
            ADDED.set(Some(list.len()));
            // Off until where it shows is chosen: beside an output that is showing it would open at once.
            list.push(Output { name, target: Target::Window, enabled: false, ..Output::default() });
        })
    });
    let builtin_rows = looks.iter().filter(|l| outputs::built_in(&l.name)).map(|l| {
        let texts = row_title(outputs::look_label(&l.name).into_owned(), describe(l, &prefs.themes), cx).flex_1();
        let built_in = tag(t!("Built in"), Tag::Quiet, cx);
        h_flex().px_5().py_3().gap_5().child(texts).child(built_in).into_any_element()
    });
    let own_rows: Vec<AnyElement> = prefs.looks.iter().enumerate().map(|(ix, l)| look_row(ix, l, &prefs.themes, cx)).collect();
    let copy_from: Vec<String> = looks.iter().map(|l| l.name.clone()).collect();
    let new_look = pill(Button::new("new-look"), true).icon(IconName::Plus).label(t!("New look")).dropdown_caret(true).dropdown_menu(
        move |menu, _, _| {
            copy_from.iter().fold(menu, |menu, name| {
                let name = name.clone();
                let label = t!("Copy of %{name}", name = outputs::look_label(&name));
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let prefs = library(cx).1.read(cx).clone();
                    let mut look = outputs::find(&prefs.all_looks(), &name).clone();
                    // A new look's name is the user's from here on, so it is made in the language showing.
                    let wanted = t!("%{name} copy", name = outputs::look_label(&name));
                    look.name = free_name(&wanted, &prefs.all_looks());
                    edit_looks(window, cx, |looks, _| looks.push(look));
                }))
            })
        },
    );
    [
        section(
            None,
            t!(
                "An output is a screen or window that shows your slides, such as the projector. %{keys} shows or hides every output that is turned on. The first one is for the audience: it plays video sound, and goes black if the projector disconnects.",
                keys = crate::operator::key_label("secondary-shift-o")
            ) + if crate::platform::places_windows(cx) {
                Cow::Borrowed("")
            } else {
                Cow::Owned(format!(
                    " {}",
                    t!("Your system opens each output as a window: drag it onto its display and click Fill screen.")
                ))
            },
            add_output.into_any_element(),
            group(columns.then(|| output_header(cx)).into_iter().chain(output_rows), cx),
        ),
        v_flex()
            .gap_3()
            .child(parts::expander(
                parts::pill(Button::new("looks"), true)
                    .ghost()
                    .self_start()
                    .icon(if folded { IconName::ChevronRight } else { IconName::ChevronDown })
                    .label(t!("Looks for streaming and extra screens"))
                    .on_click(move |_, _, cx| looks_open.update(cx, |open, cx| {
                        *open = !*open;
                        cx.notify();
                    })),
                !folded,
            ))
            .when(!folded, |d| {
                d.child(section(
                    Some(t!("Looks")),
                    t!("A look sets the theme, the background and what appears on an output. For a live stream, use a plain green background: OBS or a video mixer can replace it with your camera picture. Built-in looks can't be changed, but you can copy one and change the copy."),
                    new_look.into_any_element(),
                    v_flex().gap_3().child(group(builtin_rows, cx)).when(!own_rows.is_empty(), |d| d.child(group(own_rows, cx))),
                ))
            })
            .into_any_element(),
    ]
}

fn output_row(
    i: usize,
    o: &Output,
    displays: &[(Option<String>, String)],
    looks: &[Look],
    columns: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let focus = window.use_keyed_state(("output-target-focus", i), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    if ADDED.get() == Some(i) {
        ADDED.set(None);
        window.focus(&focus, cx);
    }
    let (window_label, any_label) = (t!("Window (for OBS or recording)").into_owned(), t!("Any free display").into_owned());
    let target_label = match &o.target {
        Target::Window => t!("Window").into_owned(),
        Target::Display(None) => any_label.clone(),
        Target::Display(Some(uuid)) => displays
            .iter()
            .find(|(u, _)| u.as_ref() == Some(uuid))
            .map_or(t!("Display not connected").into_owned(), |(_, name)| name.clone()),
    };
    let current = o.target.clone();
    let choices: Vec<(String, Target)> = std::iter::once((any_label, Target::Display(None)))
        .chain(displays.iter().map(|(uuid, name)| (name.clone(), Target::Display(uuid.clone()))))
        .chain(std::iter::once((window_label.clone(), Target::Window)))
        .collect();
    let what = t!("Where it shows, for %{output}", output = o.name);
    let target = picker(("output-target", i), what, target_label.clone(), parts::NORMAL, cx)
        .w_full()
        .track_focus(&focus)
        .tooltip(match o.target {
            Target::Window => window_label,
            _ => target_label,
        })
        .dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu, |menu, (label, t)| {
                let t = t.clone();
                menu.item(PopupMenuItem::new(label.clone()).checked(t == current).on_click(move |_, window, cx| {
                    let t = t.clone();
                    edit_outputs(window, cx, move |list| list[i].target = t);
                }))
            })
        });
    let look_names: Vec<String> = looks.iter().map(|l| l.name.clone()).collect();
    let chosen = outputs::find(looks, &o.look).name.clone();
    let what = t!("Look for %{output}", output = o.name);
    let look = picker(("output-look", i), what, outputs::look_label(&chosen).into_owned(), parts::NORMAL, cx)
        .w_full()
        .tooltip(t!("Look"))
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            look_names.iter().fold(menu, |menu, name| {
                let name = name.clone();
                let label = outputs::look_label(&name).into_owned();
                menu.item(PopupMenuItem::new(label).checked(name == chosen).on_click(move |_, window, cx| {
                    let name = name.clone();
                    edit_outputs(window, cx, move |list| list[i].look = name);
                }))
            })
        });
    let name = o.name.clone();
    let on = div().flex_none().w(px(SWITCH_W)).child(
        switch(("output-on", i), t!("%{name} on", name = o.name), o.enabled).on_click(
            move |on: &bool, window, cx| {
                let on = *on;
                edit_outputs(window, cx, move |list| list[i].enabled = on);
            },
        ),
    );
    let title = div().flex_1().min_w(px(NAME_MIN_W)).typed(Type::Name).truncate().child(words(o.name.clone()));
    let actions = h_flex()
        .flex_none()
        .w(scaled(ACTIONS_W))
        .gap_1()
        .child(icon_button(("output-rename", i), IconName::Pencil, t!("Rename %{name}…", name = o.name)).on_click(move |_, window, cx| {
            // The dialog is modal: the list can't change under it.
            ask_name(t!("Rename output"), &name, window, cx, move |name, window, cx| {
                edit_outputs(window, cx, move |list| list[i].name = name);
                Ok(())
            })
        }))
        // The first output is the audience's; it can be turned off but not removed.
        .when(i > 0, |d| {
            let remove = icon_button(("output-remove", i), IconName::Trash, t!("Remove %{name}", name = o.name));
            d.child(remove.custom(quiet_danger(cx)).on_click(move |click, window, cx| {
                // The next output has moved up under it.
                if repeated(click) {
                    return;
                }
                remove_output(i, window, cx);
            }))
        });
    let line = h_flex().gap(px(GAP)).child(on).child(title);
    // Fixed, so larger text leaves the columns their room.
    let (x, y) = (px(ROW_PAD), px(12.));
    // `words` in two outputs' rows say the same.
    let row = ("output-row", i);
    if columns {
        let look = div().flex_none().w(scaled(LOOK_W)).child(look);
        return in_card(line.px(x).py(y).child(target_cell().child(target)).child(look).child(actions)).id(row).into_any_element();
    }
    let below = |name: Cow<'static, str>, menu: AnyElement| v_flex().flex_1().min_w_0().gap_1().child(column_name(name, cx)).child(menu);
    let menus = h_flex()
        .gap(px(GAP))
        .child(below(t!("Where it shows"), target.into_any_element()))
        .child(below(t!("Look"), look.into_any_element()));
    v_flex().id(row).px(x).py(y).gap_3().child(in_card(line.child(actions))).child(in_card(menus)).into_any_element()
}

fn output_header(cx: &App) -> AnyElement {
    h_flex()
        .px(px(ROW_PAD))
        .py_2()
        .gap(px(GAP))
        .child(div().flex_none().w(px(SWITCH_W)))
        .child(column_name(t!("Name"), cx).flex_1().min_w(px(NAME_MIN_W)))
        .child(target_cell().child(column_name(t!("Where it shows"), cx)))
        .child(div().flex_none().w(scaled(LOOK_W)).child(column_name(t!("Look"), cx)))
        .child(div().flex_none().w(scaled(ACTIONS_W)))
        .into_any_element()
}

/// A deleted theme shows as the first choice.
fn choice<T: Copy + PartialEq + 'static>(
    id: ElementId,
    label: Cow<'static, str>,
    look: &str,
    current: T,
    choices: Vec<(T, String)>,
    set: fn(&mut Look, T),
    cx: &App,
) -> AnyElement {
    let shown = choices.iter().find(|c| c.0 == current).unwrap_or(&choices[0]).1.clone();
    let look = look.to_string();
    picker(id, label, shown, parts::NORMAL, cx)
        .max_w(scaled(PICKER_W))
        .dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu, |menu, (value, label)| {
                let (value, look) = (*value, look.clone());
                menu.item(PopupMenuItem::new(label.clone()).checked(value == current).on_click(move |_, window, cx| {
                    edit_look(&look, window, cx, |l| set(l, value))
                }))
            })
        })
        .into_any_element()
}

fn look_row(ix: usize, l: &Look, themes: &[std::sync::Arc<crate::theme::Theme>], cx: &App) -> AnyElement {
    let name = l.name.clone();
    let id = |what: &'static str| ElementId::from((what, ix));
    let theme_choices = |none: Cow<'static, str>| -> Vec<(Option<i64>, String)> {
        std::iter::once((None, none.into())).chain(themes.iter().map(|t| (Some(t.id), t.name.clone()))).collect()
    };
    let theme = choice(id("look-theme"), t!("Theme"), &name, l.theme, theme_choices(t!("Slide's own theme")), |l, id| l.theme = id, cx);
    let bible_choices = theme_choices(t!("Same theme as songs"));
    let bible_theme =
        choice(id("look-bible-theme"), t!("Bible passages"), &name, l.bible_theme, bible_choices, |l, id| l.bible_theme = id, cx);
    let lines = (0..=3).map(|n: u8| (n, if n == 0 { t!("Same as the slide").into() } else { lines_label(n.into()) })).collect();
    let lines = choice(id("look-lines"), t!("Most lines per slide"), &name, l.max_lines, lines, |l, n| l.max_lines = n, cx);
    let (current_bg, look_name) = (l.background, name.clone());
    let background = picker(id("look-background"), t!("Background"), t!(l.background.label()), parts::NORMAL, cx)
        .max_w(scaled(PICKER_W))
        .dropdown_menu(move |menu, _, _| {
            Backdrop::ALL.iter().fold(menu, |menu, &(b, label)| {
                let look_name = look_name.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(b == current_bg).on_click(move |_, window, cx| {
                    edit_look(&look_name, window, cx, |l| l.background = b)
                }))
            })
        });
    let (current_key, look_name) = (l.chroma, name.clone());
    let key = picker(id("look-key"), t!("Colour"), key_name(l.chroma), parts::NORMAL, cx)
        .max_w(scaled(PICKER_W))
        .dropdown_menu(move |menu, _, _| {
            KEY_COLOURS.iter().fold(menu, |menu, &(c, label)| {
                let look_name = look_name.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(c == current_key).on_click(move |_, window, cx| {
                    edit_look(&look_name, window, cx, |l| l.chroma = c)
                }))
            })
        });
    let layer = |what: &'static str, label: Cow<'static, str>, on: bool, set: fn(&mut Look, bool)| {
        let look_name = name.clone();
        Checkbox::new(id(what)).label(SharedString::from(label)).checked(on).on_click(move |on: &bool, window, cx| {
            let on = *on;
            edit_look(&look_name, window, cx, |l| set(l, on))
        })
    };
    let muted = crate::look::secondary(false, cx);
    let field = |label: Cow<'static, str>, control: AnyElement| {
        h_flex()
            .gap_3()
            .child(div().w(px(LOOK_LABEL_W)).flex_shrink_0().typed(Type::Label).text_color(muted).child(words(label)))
            .child(control)
    };
    let (rename_from, delete_name) = (name.clone(), name.clone());
    v_flex()
        .id(("look", ix))
        .px_5()
        .py_3()
        .gap_3()
        .child(
            h_flex()
                .gap_1()
                .child(div().flex_1().min_w_0().typed(Type::Name).truncate().child(words(name.clone())))
                .child(icon_button(id("look-rename"), IconName::Pencil, t!("Rename %{name}…", name = l.name)).on_click(move |_, window, cx| {
                    let old = rename_from.clone();
                    ask_name(t!("Rename look"), &rename_from, window, cx, move |new, window, cx| {
                        let taken = new != old && library(cx).1.read(cx).all_looks().iter().any(|l| l.name == new);
                        if taken {
                            return Err(t!("A look with that name already exists.").into());
                        }
                        let old = old.clone();
                        edit_looks(window, cx, move |looks, list| {
                            looks.iter_mut().filter(|l| l.name == old).for_each(|l| l.name = new.clone());
                            list.iter_mut().filter(|o| o.look == old).for_each(|o| o.look = new.clone());
                        });
                        Ok(())
                    })
                }))
                .child(icon_button(id("look-delete"), IconName::Trash, t!("Delete %{name}", name = l.name)).custom(quiet_danger(cx)).on_click(
                    move |_, window, cx| {
                        let name = delete_name.clone();
                        let question = Question::new(
                            t!("Delete the look \"%{name}\"?", name = name),
                            t!("Outputs that use it go back to %{look}. This can't be undone.", look = outputs::look_label(outputs::FULL)),
                            t!("Delete"),
                        );
                        ask_final(question, window, cx, move |window, cx| {
                            let name = name.clone();
                            edit_looks(window, cx, move |looks, list| {
                                looks.retain(|l| l.name != name);
                                list.iter_mut().filter(|o| o.look == name).for_each(|o| o.look = outputs::FULL.into());
                            });
                        });
                    },
                )),
        )
        .child(field(t!("Theme"), theme))
        .child(field(t!("Bible passages"), bible_theme))
        .child(field(t!("Most lines per slide"), lines))
        .child(field(
            t!("Background"),
            h_flex()
                .flex_wrap()
                .gap_3()
                .child(background)
                .when(l.background == Backdrop::Chroma, |d| {
                    d.child(div().typed(Type::Label).text_color(muted).child(words(t!("Colour")))).child(key)
                })
                .into_any_element(),
        ))
        .child(field(
            t!("Shows"),
            h_flex()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .child(layer("look-text", t!("Text"), l.text, |l, on| l.text = on))
                .child(layer("look-media", t!("Media"), l.media, |l, on| l.media = on))
                .child(layer("look-message", t!("Message"), l.message, |l, on| l.message = on))
                .child(layer("look-overlay", t!("Overlay"), l.overlay, |l, on| l.overlay = on))
                // Captions need the Sermon Listener, which needs speech recognition.
                .children(
                    crate::platform::SPEECH
                        .then(|| layer("look-captions", t!("Captions"), l.captions, |l, on| l.captions = on)),
                )
                .into_any_element(),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{describe, free_name};
    use crate::outputs::{Backdrop, Look};

    #[test]
    fn new_looks_get_a_free_name() {
        let look = |name: &str| Look { name: name.into(), ..Look::default() };
        let looks = [look("Full"), look("Full copy"), look("Full copy 2")];
        assert_eq!(free_name("Stream", &looks), "Stream");
        assert_eq!(free_name("Full copy", &looks), "Full copy 3");
    }

    #[test]
    fn a_look_is_described_in_one_line() {
        let keyed = Look { background: Backdrop::Chroma, chroma: 0x0000ff, media: false, overlay: false, ..Look::default() };
        let layers = if crate::platform::SPEECH { "text, message, captions" } else { "text, message" };
        assert_eq!(describe(&keyed, &[]), format!("Slide's own theme · Blue background · {layers}"));
        let odd = Look { chroma: 0x123456, ..keyed };
        assert_eq!(describe(&odd, &[]), format!("Slide's own theme · #123456 background · {layers}"));
        let empty = Look { text: false, media: false, message: false, overlay: false, captions: false, ..Look::default() };
        assert_eq!(describe(&empty, &[]), "Slide's own theme · The theme's own · nothing");
    }
}
