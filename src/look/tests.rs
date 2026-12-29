use super::palette::{Channels, contrast, luminance, over};
use super::picture::{Baked, bake, decode, kept, tile};
use super::{Backdrop, FONT, FONTS, Look, Palette, Preset, Tone, pixel};
use crate::db::Db;
use gpui_kit::{Bounds, Rgba, point, px, rgb, size};
use image::RgbImage;

fn modes() -> impl Iterator<Item = (bool, Tone)> {
    [true, false].into_iter().flat_map(|dark| Tone::ALL.map(|tone| (dark, tone)))
}

fn channels(color: Rgba) -> Channels {
    [color.r, color.g, color.b]
}

fn lowest(baked: &Baked, palette: &Palette) -> (f32, &'static str) {
    let mut pixels: Vec<[u8; 4]> = baked.pixels.pixels().map(|p| p.0).collect();
    pixels.sort_unstable();
    pixels.dedup();
    let surfaces = palette.surfaces();
    let mut lowest = (f32::MAX, "");
    for [b, g, r, _] in pixels {
        let drawn = [r, g, b].map(|v| f32::from(v) / 255.);
        for (place, text, on) in &surfaces {
            let ratio = contrast(*text, on.iter().fold(drawn, |under, c| over(under, *c)));
            if ratio < lowest.0 {
                lowest = (ratio, place);
            }
        }
    }
    lowest
}

/// Smaller than what is drawn, for the time it takes; the picture is softened as a part of its size.
fn small(picture: &RgbImage) -> RgbImage {
    image::imageops::thumbnail(picture, 240, 240 * picture.height() / picture.width())
}

#[test]
fn every_word_can_be_read_over_every_preset() {
    std::thread::scope(|threads| {
        for preset in Preset::ALL {
            threads.spawn(move || {
                let picture = small(&decode(preset.jpeg()).unwrap());
                for ((dark, tone), blur) in modes().flat_map(|mode| [0, 80, 100].map(|blur| (mode, blur))) {
                    let palette = Palette::of(dark, tone);
                    let (ratio, place) = lowest(&bake(&picture, blur, palette), palette);
                    assert!(ratio >= 4.5, "{preset:?} {tone:?}, dark {dark}, blur {blur}: {ratio:.2} on the {place}");
                }
            });
        }
    });
}

/// Pictures harder than any preset.
fn hard_pictures() -> Vec<(&'static str, RgbImage)> {
    let plain = |color: [u8; 3]| RgbImage::from_pixel(64, 40, image::Rgb(color));
    let checks = RgbImage::from_fn(64, 40, |x, y| image::Rgb([if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 }; 3]));
    let halves = RgbImage::from_fn(64, 40, |x, _| image::Rgb(if x < 32 { [255, 255, 0] } else { [0, 0, 255] }));
    let mut pictures = vec![("checks", checks), ("halves", halves)];
    pictures.extend([
        ("white", plain([255; 3])),
        ("black", plain([0; 3])),
        ("red", plain([255, 0, 0])),
        ("green", plain([0, 255, 0])),
        ("blue", plain([0, 0, 255])),
        ("cyan", plain([0, 255, 255])),
        ("magenta", plain([255, 0, 255])),
        ("yellow", plain([255, 255, 0])),
        ("purple and blue", RgbImage::from_fn(64, 40, |x, _| image::Rgb(if x < 32 { [64, 0, 128] } else { [0, 0, 224] }))),
    ]);
    pictures
}

#[test]
fn every_word_can_be_read_over_hard_pictures() {
    let pictures = hard_pictures();
    for ((name, picture), (dark, tone)) in pictures.iter().flat_map(|p| modes().map(move |mode| (p, mode))) {
        for blur in [0, 100] {
            let palette = Palette::of(dark, tone);
            let (ratio, place) = lowest(&bake(picture, blur, palette), palette);
            assert!(ratio >= 4.5, "{name} {tone:?}, dark {dark}, blur {blur}: {ratio:.2} on the {place}");
        }
    }
}

/// What is drawn on the washed picture and on a popup besides plain words: its name, its colour, what it lies on, and
/// the contrast it needs. 3 for an edge or an icon, 4.5 for words.
fn controls(p: &Palette) -> Vec<(&'static str, Rgba, Vec<Rgba>, f32)> {
    let mut pairs = vec![];
    for (place, base) in [("backdrop", vec![]), ("panel", vec![p.panel]), ("card", vec![p.panel; 2])] {
        let on = |tops: &[Rgba]| base.iter().copied().chain(tops.iter().copied()).collect::<Vec<_>>();
        pairs.extend([
            ("field edge", p.field_line, on(&[]), 3.),
            ("field edge, inside", p.field_line, on(&[p.field]), 3.),
            ("typed words", p.text, on(&[p.field]), 4.5),
            ("placeholder", p.placeholder, on(&[p.field]), 4.5),
            ("switch, on", p.primary, on(&[]), 3.),
            ("knob, on", p.knob, on(&[p.primary]), 3.),
            ("knob, off", p.knob, on(&[p.field_line]), 3.),
            ("ring", p.ring, on(&[]), 3.),
            ("ring round a field", p.ring, on(&[p.field]), 3.),
            ("danger button", p.danger, on(&[p.danger_fill]), 4.5),
            ("warning button", p.warning, on(&[p.warning_fill]), 4.5),
            ("marked words", p.text, on(&[p.field, p.marked]), 4.5),
        ]);
        // Lighter it is pink. The filled LIVE tag says the same, in words; no card has the outline.
        if place != "card" {
            pairs.push(("live", p.live, on(&[]), 2.5));
        }
        // No row lies on the backdrop itself.
        if place != "backdrop" {
            pairs.extend([
                ("edge of a chosen row", p.ring, on(&[p.selection]), 3.),
                ("danger icon on a chosen row", p.danger, on(&[p.selection]), 3.),
                ("warning icon on a chosen row", p.warning, on(&[p.selection]), 3.),
            ]);
        }
    }
    pairs
}

#[test]
fn every_control_shows_on_every_backdrop() {
    let presets = Preset::ALL.map(|preset| small(&decode(preset.jpeg()).unwrap()));
    let pictures: Vec<RgbImage> = presets.into_iter().chain(hard_pictures().into_iter().map(|(_, picture)| picture)).collect();
    let off = std::sync::Mutex::new(vec![]);
    std::thread::scope(|threads| {
        for (dark, tone) in modes() {
            let (pictures, off) = (&pictures, &off);
            threads.spawn(move || {
                let p = Palette::of(dark, tone);
                let mut under = vec![];
                for picture in pictures {
                    for blur in [0, 100] {
                        let baked = bake(picture, blur, p);
                        under.extend(baked.pixels.pixels().map(|p| [p.0[2], p.0[1], p.0[0]]));
                    }
                }
                under.sort_unstable();
                under.dedup();
                let popup = channels(p.popup).map(|v| (v * 255.).round() as u8);
                under.push(popup);
                for (name, color, on, least) in controls(p) {
                    let ratio = |under: &[u8; 3]| {
                        let drawn = under.map(|v| f32::from(v) / 255.);
                        contrast(color, on.iter().fold(drawn, |under, c| over(under, *c)))
                    };
                    let lowest = under.iter().map(ratio).fold(f32::MAX, f32::min);
                    if lowest < least {
                        off.lock().unwrap().push(format!("{tone:?}, dark {dark}: {lowest:.2}, not {least}, for {name} ({} under)", on.len()));
                    }
                }
            });
        }
    });
    let mut off = off.into_inner().unwrap();
    off.sort();
    assert!(off.is_empty(), "{off:#?}");
}

#[test]
fn sample_words_dont_pass_for_typed_ones() {
    for (dark, tone) in modes() {
        let p = Palette::of(dark, tone);
        let field = over(over(channels(p.wash), p.panel), p.field);
        let (typed, sample) = (contrast(p.text, field), contrast(p.placeholder, field));
        assert!(typed / sample >= 1.7, "{tone:?}, dark {dark}: {sample:.2} beside {typed:.2}");
    }
}

/// Popups are solid, and filled controls bring their own background.
#[test]
fn every_word_can_be_read_on_popups_and_filled_controls() {
    for (dark, tone) in modes() {
        let p = Palette::of(dark, tone);
        let popup = channels(p.popup);
        let white = rgb(0xffffff);
        let pairs = [
            ("popup", p.text, popup),
            ("popup, secondary", p.secondary, popup),
            ("popup row", p.text, over(popup, p.popup_hover)),
            ("popup row, secondary", p.secondary, over(popup, p.popup_hover)),
            ("popup button", p.text, over(popup, p.raised)),
            ("popup, danger", p.danger, popup),
            ("popup, warning", p.warning, popup),
            ("merge, to confirm", p.text, over(popup, Rgba { a: 0.1, ..p.warning })),
            ("merge, to confirm: its button", p.danger, over(over(popup, Rgba { a: 0.1, ..p.warning }), p.danger_fill)),
            ("primary", p.primary_text, channels(p.primary)),
            ("live tag", white, channels(p.live_tag)),
        ];
        for (name, text, under) in pairs {
            let ratio = contrast(text, under);
            assert!(ratio >= 4.5, "{tone:?}, dark {dark}: {ratio:.2} for {name}");
        }
        for (name, solid) in [("popup", p.popup), ("primary", p.primary), ("live tag", p.live_tag), ("wash", p.wash)] {
            assert_eq!(solid.a, 1., "{name} is see-through");
        }
    }
}

/// The wash of the approved pictures of the look: presets in the order of `Preset::ALL`.
#[test]
fn the_wash_is_the_one_the_look_was_approved_with() {
    let approved = [
        (true, Tone::Soft, [0.62, 0.72, 0.82, 0.75, 0.62, 0.79, 0.70, 0.62]),
        (true, Tone::Muted, [0.45, 0.60, 0.73, 0.63, 0.45, 0.69, 0.58, 0.45]),
        (true, Tone::Neutral, [0.80; 8]),
        (false, Tone::Soft, [0.74; 8]),
        (false, Tone::Muted, [0.70, 0.70, 0.68, 0.67, 0.72, 0.67, 0.71, 0.69]),
        (false, Tone::Neutral, [0.86; 8]),
    ];
    let pictures = Preset::ALL.map(|preset| decode(preset.jpeg()).unwrap());
    let mut off = vec![];
    for (dark, tone, washes) in approved {
        for ((preset, picture), wash) in Preset::ALL.iter().zip(&pictures).zip(washes) {
            let made = bake(&small(picture), Look::default().blur, Palette::of(dark, tone)).wash;
            if (made - wash).abs() > 0.03 {
                off.push(format!("{preset:?} {tone:?}, dark {dark}: {made:.3}, not {wash}"));
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

#[test]
fn a_dark_picture_shows_no_bands() {
    let ramp = RgbImage::from_fn(960, 540, |x, _| image::Rgb([20 + (x / 60) as u8; 3]));
    let baked = bake(&ramp, 80, Palette::of(true, Tone::Neutral));
    // Rounded one way it is a few flat stripes, with an edge between them.
    let row: Vec<u8> = (0..960).map(|x| baked.pixels.get_pixel(x, 270).0[0]).collect();
    let changes = row.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(changes > 200, "{changes} changes in {row:?}");
}

#[test]
fn a_preset_is_known_by_what_is_in_the_file() -> anyhow::Result<()> {
    let db = Db::open_in_memory()?;
    let file = db.media_dir().join("Sunday.jpg");
    for preset in Preset::ALL {
        std::fs::write(&file, preset.jpeg())?;
        assert_eq!(Preset::in_file(&file), Some(preset));
        let picture = decode(preset.jpeg())?;
        assert_eq!((picture.width(), picture.height()), (1920, 1080), "{preset:?} is soft on a projector");
    }
    let mut other = Preset::Dusk.jpeg().to_vec();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&file, other)?;
    assert_eq!(Preset::in_file(&file), None);
    assert_eq!(Preset::in_file(&db.media_dir().join("gone.jpg")), None);
    std::fs::remove_dir_all(db.media_dir())?;
    Ok(())
}

#[test]
fn a_look_is_read_back_and_anything_unknown_is_the_default() -> anyhow::Result<()> {
    let db = Db::open_in_memory()?;
    assert_eq!(Look::load(&db), Look { backdrop: Backdrop::Preset(Preset::Indigo), tone: Tone::Soft, blur: 80 });
    for backdrop in Preset::ALL.map(Backdrop::Preset).into_iter().chain([Backdrop::Own(12)]) {
        for (tone, blur) in Tone::ALL.into_iter().zip([0, 55, 100]) {
            let look = Look { backdrop, tone, blur };
            look.save(&db)?;
            assert_eq!(Look::load(&db), look);
        }
    }
    for (key, value) in [("window_background", "own:x"), ("window_tone", "loud"), ("window_blur", "101")] {
        db.set_setting(key, value)?;
    }
    assert_eq!(Look::load(&db), Look::default());
    db.set_setting("window_background", "")?;
    db.set_setting("window_blur", "-1")?;
    assert_eq!(Look::load(&db), Look::default());
    Ok(())
}

#[test]
fn a_picture_is_kept_small_and_upright() -> anyhow::Result<()> {
    let dir = crate::package::TempDir::new("look-test-kept")?;
    let wide = dir.join("wide.png");
    RgbImage::from_pixel(4000, 1000, image::Rgb([200, 40, 40])).save(&wide)?;
    let picture = decode(&kept(&wide)?)?;
    assert_eq!((picture.width(), picture.height()), (1600, 400));

    // Red on the left as stored, turned a quarter clockwise by its EXIF orientation: red on top.
    let turned = dir.join("turned.jpg");
    let stored = RgbImage::from_fn(60, 40, |x, _| image::Rgb(if x < 30 { [220, 30, 30] } else { [30, 30, 220] }));
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(std::fs::File::create(&turned)?);
    image::ImageEncoder::set_exif_metadata(
        &mut encoder,
        b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00".to_vec(),
    )?;
    encoder.encode_image(&stored)?;
    let picture = decode(&kept(&turned)?)?;
    assert_eq!((picture.width(), picture.height()), (40, 60));
    let (top, bottom) = (picture.get_pixel(20, 5).0, picture.get_pixel(20, 55).0);
    assert!(top[0] > 150 && bottom[2] > 150, "{top:?} {bottom:?}");

    // The colour of a see-through pixel isn't part of the picture.
    let clear = dir.join("clear.png");
    image::RgbaImage::from_fn(60, 40, |x, _| image::Rgba([255, 0, 0, if x < 30 { 0 } else { 255 }])).save(&clear)?;
    let picture = decode(&kept(&clear)?)?;
    let (left, right) = (picture.get_pixel(5, 20).0, picture.get_pixel(55, 20).0);
    assert!(left.iter().all(|v| v.abs_diff(128) < 12) && right[0] > 240 && right[1] < 30, "{left:?} {right:?}");

    let words = dir.join("words.png");
    std::fs::write(&words, "not a picture")?;
    assert!(kept(&words).is_err());
    Ok(())
}

#[test]
fn a_tile_shows_the_middle_of_a_picture_of_any_shape() -> anyhow::Result<()> {
    let jpeg = |width, height| -> anyhow::Result<Vec<u8>> {
        let third = |x: u32, y: u32| if width > height { x * 3 / width } else { y * 3 / height };
        let picture = RgbImage::from_fn(width, height, |x, y| image::Rgb(if third(x, y) == 1 { [0, 0, 255] } else { [255, 0, 0] }));
        let mut jpeg = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&picture)?;
        Ok(jpeg)
    };
    for (width, height) in [(1600, 1), (1, 1600), (900, 100), (100, 900)] {
        let tile = tile(&jpeg(width, height)?, (320, 200))?;
        assert_eq!(tile.size(0), gpui_kit::size(320.into(), 200.into()));
        // BGRA.
        let middle = &tile.as_bytes(0).unwrap()[(100 * 320 + 160) * 4..][..3];
        assert!(middle[0] > 200 && middle[2] < 60, "{width}×{height}: {middle:?}");
    }
    Ok(())
}

/// The systems find a face by these; that each is then drawn as its own is the e2e scenario `title_bar`.
#[test]
fn every_font_file_names_its_family_and_weight() {
    assert_eq!(FONTS.map(ttf_weight), [500, 600, 700, 800].map(|weight| (weight, FONT.to_string())));
}

/// The weight class (OS/2) and the family (name 1) in a font file.
fn ttf_weight(file: &[u8]) -> (u16, String) {
    let u16_at = |at: usize| u16::from_be_bytes([file[at], file[at + 1]]);
    let u32_at = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let table = |tag: &[u8]| (0..u16_at(4) as usize).map(|i| 12 + 16 * i).find(|&r| &file[r..r + 4] == tag).map(|r| u32_at(r + 8)).unwrap();
    let name = table(b"name");
    let family = (0..u16_at(name + 2) as usize)
        .map(|i| name + 6 + 12 * i)
        .find(|&r| u16_at(r) == 3 && u16_at(r + 6) == 1)
        .map(|r| {
            let at = name + u16_at(name + 4) as usize + u16_at(r + 10) as usize;
            let units: Vec<u16> = (0..u16_at(r + 8) as usize / 2).map(|i| u16_at(at + 2 * i)).collect();
            String::from_utf16(&units).unwrap()
        })
        .unwrap();
    (u16_at(table(b"OS/2") + 4), family)
}

#[test]
fn a_live_outline_is_the_only_red() {
    let red = |c: Rgba| c.r > 0.6 && c.g < 0.5 * c.r && c.b < 0.5 * c.r;
    for (dark, tone) in modes() {
        let p = Palette::of(dark, tone);
        assert!(red(p.live) && luminance(channels(p.live)) > 0.);
        for calm in [p.primary, p.text, p.ring, p.warning, p.popup, p.wash] {
            assert!(!red(calm), "{tone:?}, dark {dark}: {calm:?}");
        }
    }
}

#[test]
fn the_backdrops_colour_is_found_where_it_is_drawn() {
    // Twice as wide as the window's shape asks: a quarter is cut off at each side.
    let picture = RgbImage::from_fn(400, 100, |x, y| image::Rgb([(x / 2) as u8, y as u8, 0]));
    let pixels = image::RgbaImage::from_fn(400, 100, |x, y| {
        let [r, g, b] = picture.get_pixel(x, y).0;
        image::Rgba([b, g, r, 255])
    });
    let (image, view) = (Baked { pixels, wash: 0. }.image(), Bounds::new(point(px(0.), px(0.)), size(px(400.), px(200.))));
    for (x, y, wide, down) in [(0., 0., 50., 0.), (200., 100., 100., 50.), (399.9, 199.9, 149., 99.), (900., 900., 199., 99.)] {
        let [r, g, _] = pixel(&image, view, point(px(x), px(y))).unwrap().map(|v| (v * 255.).round());
        assert_eq!((r, g), (wide, down), "at {x}, {y}");
    }
}

#[test]
fn controls_dialogs_and_notices_are_the_shared_ones() {
    const INSTEAD: [(&str, &str); 15] = [
        ("open_dialog(", "look::dialog::open"),
        ("open_alert_dialog(", "look::dialog::ask or ask_final"),
        ("push_notification(", "look::notice::Notice"),
        ("Notification::", "look::notice::Notice"),
        ("ButtonGroup", "parts::segmented"),
        ("TabBar::", "parts::segmented"),
        ("DropdownButton", "parts::OpensMenu"),
        ("DropdownMenu", "parts::OpensMenu, which a screen reader can open"),
        ("NumberInput::new(", "parts::number"),
        ("DatePicker::new(", "parts::date"),
        ("TimeField::new(", "parts::time"),
        ("Switch::new(", "parts::switch"),
        (" Input::new(", "parts::field or search_field"),
        ("(Input::new(", "parts::field or search_field"),
        ("Textarea::new(", "parts::text_area"),
    ];
    let found = outside_look(|_, line| INSTEAD.iter().find(|(kit, _)| line.contains(kit)).map(|(_, part)| part.to_string()));
    assert!(found.is_empty(), "the kit's own control, dialog or notice outside src/look/:\n{}", found.join("\n"));
}

/// The lines of the app outside `src/look/` for which `instead`, given the file under `src/` and the line, names what
/// belongs there.
fn outside_look(instead: impl Fn(&str, &str) -> Option<String>) -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut dirs, mut files, mut found) = (vec![root.clone()], 0, vec![]);
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path != root.join("look") {
                    dirs.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "rs") {
                continue;
            }
            files += 1;
            let file = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            for (ix, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                if let Some(part) = instead(&file, line) {
                    found.push(format!("src/{file}:{}: use {part}: {}", ix + 1, line.trim()));
                }
            }
        }
    }
    assert!(files > 50, "looked at only {files} files");
    found
}

#[test]
fn text_and_control_sizes_are_the_shared_ones() {
    /// Drawn for the audience, the band or paper, at the size of that picture.
    const PICTURES: [&str; 5] = ["output.rs", "layers.rs", "operator/stage.rs", "operator/chord_chart.rs", "operator/print/"];
    /// What Identify shows across a screen.
    const LINES: [(&str, &str); 3] = [
        ("operator/controls.rs", "text_size(px(96.)"),
        ("operator/controls.rs", "self.label"),
        ("operator/controls.rs", "self.outputs"),
    ];
    const TEXT: [&str; 15] = [
        ".text_size(", ".text_xs(", ".text_sm(", ".text_base(", ".text_lg(", ".text_xl(", ".text_2xl(", ".text_3xl(",
        ".font_weight(", ".font_normal(", ".font_medium(", ".font_semibold(", ".font_bold(", ".font_extrabold(", ".line_height(relative",
    ];
    // A number written into one of these: `.h(px(33.))` and `.h(scaled(33.))`, not `.h(scaled(parts::NORMAL))`.
    const SIZES: [(&str, &str); 4] = [
        (".rounded(", "parts::TIGHT, PICTURE, GROUP, PANEL, FULL or RADIUS"),
        (".h(", "parts::SMALL, NORMAL or LARGE, or a named constant"),
        (".gap(", "gap_1 to gap_6"),
        (".size(", "a part, an icon size of the kit or a named constant"),
    ];
    let number = |line: &str, call: &str| {
        line.match_indices(call).any(|(at, _)| {
            let value = &line[at + call.len()..];
            let value = value.strip_prefix("px(").or_else(|| value.strip_prefix("scaled(")).unwrap_or("");
            // Hairlines and dots.
            value.split(')').next().and_then(|n| n.trim_end_matches('.').parse::<f32>().ok()).is_some_and(|n| n > 9.)
        })
    };
    let found = outside_look(|file, line| {
        if PICTURES.iter().any(|picture| file.starts_with(picture)) || LINES.iter().any(|(f, l)| file == *f && line.contains(l)) {
            return None;
        }
        if TEXT.iter().any(|call| line.contains(call)) {
            return Some("parts::Typed::typed with a Type".into());
        }
        SIZES.iter().find(|(call, _)| number(line, call)).map(|(_, part)| part.to_string())
    });
    assert!(found.is_empty(), "a size of its own outside src/look/:\n{}", found.join("\n"));
}

#[test]
fn a_solid_look_hides_the_picture_and_shows_its_edges() {
    for dark in [true, false] {
        for tone in [Tone::Soft, Tone::Muted, Tone::Neutral] {
            let p = Palette::solid(dark, tone);
            assert_eq!((p.dark, p.wash, p.least_wash), (dark, Palette::of(dark, tone).wash, 1.));
            assert!([p.panel, p.line, p.field, p.popup, p.popup_line].iter().all(|c| c.a == 1.), "{dark} {tone:?}");
            let [wash, panel] = [p.wash, p.panel].map(|c| [c.r, c.g, c.b]);
            assert!(contrast(p.line, wash).min(contrast(p.line, panel)) >= 3., "{dark} {tone:?}: the edges are faint");
            for (place, words, on) in p.surfaces() {
                let under = on.iter().fold(wash, |under, color| over(under, *color));
                assert!(contrast(words, under) >= 7. || [p.danger, p.warning].contains(&words), "{dark} {tone:?}: {place}");
            }
        }
    }
}

#[test]
fn a_caret_left_alone_stops_blinking() {
    let mut theme = gpui_kit::component::Theme::default();
    Palette::of(true, Tone::Soft).paint(&mut theme);
    assert!(theme.cursor_blink.interval().is_some() && theme.cursor_blink.idle_timeout().is_some());
}
