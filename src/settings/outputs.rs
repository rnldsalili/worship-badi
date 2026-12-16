//! Settings → Outputs: the output windows (name, where, on or off, look) and the user's own looks
//! (`outputs` and `looks` settings, [outputs](crate::outputs)). Changes save at once; the operator
//! reopens or redraws the outputs they touch.
use super::{group, library, report, scaled, scaled_px};
use crate::operator::lines_label;
use crate::outputs::{self, Backdrop, KEY_COLOURS, Look, Output, Target};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;

/// Output row columns, shared with their headings.
const SWITCH_W: f32 = 36.;
const TARGET_W: f32 = 130.;
/// The display menu's width when the row has room: a display's full name fits.
const TARGET_WIDE: f32 = 264.;
const NAME_MIN_W: f32 = 96.;
const LOOK_W: f32 = 140.;
const ACTIONS_W: f32 = 56.;

/// The display column of an output row and of the headings: wide when there is room, down to `TARGET_W` at the
/// window's minimum width.
fn target_cell() -> Div {
    div().w(px(TARGET_WIDE)).min_w(px(TARGET_W))
}
/// A look row's labels.
const LOOK_LABEL_W: f32 = 112.;

/// Changes the outputs, saves them and shares them through `Prefs`.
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

/// Changes the user's looks (and the outputs, which name them), saves both and shares them.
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

/// Changes the user's look `name`.
fn edit_look(name: &str, window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Look)) {
    edit_looks(window, cx, |looks, _| {
        if let Some(look) = looks.iter_mut().find(|l| l.name == name) {
            f(look)
        }
    });
}

/// Asks for a name in a dialog; `done` gets it trimmed and returns whether the dialog may close.
fn ask_name(
    title: SharedString,
    current: &str,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(String, &mut Window, &mut App) -> bool + 'static,
) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(current.to_string()));
    let done = std::rc::Rc::new(done);
    let commit = {
        let input = input.clone();
        move |window: &mut Window, cx: &mut App| {
            let name = input.read(cx).value().trim().chars().take(60).collect::<String>();
            if name.is_empty() {
                window.push_notification(Notification::error(t!("It needs a name.")), cx);
            } else if done(name, window, cx) {
                window.close_dialog(cx);
            }
        }
    };
    let enter = commit.clone();
    window
        .subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                enter(window, cx);
            }
        })
        .detach();
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let commit = commit.clone();
        dialog.title(title.clone()).w(scaled_px(380., cx)).child(Input::new(&input)).footer(
            h_flex()
                .gap_2()
                .justify_end()
                .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("ok").primary().label(t!("OK")).on_click(move |_, window, cx| commit(window, cx))),
        )
    });
    field.update(cx, |s, cx| s.focus(window, cx));
}

/// The look name `wanted`, or with " 2", " 3"… added until no look has it.
fn free_name(wanted: &str, looks: &[Look]) -> String {
    let taken = |n: &str| looks.iter().any(|l| l.name == n);
    std::iter::once(wanted.to_string())
        .chain((2..).map(|n| format!("{wanted} {n}")))
        .find(|n| !taken(n))
        .expect("an unused number")
}

/// One line on what a look shows, for its row: theme · background · layers.
fn describe(look: &Look, themes: &[std::sync::Arc<crate::theme::Theme>]) -> String {
    let theme = look.theme.and_then(|id| themes.iter().find(|t| t.id == id));
    let theme = theme.map_or(t!("Slide's own theme"), |t| t!("%{theme} theme", theme = t.name));
    let background = match look.background {
        Backdrop::Chroma => t!("%{colour} key", colour = key_name(look.chroma)),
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

/// The page, read from `Prefs` each time it draws; Settings adds the logo theme and overlay below.
pub fn render(cx: &mut App) -> Stateful<Div> {
    let prefs = library(cx).1.read(cx).clone();
    let looks = prefs.all_looks();
    let primary = crate::platform::primary_display(cx).map(|d| d.id());
    let displays: Vec<(Option<String>, String)> = cx
        .displays()
        .iter()
        .enumerate()
        .map(|(ix, d)| (d.uuid().ok().map(|u| u.to_string()), crate::operator::display_name(ix, d, primary)))
        .collect();
    let muted = cx.theme().muted_foreground;
    let section = |title: Cow<'static, str>, help: Cow<'static, str>, body: Div| {
        v_flex()
            .gap_2()
            .child(div().px_1().text_xs().font_semibold().text_color(muted).child(title))
            .child(div().px_1().text_xs().text_color(muted).child(help))
            .child(body)
    };
    let output_rows = prefs.outputs.iter().enumerate().map(|(i, o)| output_row(i, o, &displays, &looks, cx));
    let add_output = Button::new("add-output").small().outline().label(t!("Add output")).on_click(|_, window, cx| {
        edit_outputs(window, cx, |list| {
            let name = t!("Output %{n}", n = list.len() + 1).into_owned();
            list.push(Output { name, target: Target::Window, ..Output::default() });
        })
    });
    let builtin_rows = looks.iter().filter(|l| outputs::built_in(&l.name)).map(|l| {
        h_flex()
            .px_4()
            .py_3()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().child(outputs::look_label(&l.name).into_owned()))
                    .child(div().text_xs().text_color(muted).child(describe(l, &prefs.themes))),
            )
            .child(div().text_xs().text_color(muted).child(t!("Built in")))
            .into_any_element()
    });
    let own_rows: Vec<AnyElement> = prefs.looks.iter().enumerate().map(|(ix, l)| look_row(ix, l, &prefs.themes, cx)).collect();
    let copy_from: Vec<String> = looks.iter().map(|l| l.name.clone()).collect();
    let new_look = Button::new("new-look").small().outline().label(t!("New look")).dropdown_caret(true).dropdown_menu(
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
    super::page("outputs", t!("Outputs"))
        .child(section(
            t!("Outputs"),
            t!(
                "Each output shows what is live; %{keys} shows or hides all that are on. The first is the audience's: \
                 it plays a video's sound and goes black if its projector disconnects.",
                keys = crate::operator::key_label("secondary-shift-o")
            ) + if crate::platform::places_windows(cx) {
                Cow::Borrowed("")
            } else {
                Cow::Owned(format!(
                    " {}",
                    t!("On this desktop an output on a display opens as a window: drag it onto its display and click \
                        Fill screen.")
                ))
            },
            v_flex()
                .gap_2()
                .child(group(std::iter::once(output_header(cx)).chain(output_rows), cx))
                .child(h_flex().child(add_output)),
        ))
        .child(section(
            t!("Looks"),
            t!("How an output draws the slides: theme, background (black, chroma key, or transparent for OBS) and \
                layers. Built-in looks are read-only; copy one to edit it."),
            v_flex()
                .gap_2()
                .child(group(builtin_rows, cx))
                .when(!own_rows.is_empty(), |d| d.child(group(own_rows, cx)))
                .child(h_flex().child(new_look)),
        ))
}

fn output_row(i: usize, o: &Output, displays: &[(Option<String>, String)], looks: &[Look], cx: &App) -> AnyElement {
    let (window_label, any_label) = (t!("Window, for screen capture").into_owned(), t!("Any free display").into_owned());
    let target_label = match &o.target {
        Target::Window => window_label.clone(),
        Target::Display(None) => any_label.clone(),
        Target::Display(Some(uuid)) => displays
            .iter()
            .find(|(u, _)| u.as_ref() == Some(uuid))
            .map_or(t!("Display not connected").into_owned(), |(_, name)| name.clone()),
    };
    let current = o.target.clone();
    let choices: Vec<(String, Target)> = std::iter::once((any_label, Target::Display(None)))
        .chain(displays.iter().map(|(uuid, name)| (name.clone(), Target::Display(uuid.clone()))))
        .chain(std::iter::once((window_label, Target::Window)))
        .collect();
    let target = Button::new(("output-target", i))
        .small()
        .outline()
        .label(target_label)
        .w_full()
        .dropdown_caret(true)
        .tooltip(t!("Where it shows"))
        .accessibility_label(t!("Where it shows"))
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
    let look = Button::new(("output-look", i))
        .small()
        .outline()
        .label(outputs::look_label(&chosen).into_owned())
        .w(px(LOOK_W))
        .dropdown_caret(true)
        .tooltip(t!("Look"))
        .accessibility_label(t!("Look"))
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
    h_flex()
        // Fixed, so larger text leaves the columns their room.
        .px(px(16.))
        .py_2()
        .gap(px(12.))
        .child(
            div().w(px(SWITCH_W)).child(
                Switch::new(("output-on", i)).checked(o.enabled).accessibility_label(t!("%{name} on", name = o.name)).on_click(
                    move |on: &bool, window, cx| {
                        let on = *on;
                        edit_outputs(window, cx, move |list| list[i].enabled = on);
                    },
                ),
            ),
        )
        .child(div().flex_1().min_w(px(NAME_MIN_W)).text_sm().truncate().child(o.name.clone()))
        .child(target_cell().child(target))
        .child(look)
        .child(
            h_flex()
                .w(scaled(ACTIONS_W))
                .gap_1()
                .child(icon_button(("output-rename", i), IconName::Pencil, t!("Rename…")).on_click(move |_, window, cx| {
                    // The dialog is modal: the list can't change under it.
                    ask_name(t!("Rename output").into(), &name, window, cx, move |name, window, cx| {
                        edit_outputs(window, cx, move |list| list[i].name = name);
                        true
                    })
                }))
                // The first output is the audience's; it can be turned off but not removed.
                .when(i > 0, |d| {
                    d.child(icon_button(("output-remove", i), IconName::Trash, t!("Remove")).custom(quiet_danger(cx)).on_click(move |_, window, cx| {
                        edit_outputs(window, cx, |list| {
                            if i < list.len() {
                                list.remove(i);
                            }
                        })
                    }))
                }),
        )
        .into_any_element()
}

/// Red text, no fill: for deleting from a list of many rows.
fn quiet_danger(cx: &App) -> ButtonCustomVariant {
    let danger = cx.theme().danger;
    ButtonCustomVariant::new(cx).foreground(danger).hover(danger.opacity(0.1)).active(danger.opacity(0.2))
}

/// The outputs group's column headings, lined up with `output_row`.
fn output_header(cx: &App) -> AnyElement {
    let heading = |text: Cow<'static, str>| div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(text);
    h_flex()
        .px(px(16.))
        .py_1p5()
        .gap(px(12.))
        .child(div().w(px(SWITCH_W)))
        .child(div().flex_1().min_w(px(NAME_MIN_W)).child(heading(t!("Name"))))
        .child(target_cell().child(heading(t!("Where it shows"))))
        .child(div().w(px(LOOK_W)).child(heading(t!("Look"))))
        .child(div().w(scaled(ACTIONS_W)))
        .into_any_element()
}

/// A small icon-only button that names itself in a tooltip and to VoiceOver.
fn icon_button(id: impl Into<ElementId>, icon: IconName, label: Cow<'static, str>) -> Button {
    Button::new(id).small().ghost().icon(icon).tooltip(label.clone()).accessibility_label(label)
}

/// A menu of one of the look's values, showing `current`'s name (a deleted theme's: the first choice's).
fn choice<T: Copy + PartialEq + 'static>(
    id: ElementId,
    label: Cow<'static, str>,
    look: &str,
    current: T,
    choices: Vec<(T, String)>,
    set: fn(&mut Look, T),
) -> AnyElement {
    let shown = choices.iter().find(|c| c.0 == current).unwrap_or(&choices[0]).1.clone();
    let look = look.to_string();
    Button::new(id)
        .small()
        .outline()
        .label(shown)
        .max_w(scaled(220.))
        .dropdown_caret(true)
        .accessibility_label(label)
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
    let theme = choice(id("look-theme"), t!("Theme"), &name, l.theme, theme_choices(t!("Slide's own")), |l, id| l.theme = id);
    let bible_choices = theme_choices(t!("Same as Theme"));
    let bible_theme =
        choice(id("look-bible-theme"), t!("Bible passages"), &name, l.bible_theme, bible_choices, |l, id| l.bible_theme = id);
    let lines = (0..=3).map(|n: u8| (n, if n == 0 { t!("As the slide").into() } else { lines_label(n.into()) })).collect();
    let lines = choice(id("look-lines"), t!("Lines"), &name, l.max_lines, lines, |l, n| l.max_lines = n);
    let (current_bg, look_name) = (l.background, name.clone());
    let background = Button::new(id("look-background"))
        .small()
        .outline()
        .label(t!(l.background.label()))
        .max_w(scaled(200.))
        .dropdown_caret(true)
        .accessibility_label(t!("Background"))
        .dropdown_menu(move |menu, _, _| {
            Backdrop::ALL.iter().fold(menu, |menu, &(b, label)| {
                let look_name = look_name.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(b == current_bg).on_click(move |_, window, cx| {
                    edit_look(&look_name, window, cx, |l| l.background = b)
                }))
            })
        });
    let (current_key, look_name) = (l.chroma, name.clone());
    let key = Button::new(id("look-key"))
        .small()
        .outline()
        .label(key_name(l.chroma))
        .max_w(scaled(120.))
        .dropdown_caret(true)
        .accessibility_label(t!("Key colour"))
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
    let muted = cx.theme().muted_foreground;
    let field = |label: Cow<'static, str>, control: AnyElement| {
        h_flex()
            .gap_3()
            .child(div().w(px(LOOK_LABEL_W)).flex_shrink_0().text_xs().text_color(muted).child(label))
            .child(control)
    };
    let (rename_from, delete_name) = (name.clone(), name.clone());
    v_flex()
        .px_4()
        .py_3()
        .gap_2()
        .child(
            h_flex()
                .gap_1()
                .child(div().flex_1().min_w_0().text_sm().font_medium().truncate().child(name.clone()))
                .child(icon_button(id("look-rename"), IconName::Pencil, t!("Rename…")).on_click(move |_, window, cx| {
                    let old = rename_from.clone();
                    ask_name(t!("Rename look").into(), &rename_from, window, cx, move |new, window, cx| {
                        let taken = new != old && library(cx).1.read(cx).all_looks().iter().any(|l| l.name == new);
                        if taken {
                            window.push_notification(Notification::error(t!("A look with that name already exists.")), cx);
                            return false;
                        }
                        let old = old.clone();
                        edit_looks(window, cx, move |looks, list| {
                            looks.iter_mut().filter(|l| l.name == old).for_each(|l| l.name = new.clone());
                            list.iter_mut().filter(|o| o.look == old).for_each(|o| o.look = new.clone());
                        });
                        true
                    })
                }))
                .child(icon_button(id("look-delete"), IconName::Trash, t!("Delete")).custom(quiet_danger(cx)).on_click(
                    move |_, window, cx| {
                        let name = delete_name.clone();
                        window.open_alert_dialog(cx, move |alert, _, _| {
                            let name = name.clone();
                            alert
                                .confirm()
                                .title(t!("Delete the look \"%{name}\"?", name = name))
                                .description(t!("Outputs that use it go back to %{look}.", look = outputs::look_label(outputs::FULL)))
                                .ok_text(t!("Delete"))
                                // The kit has no Filipino, Spanish, Korean or Indonesian of its own.
                                .cancel_text(t!("Cancel"))
                                .ok_variant(ButtonVariant::Danger)
                                .on_ok(move |_, window, cx| {
                                    let name = name.clone();
                                    edit_looks(window, cx, move |looks, list| {
                                        looks.retain(|l| l.name != name);
                                        list.iter_mut().filter(|o| o.look == name).for_each(|o| o.look = outputs::FULL.into());
                                    });
                                    true
                                })
                        });
                    },
                )),
        )
        .child(field(t!("Theme"), theme))
        .child(field(t!("Bible passages"), bible_theme))
        .child(field(t!("Lines"), lines))
        .child(field(
            t!("Background"),
            h_flex()
                .gap_3()
                .child(background)
                .when(l.background == Backdrop::Chroma, |d| {
                    d.child(div().text_xs().text_color(muted).child(t!("Key colour"))).child(key)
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
        // Captions are a layer only where the Sermon Listener works.
        let layers = if crate::platform::SPEECH { "text, message, captions" } else { "text, message" };
        assert_eq!(describe(&keyed, &[]), format!("Slide's own theme · Blue key · {layers}"));
        let odd = Look { chroma: 0x123456, ..keyed };
        assert_eq!(describe(&odd, &[]), format!("Slide's own theme · #123456 key · {layers}"));
        let empty = Look { text: false, media: false, message: false, overlay: false, captions: false, ..Look::default() };
        assert_eq!(describe(&empty, &[]), "Slide's own theme · As the theme says · nothing");
    }
}
