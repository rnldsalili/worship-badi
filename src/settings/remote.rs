//! Settings → Remote and the "Connect a phone or screen" dialog ([remote](crate::remote)): one switch turns the
//! local-network server on; everything else has a working default. The operator runs the server and keeps
//! `remote::Status`, which these read.
use super::{group, library, page, report, section, setting_row};
use crate::remote::{self, Status};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use qrcodegen::{QrCode, QrCodeEcc};

/// Turns the server on or off; the operator starts or stops it as `Prefs` changes.
pub fn set_on(on: bool, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote", if on { "on" } else { "off" }), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote = on;
            cx.notify();
        });
    }
}

/// Saves the port typed under Advanced: empty is automatic. Anything else that isn't a port is refused, unsaved.
pub fn save_port(text: &str, window: &mut Window, cx: &mut App) {
    let port = match parse_port(text) {
        Ok(port) => port,
        Err(()) => {
            let notice = t!("Type a number from 1 to 65535, or leave it empty to choose one by itself.");
            return window.push_notification(Notification::warning(notice), cx);
        }
    };
    let (db, prefs) = library(cx);
    let value = port.map_or(String::new(), |p| p.to_string());
    if prefs.read(cx).remote_port != port && report(db.set_setting("remote_port", &value), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote_port = port;
            cx.notify();
        });
    }
}

/// "4747" → a port, "" → automatic (None); anything else is no port.
fn parse_port(text: &str) -> Result<Option<u16>, ()> {
    match text.trim() {
        "" => Ok(None),
        text => text.parse::<u16>().ok().filter(|&p| p > 0).map(Some).ok_or(()),
    }
}

fn status(cx: &App) -> Status {
    cx.try_global::<Status>().cloned().unwrap_or_default()
}

/// "2 screens connected", for the dialog and Settings.
fn screens_text(n: usize) -> SharedString {
    match n {
        0 => t!("No screens connected yet").into(),
        1 => t!("1 screen connected").into(),
        n => t!("%{count} screens connected", count = n).into(),
    }
}

/// The Remote page: the switch, where to connect, and the port under Advanced.
pub fn render(port: &Entity<InputState>, cx: &mut App) -> AnyElement {
    let on = library(cx).1.read(cx).remote;
    let status = status(cx);
    let switch = Switch::new("remote-on")
        .checked(on)
        .accessibility_label(t!("Let phones and screens connect"))
        .on_click(|on: &bool, window, cx| set_on(*on, window, cx));
    let mut rows = vec![
        setting_row(
            t!("Let phones and screens connect"),
            t!("A TV, tablet or phone on the same Wi-Fi as this computer shows the stage display in its web browser. \
                Nothing goes to the internet."),
            switch,
            cx,
        )
        .into_any_element(),
    ];
    if on {
        let help: SharedString = match (&status.error, status.port.and_then(|port| Some((remote::lan_ip()?, port)))) {
            (Some(error), _) => error.clone().into(),
            (None, Some((ip, port))) => {
                format!("http://{} · {}", remote::typed(&ip, port), screens_text(status.screens)).into()
            }
            (None, None) => t!("This computer isn't on a network. Connect it to the Wi-Fi first.").into(),
        };
        let show = Button::new("remote-connect")
            .small()
            .outline()
            .label(t!("Show how to connect…"))
            .on_click(|_, window, cx| open_connect_dialog(window, cx));
        rows.push(setting_row(t!("Connect a phone or screen"), help, show, cx).into_any_element());
    }
    let port_row = setting_row(
        t!("Port"),
        t!("Leave it empty to choose one by itself. Change it only if another program needs the same one; screens then \
            need the new address."),
        div().w(px(120.)).child(Input::new(port).small()),
        cx,
    );
    page("remote", t!("Remote"))
        .child(section(t!("Phones and screens"), group(rows, cx), cx))
        .child(section(t!("Advanced"), group([port_row.into_any_element()], cx), cx))
        .into_any_element()
}

/// The "Connect a phone or screen" dialog: off, one button that turns the server on; on, a QR code and the address to
/// type, with the screens connected now. Opened from Settings → Remote, the app menu and the ⌘K palette.
pub fn open_connect_dialog(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let on = library(cx).1.read(cx).remote;
        let dialog = dialog.title(t!("Connect a phone or screen")).w(px(580.));
        if !on {
            // Enter turns it on too, and the dialog stays to show how to connect.
            let body = v_flex()
                .gap_4()
                .child(t!("Show the stage display on a TV, tablet or phone: in its web browser, on the same Wi-Fi as \
                           this computer. Nothing goes to the internet."))
                .child(
                    Button::new("remote-turn-on")
                        .primary()
                        .large()
                        .label(t!("Turn on"))
                        .on_click(|_, window, cx| set_on(true, window, cx)),
                );
            return dialog
                .on_ok(|_, window, cx| {
                    set_on(true, window, cx);
                    false
                })
                .child(body);
        }
        let status = status(cx);
        let muted = cx.theme().muted_foreground;
        let body = match (&status.error, status.port, remote::lan_ip()) {
            (Some(error), _, _) => div().text_color(cx.theme().danger).child(error.clone()),
            (None, Some(port), Some(ip)) => {
                let typed = remote::typed(&ip, port);
                let local = crate::platform::local_host_name().map(|name| remote::typed(&format!("{name}.local"), port));
                // Room beside it for the phone remote's code, which comes with the remote.
                h_flex().gap_6().items_center().child(qr(&remote::stage_qr(&ip, port), 200.)).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div().text_sm().text_color(muted).child(t!("Scan the code, or on the screen's browser, type:")),
                        )
                        .child(div().text_3xl().font_bold().child(typed))
                        .when_some(local, |d, local| {
                            d.child(div().text_sm().text_color(muted).child(t!("or %{address}", address = local)))
                        })
                        .child(div().text_sm().pt_2().child(t!("The device must be on the same Wi-Fi as this computer.")))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_sm()
                                .child(div().size_2().rounded_full().bg(if status.screens > 0 {
                                    cx.theme().success
                                } else {
                                    muted
                                }))
                                .child(screens_text(status.screens)),
                        ),
                )
            }
            (None, _, _) => div().child(t!("This computer isn't on a network. Connect it to the Wi-Fi first.")),
        };
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .child(
                Button::new("remote-turn-off")
                    .outline()
                    .label(t!("Turn off"))
                    .on_click(|_, window, cx| set_on(false, window, cx)),
            )
            .child(
                Button::new("remote-done").primary().label(t!("Done")).on_click(|_, window, cx| window.close_dialog(cx)),
            );
        dialog.on_ok(|_, _, _| true).child(body).footer(footer)
    });
}

/// `text` as a QR code `side` pt wide at most: dark squares on white with the quiet zone round them, in both
/// appearances, each square a whole number of points so it stays sharp.
fn qr(text: &str, side: f32) -> AnyElement {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return div().into_any_element() };
    let (n, quiet) = (code.size(), 4);
    let module = (side / (n + 2 * quiet) as f32).floor().max(1.);
    let full = module * (n + 2 * quiet) as f32;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.paint_quad(fill(Bounds::new(bounds.origin, size(px(full), px(full))), white()));
            for y in 0..n {
                let mut x = 0;
                while x < n {
                    let start = x;
                    while x < n && code.get_module(x, y) {
                        x += 1;
                    }
                    if x > start {
                        let at = point(px((start + quiet) as f32 * module), px((y + quiet) as f32 * module));
                        let run = size(px((x - start) as f32 * module), px(module));
                        window.paint_quad(fill(Bounds::new(bounds.origin + at, run), black()));
                    } else {
                        x += 1;
                    }
                }
            }
        },
    )
    .flex_none()
    .w(px(full))
    .h(px(full))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::parse_port;
    use qrcodegen::{QrCode, QrCodeEcc};

    #[test]
    fn a_typed_port_is_a_number_or_empty() {
        assert_eq!(parse_port(""), Ok(None));
        assert_eq!(parse_port(" 4747 "), Ok(Some(4747)));
        assert_eq!(parse_port("0"), Err(()));
        assert_eq!(parse_port("65536"), Err(()));
        assert_eq!(parse_port("80a"), Err(()));
    }

    #[test]
    fn the_stage_address_fits_a_small_code() {
        // Capitals use the QR code's compact alphanumeric mode: large squares a phone reads from across a room.
        let code = QrCode::encode_text(&crate::remote::stage_qr("192.168.100.200", 4747), QrCodeEcc::Medium).unwrap();
        assert!(code.size() <= 25, "version {}", (code.size() - 17) / 4);
    }
}
