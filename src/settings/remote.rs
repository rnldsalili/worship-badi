//! Settings → Remote and the "Connect a phone or screen" dialog ([remote](crate::remote)): one switch turns the
//! local-network server on; everything else has a working default. The operator runs the server and keeps
//! `remote::Status`, which these read.
use super::{group, library, page, report, section, setting_row, scaled};
use crate::db::{Media, MediaKind};
use crate::library::MediaAdded;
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

/// Lets people's phones follow the words, or not; the operator tells the running server as `Prefs` changes.
fn set_words(on: bool, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote_words", if on { "on" } else { "off" }), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote_words = on;
            cx.notify();
        });
    }
}

/// Puts the QR code of `address` in the media bin as a picture, so the congregation can scan it off the screen.
fn add_code(address: &str, window: &mut Window, cx: &mut App) {
    let (db, _) = library(cx);
    let added = || -> anyhow::Result<()> {
        let tmp = crate::package::TempDir::new("code")?;
        let file = tmp.join(format!("{}.png", t!("Words on phones")));
        code_picture(address)?.save(&file)?;
        let path = crate::db::import_media(&db.media_dir(), &file)?;
        let name = t!("Words on phones").into_owned();
        db.add_media(&Media { id: 0, name, path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Default::default() })?;
        Ok(())
    };
    if report(added(), window, cx).is_some() {
        cx.set_global(MediaAdded);
        window.push_notification(Notification::success(t!("Added 1 file to the media bin.")), cx);
    }
}

/// The QR code of `text` as a picture to project: 24 px squares, its quiet zone round it.
fn code_picture(text: &str) -> anyhow::Result<image::GrayImage> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).map_err(|e| anyhow::anyhow!("no code for {text}: {e:?}"))?;
    let (module, quiet) = (24, 4);
    let side = (code.size() + 2 * quiet) as u32 * module;
    let dark = |at: u32| (at / module) as i32 - quiet;
    Ok(image::GrayImage::from_fn(side, side, |x, y| {
        image::Luma([if code.get_module(dark(x), dark(y)) { 0 } else { 255 }])
    }))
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

/// "1 phone, 2 screens connected", then people's phones reading along, for the dialog and Settings.
fn devices_text(status: &Status) -> SharedString {
    let devices = signed_in_text(status);
    match status.readers {
        0 => devices,
        1 => format!("{devices} · {}", t!("1 person reading along")).into(),
        n => format!("{devices} · {}", t!("%{count} people reading along", count = n)).into(),
    }
}

fn signed_in_text(status: &Status) -> SharedString {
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
    let mut words = vec![];
    if let Some(port) = status.port.filter(|_| on) {
        // This computer's own address: OBS or vMix usually runs on it, and it stays the same on any network.
        let here = format!("http://{}/stream", remote::typed("127.0.0.1", port));
        let mut help = t!("In OBS or vMix, add a browser source with this address: %{address}. The words come with no \
                           background, in the \"Lower third\" theme.", address = here).into_owned();
        if let Some(ip) = address() {
            let other = format!("http://{}/stream", remote::typed(&ip, port));
            help = format!("{help} {}", t!("On another computer, use %{address}.", address = other));
        }
        let copy = Button::new("remote-stream-copy").small().outline().label(t!("Copy")).on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(here.clone()));
            window.push_notification(Notification::success(t!("Address copied")), cx);
        });
        words.push(setting_row(t!("Words for a video stream"), help, copy, cx).into_any_element());
        let switch = Switch::new("remote-words")
            .checked(library(cx).1.read(cx).remote_words)
            .accessibility_label(t!("Show the words on people's phones"))
            .on_click(|on: &bool, window, cx| set_words(*on, window, cx));
        let help = t!("Anyone on this Wi-Fi can read along, without a PIN, also while the output is hidden. A licence to \
                       project songs may not cover showing them on people's phones: ask your licence provider.");
        words.push(setting_row(t!("Show the words on people's phones"), help, switch, cx).into_any_element());
    }
    let port_row = setting_row(
        t!("Port"),
        t!("Leave it empty to choose one by itself. Change it only if another program needs the same one; screens then \
            need the new address."),
        div().w(scaled(120.)).child(Input::new(port).small()),
        cx,
    );
    page("remote", t!("Remote"))
        .child(section(t!("Phones and screens"), group(rows, cx), cx))
        .when(!words.is_empty(), |d| d.child(section(t!("Words on other devices"), group(words, cx), cx)))
        .child(section(t!("Advanced"), group([port_row.into_any_element()], cx), cx))
        .into_any_element()
}

/// The "Connect a phone or screen" dialog: off, one button that turns the server on; on, a card for the phone remote
/// (a QR code that signs in, or the address and the PIN to type), one for the stage screen and, while the words are
/// shown on people's phones, one for those, with what is connected now. Opened from Settings → Remote, the app menu and the ⌘K palette.
pub fn open_connect_dialog(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, window, cx| {
        let (on, words) = library(cx).1.read_with(cx, |p, _| (p.remote, p.remote && p.remote_words));
        // A third card, in Settings' smallest window too.
        let width = if words { px(960.).min(window.viewport_size().width - px(40.)) } else { px(760.) };
        let dialog = dialog.title(t!("Connect a phone or screen")).w(width);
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
                    .child(div().map(|d| if words { d.text_lg() } else { d.text_2xl() }).font_bold().child(typed.clone()))
                    .when_some(local, |d, local| d.child(small(t!("or %{address}", address = local).into())));
                let readers = words.then(|| {
                    let code = remote::words_qr(&ip, port);
                    card(t!("People's phones").into())
                        .child(qr(&code, 168.))
                        .child(div().text_sm().child(t!("Scan the code to read the words along, without a PIN.")))
                        .child(small(t!("or open %{address}", address = format!("{typed}/words")).into()))
                        .child(
                            Button::new("remote-words-code")
                                .small()
                                .outline()
                                .label(t!("Add the code to the media bin"))
                                .tooltip(t!("Add the code to the media bin"))
                                .on_click(move |_, window, cx| add_code(&code, window, cx)),
                        )
                });
                let connected = status.phones + status.screens + status.readers > 0;
                v_flex()
                    .gap_4()
                    .child(h_flex().gap_4().items_start().child(phone).child(stage).children(readers))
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
/// appearances, each square a whole number of points so it stays sharp. The dialog's three codes are made once each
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
        codes.truncate(3);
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

    /// The picture for the media bin holds the code's squares as they are, dark on white, its quiet zone round them.
    #[test]
    fn the_code_to_project_is_the_code() {
        let text = crate::remote::words_qr("192.168.1.20", 4747);
        let (picture, code) = (super::code_picture(&text).unwrap(), QrCode::encode_text(&text, QrCodeEcc::Medium).unwrap());
        assert_eq!(picture.width(), (code.size() + 8) as u32 * 24);
        for (x, y) in [(0, 0), (5, 9), (code.size() - 1, 0), (12, 12)] {
            let at = |n: i32| (n + 4) as u32 * 24 + 12;
            assert_eq!(picture.get_pixel(at(x), at(y)).0[0] == 0, code.get_module(x, y), "{x} {y}");
        }
        assert_eq!((picture.get_pixel(0, 0).0, picture.get_pixel(95, 95).0), ([255], [255]));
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
        let read = |readers| super::devices_text(&Status { readers, screens: 1, ..Status::default() }).to_string();
        assert_eq!(read(1), "1 screen connected · 1 person reading along");
        assert_eq!(read(180), "1 screen connected · 180 people reading along");
    }
}
