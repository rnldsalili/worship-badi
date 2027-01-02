use crate::look::notice::Notice;
use super::{group, library, page, report, scaled, section, setting_row, swatches};
use crate::look::dialog::{self, Dialog, Question, ask_final};
use crate::look::parts::{self, Type, Typed, field, heading, pill, switch};
use crate::db::{Media, MediaKind};
use crate::library::MediaAdded;
use crate::remote::wire::COLORS;
use crate::remote::{self, Status};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use qrcodegen::{QrCode, QrCodeEcc};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The operator starts or stops the server as `Prefs` changes.
pub fn set_on(on: bool, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote", if on { "on" } else { "off" }), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote = on;
            cx.notify();
        });
    }
}

/// The operator tells the running server as `Prefs` changes.
fn set_words(on: bool, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote_words", if on { "on" } else { "off" }), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote_words = on;
            cx.notify();
        });
    }
}

fn set_words_hidden(on: bool, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote_words_hidden", if on { "on" } else { "off" }), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote_words_hidden = on;
            cx.notify();
        });
    }
}

fn set_words_colors(colors: &'static str, window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if report(db.set_setting("remote_words_colors", colors), window, cx).is_some() {
        prefs.update(cx, |p, cx| {
            p.remote_words_colors = colors;
            cx.notify();
        });
    }
}

const CHURCH_MAX: usize = 80;

pub fn church_input(name: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let name = name.to_string();
    cx.new(|cx| {
        InputState::new(window, cx).default_value(name).placeholder(t!("None yet")).validate(|s, _| s.chars().count() <= CHURCH_MAX)
    })
}

/// Once it is typed, not with each letter: a room full of phones shows it.
pub fn save_church(name: &str, cx: &mut App) -> anyhow::Result<()> {
    let (db, prefs) = library(cx);
    let name = name.trim();
    if prefs.read(cx).church_name != name {
        db.set_setting("church_name", name)?;
        prefs.update(cx, |p, cx| {
            p.church_name = name.to_string();
            cx.notify();
        });
    }
    Ok(())
}

/// Asks first while anything is connected.
fn turn_off(window: &mut Window, cx: &mut App) {
    let Some(connected) = connected_text(&status(cx)) else { return set_on(false, window, cx) };
    let text = t!("%{connected}. Turning off disconnects them all at once.", connected = connected);
    ask_final(Question::new(t!("Turn off phones and screens?"), text, t!("Turn off")), window, cx, |window, cx| set_on(false, window, cx));
}

/// The notification of a copied address.
pub struct AddressCopied;

fn add_code(address: &str, window: &mut Window, cx: &mut App) {
    let (db, _) = library(cx);
    let added = || -> anyhow::Result<()> {
        let tmp = crate::package::TempDir::new("code")?;
        let file = tmp.join(format!("{}.png", t!("Words on phones")));
        crate::media::write_png(&code_picture(address)?, &file)?;
        let path = crate::db::import_media(&db.media_dir(), &file)?;
        let name = t!("Words on phones").into_owned();
        db.add_media(&Media { id: 0, name, path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Default::default() })?;
        Ok(())
    };
    if report(added(), window, cx).is_some() {
        cx.set_global(MediaAdded);
        Notice::success(t!("Added 1 file to Media.")).show(window, cx);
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

/// Empty is automatic; anything else that isn't a port is refused, unsaved.
pub fn save_port(text: &str, window: &mut Window, cx: &mut App) {
    let port = match parse_port(text) {
        Ok(port) => port,
        Err(()) => {
            let notice = t!("Enter a port number (1–65535), or leave it empty to let Worship Badi choose.");
            return Notice::warning(notice).show(window, cx);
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

fn parse_port(text: &str) -> Result<Option<u16>, ()> {
    match text.trim() {
        "" => Ok(None),
        text => text.parse::<u16>().ok().filter(|&p| p > 0).map(Some).ok_or(()),
    }
}

pub fn new_pin(window: &mut Window, cx: &mut App) {
    let question = Question::new(
        t!("Make a new PIN?"),
        t!("Phones using the remote now will have to sign in again, with the new PIN or the new code."),
        t!("New PIN"),
    );
    ask_final(question.harmless(), window, cx, |window, cx| {
        let (db, prefs) = library(cx);
        let pin = remote::guard::new_pin();
        if report(db.set_setting("remote_pin", &pin), window, cx).is_some() {
            // The operator gives the running server the new PIN, which signs every phone out.
            prefs.update(cx, |p, cx| {
                p.remote_pin = pin;
                cx.notify();
            });
        }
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

fn devices_text(status: &Status) -> SharedString {
    let devices = signed_in_text(status);
    match readers_text(status) {
        None => devices,
        Some(readers) => format!("{devices} · {readers}").into(),
    }
}

fn readers_text(status: &Status) -> Option<SharedString> {
    match status.readers {
        0 => None,
        1 => Some(t!("1 person reading along").into()),
        n => Some(t!("%{count} people reading along", count = n).into()),
    }
}

/// `devices_text` of what is there; None if nothing is.
fn connected_text(status: &Status) -> Option<SharedString> {
    if status.phones + status.screens > 0 { Some(devices_text(status)) } else { readers_text(status) }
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

pub fn render(port: &Entity<InputState>, church: &Entity<InputState>, cx: &mut App) -> AnyElement {
    let on = library(cx).1.read(cx).remote;
    let status = status(cx);
    let allow = switch("remote-on", t!("Let phones and screens connect"), on)
        .on_click(|on: &bool, window, cx| if *on { set_on(true, window, cx) } else { turn_off(window, cx) });
    let mut rows = vec![
        setting_row(
            t!("Let phones and screens connect"),
            t!("A phone on the same Wi-Fi as this computer runs the slides as a remote, and a TV, tablet or phone \
                shows the stage display, in its web browser. Nothing goes to the internet."),
            allow,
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
        let show = pill(Button::new("remote-connect"), true)
            .label(t!("Show how to connect…"))
            .on_click(|_, window, cx| open_connect_dialog(window, cx));
        rows.push(setting_row(t!("Connect a phone or screen"), help, show, cx).into_any_element());
        let pin = library(cx).1.read(cx).remote_pin.clone();
        let control = h_flex()
            .gap_3()
            .child(div().typed(Type::Title).child(parts::words(remote::grouped(&pin))))
            .child(pill(Button::new("remote-new-pin"), true).label(t!("New PIN…")).on_click(|_, window, cx| new_pin(window, cx)));
        let help = t!("Type this PIN on a phone to control the slides, or scan the code under Show how to connect. Only share it with your team. A new PIN signs out every phone used as a remote.");
        rows.push(setting_row(t!("PIN for the phone remote"), help, control, cx).into_any_element());
    }
    let mut words = vec![];
    if let Some(port) = status.port.filter(|_| on) {
        // This computer's own address: OBS or vMix usually runs on it, and it stays the same on any network.
        let here = format!("http://{}/stream", remote::typed("127.0.0.1", port));
        let mut help = t!(
            "In OBS, add a Browser source with this address (in vMix, a Web Browser input): %{address}. The words appear at the bottom with no background, using the \"Lower third\" theme.",
            address = here
        )
        .into_owned();
        if let Some(ip) = address() {
            let other = format!("http://{}/stream", remote::typed(&ip, port));
            help = format!("{help} {}", t!("On another computer, use %{address}.", address = other));
        }
        let copy = pill(Button::new("remote-stream-copy"), true).label(t!("Copy")).accessibility_label(t!("Copy the address")).on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(here.clone()));
            Notice::success(t!("Address copied")).id::<AddressCopied>().show(window, cx);
        });
        words.push(setting_row(t!("Words for a video stream"), help, copy, cx).into_any_element());
        let reading = library(cx).1.read(cx).remote_words;
        let switch = switch("remote-words", t!("Show the words on people's phones"), reading)
            .on_click(|on: &bool, window, cx| set_words(*on, window, cx));
        // Licence summaries don't mention lyrics on people's own phones, so the operator is told to ask.
        let help = t!("Anyone on this Wi-Fi can read along, without a PIN. A licence to project songs may not cover showing \
                       them on people's phones: ask your licence provider.");
        words.push(setting_row(t!("Show the words on people's phones"), help, switch, cx).into_any_element());
        if reading {
            let name = t!("Also while the output is hidden");
            let hidden = parts::switch("remote-words-hidden", name.clone(), library(cx).1.read(cx).remote_words_hidden)
                .on_click(|on: &bool, window, cx| set_words_hidden(*on, window, cx));
            let help = t!("Turn this on if you don't use a projector. When it is off, people's phones stay blank until an output is showing.");
            words.push(setting_row(name, help, hidden, cx).into_any_element());
            let now = library(cx).1.read(cx).remote_words_colors;
            // As in words.css, in the order of `COLORS`.
            let sets = [(t!("Dark").into(), 0x0a0a0a, 0xf5f5f5), (t!("Light").into(), 0xffffff, 0x0a0a0a), (t!("Warm").into(), 0xf6ecd9, 0x2b2118)];
            let chosen = COLORS.iter().position(|colors| *colors == now).unwrap_or(0);
            let choose = |ix: usize, window: &mut Window, cx: &mut App| set_words_colors(COLORS[ix], window, cx);
            let colors = swatches("remote-words-colors", t!("Colours to start with"), sets, chosen, choose, cx);
            let help = t!("Until a person picks their own on their phone.");
            words.push(setting_row(t!("Colours to start with"), help, colors, cx).into_any_element());
            let help = t!("Shown on people's phones while there are no words. Leave it empty to show none.");
            let name = field(church, t!("Church name"), parts::NORMAL).w(scaled(230.));
            words.push(setting_row(t!("Church name"), help, name, cx).into_any_element());
        }
        if let Some(code) = address().filter(|_| reading).map(|ip| remote::words_qr(&ip, port)) {
            let add = pill(Button::new("remote-words-code"), true)
                .label(t!("Add to Media"))
                .on_click(move |_, window, cx| add_code(&code, window, cx));
            let help = t!("A picture of the QR code people scan, to project before the service.");
            words.push(setting_row(t!("QR code for people's phones"), help, add, cx).into_any_element());
        }
    }
    let port_row = || {
        setting_row(
            t!("Port"),
            t!("Leave this empty unless Worship Badi says the port is already in use. If you change it, phones and screens need the new address."),
            field(port, t!("Port"), parts::NORMAL).w(scaled(120.)),
            cx,
        )
    };
    let port = on.then(|| section(t!("Advanced"), group([port_row().into_any_element()], cx), cx));
    let connect = section(t!("Connect"), group(rows, cx), cx);
    let words = (!words.is_empty()).then(|| section(t!("Words on other devices"), group(words, cx), cx));
    page("remote", [Some(connect), words, port].into_iter().flatten(), cx)
}

pub fn open_connect_dialog(window: &mut Window, cx: &mut App) {
    dialog::open(None, window, cx, |window, cx| {
        let (on, words) = library(cx).1.read_with(cx, |p, _| (p.remote, p.remote && p.remote_words));
        let title = t!("Connect a phone or screen");
        // A third card, in Settings' smallest window too.
        let width = if words { px(960.).min(window.viewport_size().width - px(40.)) } else { px(760.) };
        if !on {
            let about = t!("Run the slides from a phone, or show the stage display on a TV, tablet or phone: in its web \
                            browser, on the same Wi-Fi as this computer. Nothing goes to the internet.");
            // It stays, to show how to connect.
            let turn_on = |window: &mut Window, cx: &mut App| set_on(true, window, cx);
            return Dialog::new(title, div().child(parts::words(about))).exact_width(width).main(t!("Turn on"), turn_on);
        }
        let status = status(cx);
        let muted = crate::look::secondary(false, cx);
        let pin = library(cx).1.read(cx).remote_pin.clone();
        let body = match (&status.error, status.port, address()) {
            (Some(error), _, _) => div().child(dialog::problem(error.clone().into())),
            (None, Some(port), Some(ip)) => {
                let typed = remote::typed(&ip, port);
                let local = crate::platform::local_host_name().map(|name| remote::typed(&format!("{name}.local"), port));
                let card = |title: SharedString| {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .p_4()
                        .rounded(parts::GROUP)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(heading(title))
                };
                let small = |text: SharedString| div().typed(Type::Body).text_color(muted).child(parts::words(text));
                let phone = card(t!("Phone remote").into())
                    .child(qr(&remote::remote_qr(&ip, port, &pin)))
                    .child(div().typed(Type::Body).child(parts::words(t!("Scan the code with the phone's camera: it signs in by itself."))))
                    .child(small(t!("or open %{address} and type the PIN", address = format!("{typed}/remote")).into()))
                    .child(div().typed(Type::Large).child(parts::words(remote::grouped(&pin))));
                let stage = card(t!("Stage display").into())
                    .child(qr(&remote::stage_qr(&ip, port)))
                    .child(div().typed(Type::Body).child(parts::words(t!("Scan the code, or on the screen's browser, type:"))))
                    .child(div().typed(if words { Type::Heading } else { Type::Title }).child(parts::words(typed.clone())))
                    .when_some(local, |d, local| d.child(small(t!("or %{address}", address = local).into())));
                let readers = words.then(|| {
                    card(t!("People's phones").into())
                        .child(qr(&remote::words_qr(&ip, port)))
                        .child(div().typed(Type::Body).child(parts::words(t!("Scan the code to read the words along, without a PIN."))))
                        .child(small(t!("or open %{address}", address = format!("{typed}/words")).into()))
                });
                let connected = status.phones + status.screens + status.readers > 0;
                v_flex()
                    .gap_4()
                    .child(h_flex().gap_4().items_stretch().child(phone).child(stage).children(readers))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .typed(Type::Body)
                            .child(div().size_2().rounded_full().bg(if connected { cx.theme().success } else { muted }))
                            .child(LiveRegion::new("devices", devices_text(&status)))
                            .child(div().text_color(muted).child(parts::words(t!("Phones and screens must be on the same Wi-Fi as this computer.")))),
                    )
            }
            (None, _, _) => div().child(parts::words(t!("This computer isn't on a network. Connect it to the Wi-Fi first."))),
        };
        let turn_off = Button::new("remote-turn-off").label(t!("Turn off")).on_click(|_, window, cx| turn_off(window, cx));
        Dialog::done(title, body).exact_width(width).extra(turn_off)
    });
}

/// Every code's box, in points: 5 to each square of the phone's code, which has the most.
const QR_SIDE: f32 = 185.;
/// The white a code needs round it, in squares.
const QUIET: i32 = 4;

/// Dark on white in both appearances, each square a whole number of points so it stays sharp. The dialog's codes are
/// made once each and kept while their text (address, port, PIN) stays the same.
fn qr(text: &str) -> AnyElement {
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
    let n = code.size();
    let module = (QR_SIDE / (n + 2 * QUIET) as f32).floor().max(1.);
    let edge = ((QR_SIDE - module * n as f32) / 2.).floor();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.paint_quad(fill(Bounds::new(bounds.origin, size(px(QR_SIDE), px(QR_SIDE))), white()));
            for y in 0..n {
                let mut x = 0;
                while x < n {
                    let start = x;
                    while x < n && code.get_module(x, y) {
                        x += 1;
                    }
                    if x > start {
                        let at = point(px(edge + start as f32 * module), px(edge + y as f32 * module));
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
    .size(px(QR_SIDE))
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
        let connected = |phones, readers| super::connected_text(&Status { phones, readers, ..Status::default() });
        assert_eq!(connected(0, 0), None);
        assert_eq!(connected(0, 3).unwrap(), "3 people reading along");
        assert_eq!(connected(2, 1).unwrap(), "2 phones connected · 1 person reading along");
    }
}
