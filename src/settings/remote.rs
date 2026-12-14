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
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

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

/// Makes a new PIN, after asking: every phone signed in now has to sign in again.
pub fn new_pin(window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, |alert, _, _| {
        alert
            .confirm()
            .title(t!("Make a new PIN?"))
            .description(t!("Phones using the remote now will have to sign in again, with the new PIN or the new code."))
            .ok_text(t!("New PIN"))
            .cancel_text(t!("Cancel"))
            .on_ok(|_, window, cx| {
                let (db, prefs) = library(cx);
                let pin = remote::guard::new_pin();
                if report(db.set_setting("remote_pin", &pin), window, cx).is_some() {
                    // The operator gives the running server the new PIN, which signs every phone out.
                    prefs.update(cx, |p, cx| {
                        p.remote_pin = pin;
                        cx.notify();
                    });
                }
                true
            })
    });
}

/// This computer's address on its network (`remote::lan_ip`), asked of the system at most every 3 s: the page and
/// the dialog are drawn far more often, and a new network shows at a draw after that.
fn address() -> Option<String> {
    thread_local! {
        static ASKED: RefCell<Option<(Instant, Option<String>)>> = const { RefCell::new(None) };
    }
    ASKED.with_borrow_mut(|asked| {
        if asked.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(3)) {
            *asked = Some((Instant::now(), remote::lan_ip()));
        }
        asked.as_ref().and_then(|(_, ip)| ip.clone())
    })
}

fn status(cx: &App) -> Status {
    cx.try_global::<Status>().cloned().unwrap_or_default()
}

/// "1 phone, 2 screens connected", for the dialog and Settings.
fn devices_text(status: &Status) -> SharedString {
    let phones = match status.phones {
        1 => t!("1 phone"),
        n => t!("%{count} phones", count = n),
    };
    let screens = match status.screens {
        1 => t!("1 screen"),
        n => t!("%{count} screens", count = n),
    };
    match (status.phones, status.screens) {
        (0, 0) => t!("No phones or screens connected yet").into(),
        (0, _) => t!("%{screens} connected", screens = screens).into(),
        (_, 0) => t!("%{phones} connected", phones = phones).into(),
        _ => t!("%{phones}, %{screens} connected", phones = phones, screens = screens).into(),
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
            t!("A phone on the same Wi-Fi as this computer runs the slides as a remote, and a TV, tablet or phone \
                shows the stage display, in its web browser. Nothing goes to the internet."),
            switch,
            cx,
        )
        .into_any_element(),
    ];
    if on {
        let help: SharedString = match (&status.error, status.port.and_then(|port| Some((address()?, port)))) {
            (Some(error), _) => error.clone().into(),
            (None, Some((ip, port))) => format!("http://{} · {}", remote::typed(&ip, port), devices_text(&status)).into(),
            (None, None) => t!("This computer isn't on a network. Connect it to the Wi-Fi first.").into(),
        };
        let show = Button::new("remote-connect")
            .small()
            .outline()
            .label(t!("Show how to connect…"))
            .on_click(|_, window, cx| open_connect_dialog(window, cx));
        rows.push(setting_row(t!("Connect a phone or screen"), help, show, cx).into_any_element());
        let pin = library(cx).1.read(cx).remote_pin.clone();
        let control = h_flex()
            .gap_3()
            .child(div().text_2xl().font_bold().child(remote::grouped(&pin)))
            .child(Button::new("remote-new-pin").small().outline().label(t!("New PIN")).on_click(|_, window, cx| new_pin(window, cx)));
        let help = t!("A phone types it once to use the remote, or scans the code from Show how to connect. A new PIN signs \
                       every phone out.");
        rows.push(setting_row(t!("PIN for phones"), help, control, cx).into_any_element());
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

/// The "Connect a phone or screen" dialog: off, one button that turns the server on; on, a card for the phone remote
/// (a QR code that signs in, or the address and the PIN to type) and one for the stage screen, with what is
/// connected now. Opened from Settings → Remote, the app menu and the ⌘K palette.
pub fn open_connect_dialog(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let on = library(cx).1.read(cx).remote;
        let dialog = dialog.title(t!("Connect a phone or screen")).w(px(760.));
        if !on {
            // Enter turns it on too, and the dialog stays to show how to connect.
            let body = v_flex()
                .gap_4()
                .child(t!("Run the slides from a phone, or show the stage display on a TV, tablet or phone: in its web \
                           browser, on the same Wi-Fi as this computer. Nothing goes to the internet."))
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
        let pin = library(cx).1.read(cx).remote_pin.clone();
        let body = match (&status.error, status.port, address()) {
            (Some(error), _, _) => div().text_color(cx.theme().danger).child(error.clone()),
            (None, Some(port), Some(ip)) => {
                let typed = remote::typed(&ip, port);
                let local = crate::platform::local_host_name().map(|name| remote::typed(&format!("{name}.local"), port));
                let card = |title: SharedString| {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .p_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(div().text_lg().font_semibold().child(title))
                };
                let small = |text: SharedString| div().text_sm().text_color(muted).child(text);
                let phone = card(t!("Phone remote").into())
                    // 5 pt squares: its code has more of them than the screen's.
                    .child(qr(&remote::remote_qr(&ip, port, &pin), 185.))
                    .child(div().text_sm().child(t!("Scan the code with the phone's camera: it signs in by itself.")))
                    .child(small(t!("or open %{address} and type the PIN", address = format!("{typed}/remote")).into()))
                    .child(div().text_3xl().font_bold().child(remote::grouped(&pin)));
                let stage = card(t!("Stage screen").into())
                    .child(qr(&remote::stage_qr(&ip, port), 168.))
                    .child(div().text_sm().child(t!("Scan the code, or on the screen's browser, type:")))
                    .child(div().text_2xl().font_bold().child(typed))
                    .when_some(local, |d, local| d.child(small(t!("or %{address}", address = local).into())));
                let connected = status.phones + status.screens > 0;
                v_flex()
                    .gap_4()
                    .child(h_flex().gap_4().items_start().child(phone).child(stage))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_sm()
                            .child(div().size_2().rounded_full().bg(if connected { cx.theme().success } else { muted }))
                            .child(devices_text(&status))
                            .child(div().text_color(muted).child(t!("Phones and screens must be on the same Wi-Fi as this computer."))),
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
/// appearances, each square a whole number of points so it stays sharp. The dialog's two codes are made once each
/// and kept while their text (address, port, PIN) stays the same.
fn qr(text: &str, side: f32) -> AnyElement {
    thread_local! {
        static CODES: RefCell<Vec<(String, Rc<QrCode>)>> = const { RefCell::new(vec![]) };
    }
    let code = CODES.with_borrow_mut(|codes| {
        if let Some((_, code)) = codes.iter().find(|(t, _)| t == text) {
            return Some(code.clone());
        }
        let code = Rc::new(QrCode::encode_text(text, QrCodeEcc::Medium).ok()?);
        codes.insert(0, (text.to_string(), code.clone()));
        codes.truncate(2);
        Some(code)
    });
    let Some(code) = code else { return div().into_any_element() };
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
    fn the_addresses_fit_small_codes() {
        // Capitals use the QR code's compact alphanumeric mode: large squares a phone reads from across a room.
        let code = QrCode::encode_text(&crate::remote::stage_qr("192.168.100.200", 4747), QrCodeEcc::Medium).unwrap();
        assert!(code.size() <= 25, "version {}", (code.size() - 17) / 4);
        let text = crate::remote::remote_qr("192.168.100.200", 4747, "123456");
        let code = QrCode::encode_text(&text, QrCodeEcc::Medium).unwrap();
        assert!(code.size() <= 29, "version {}", (code.size() - 17) / 4);
    }

    #[test]
    fn what_is_connected_reads_as_one_line() {
        use crate::remote::Status;
        let text = |phones, screens| super::devices_text(&Status { phones, screens, ..Status::default() }).to_string();
        assert_eq!(text(0, 0), "No phones or screens connected yet");
        assert_eq!(text(1, 0), "1 phone connected");
        assert_eq!(text(0, 2), "2 screens connected");
        assert_eq!(text(1, 2), "1 phone, 2 screens connected");
        assert_eq!(text(3, 1), "3 phones, 1 screen connected");
    }
}
