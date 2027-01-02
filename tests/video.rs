//! `harness = false` (Cargo.toml): the players live on the main thread, as in the app (libtest runs tests on other
//! threads). On macOS AVFoundation reports player status on its run loop; on Windows the thread is a COM
//! single-threaded apartment pumping messages, like GPUI's main thread; on Linux GStreamer needs neither, and the
//! thread only polls.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/video.rs"]
mod video;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../src/video_windows.rs"]
mod video;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../src/video_linux.rs"]
mod video;

#[cfg(target_os = "macos")]
use {
    objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject},
    objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode},
    objc2_core_video::{
        CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeightOfPlane,
        CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
        CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    },
};
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use {
    std::path::{Path, PathBuf},
    std::process::Command,
    std::time::{Duration, Instant},
    video::{Clip, Player},
};

/// None, after saying so, without ffmpeg.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn make_clip(dir: &Path, name: &str, input: &str, output_args: &[&str]) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).unwrap();
    let clip = dir.join(name);
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", input, "-t", "1"])
        .args(output_args)
        .arg(&clip)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        println!("video: skipped, needs ffmpeg to make a test clip");
        let _ = std::fs::remove_dir_all(dir);
        return None;
    }
    Some(clip)
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("worship-badi-video-{}", std::process::id()))
}

/// The test clips of `parts` are one colour at a time.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn colour(player: &Player) -> Option<&'static str> {
    Some(left_edge(player)?.0)
}

#[cfg(target_os = "macos")]
fn left_edge(player: &Player) -> Option<(&'static str, &'static str)> {
    let frame = player.frame.as_ref()?;
    // SAFETY: the buffer is locked while the first two bytes, blue and red chroma (420f), of its second plane's first
    // and last rows are read.
    let edge = unsafe {
        CVPixelBufferLockBaseAddress(frame, CVPixelBufferLockFlags::ReadOnly);
        let chroma = CVPixelBufferGetBaseAddressOfPlane(frame, 1).cast::<u8>();
        let last = (CVPixelBufferGetHeightOfPlane(frame, 1) - 1) * CVPixelBufferGetBytesPerRowOfPlane(frame, 1);
        let edge = [0, last].map(|row| chroma.add(row).cast::<[u8; 2]>().read());
        CVPixelBufferUnlockBaseAddress(frame, CVPixelBufferLockFlags::ReadOnly);
        edge
    };
    let [top, bottom] = edge.map(|[cb, cr]| if cr > 180 { "red" } else if cb > 180 { "blue" } else { "green" });
    Some((top, bottom))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn left_edge(player: &Player) -> Option<(&'static str, &'static str)> {
    // Held, the app keeps the copy it has.
    #[cfg(target_os = "windows")]
    if player.held || player.blank {
        return None;
    }
    if player.frames == 0 {
        return None;
    }
    let size = player.video_size().unwrap()?;
    let pixels = copy(player, size).unwrap();
    let name = |row: u32| {
        let pixel = &pixels[(row * size.0 * 4) as usize..];
        if pixel[2] > 180 { "red" } else if pixel[0] > 180 { "blue" } else { "green" }
    };
    Some((name(0), name(size.1 - 1)))
}

/// `stored` as a phone held upright would have filmed it: on its side, with a note to turn it a quarter to the right.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn as_filmed_upright(stored: &Path) -> PathBuf {
    let clip = stored.with_extension("turned.mp4");
    let turn = ["-v", "error", "-y", "-display_rotation", "-90", "-i"];
    let made = Command::new("ffmpeg").args(turn).arg(stored).args(["-c", "copy"]).arg(&clip).status();
    assert!(made.unwrap().success(), "ffmpeg can't mark a clip as turned");
    clip
}

/// Stored, the clip's left half is red and its right half blue; turned, red is at the top.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn phone_video(dir: &Path) {
    let halves = "color=c=red:size=160x180:rate=30[l];color=c=blue:size=160x180:rate=30[r];[l][r]hstack";
    let clip = as_filmed_upright(&make_clip(dir, "stored.mp4", halves, &["-pix_fmt", "yuv420p"]).unwrap());

    let still = video::poster(&clip, (160, 160)).unwrap();
    let mut player = Player::open_here(&clip, true).unwrap();
    run(&mut player, Duration::from_secs(5), |p| left_edge(p).is_none()).unwrap();
    println!("video: a phone's video is {:?}, its still {:?}", left_edge(&player), still.dimensions());
    assert_eq!(still.dimensions(), (90, 160));
    assert!(still.get_pixel(45, 20).0[0] > 200 && still.get_pixel(45, 140).0[2] > 200, "a still on its side");
    assert_eq!(left_edge(&player), Some(("red", "blue")), "it plays on its side");
    // `left_edge` copies a frame into whatever size the player names: a squeezed one looks the same there.
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    assert_eq!(player.video_size().unwrap(), Some((180, 320)), "it plays squeezed");
    #[cfg(target_os = "macos")]
    assert_eq!(player.frame.as_ref().map(|f| (CVPixelBufferGetWidth(f), CVPixelBufferGetHeight(f))), Some((180, 320)));
}

/// A video that starts and ends inside its file (`Clip`): of a clip red for its first second, green for the next and
/// blue for the last, only the green part is ever shown, from its first frame on, and the part is what its
/// position and length count. Only the clip's first frame is a key frame, so every seek has red to decode first.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn parts(dir: &Path) {
    let colours = "color=c=red:size=320x180:rate=30:d=1[r];color=c=lime:size=320x180:rate=30:d=1[g];\
                   color=c=blue:size=320x180:rate=30:d=1[b];[r][g][b]concat=n=3:v=1[out0]";
    let output = ["-t", "3", "-pix_fmt", "yuv420p", "-g", "300", "-sc_threshold", "0"];
    // CI's Windows runners have no sound device, without which Media Foundation fails a file with sound.
    let clip = match cfg!(windows) {
        true => make_clip(dir, "colours.mp4", colours, &output),
        false => {
            let sound = format!("{colours};sine=frequency=440:duration=3[out1]");
            make_clip(dir, "colours.mp4", &sound, &[&output[..], &["-af", "volume=0.1", "-c:a", "aac"]].concat())
        }
    }
    .unwrap();
    let open_file = |file: &Path, start_ms, end_ms, repeat| {
        let mut player = Player::open_here(file, repeat).unwrap();
        player.pause();
        player.set_clip(Clip { volume: 0., start_ms, end_ms });
        player
    };
    let open = |start_ms, end_ms, repeat| open_file(&clip, start_ms, end_ms, repeat);
    let green = |p: &Player| {
        let colour = colour(p);
        assert!(colour.is_none_or(|c| c == "green"), "{colour:?} at {} s of the green part", p.position());
        colour.is_some()
    };
    let only_green = |p: &Player| {
        green(p);
        true
    };
    let near = |at: f64, expected: f64| (at - expected).abs() < 0.12;

    let mut once = open(1000, 2000, false);
    let opened = Instant::now();
    run(&mut once, Duration::from_secs(5), |p| !green(p)).unwrap();
    assert!(green(&once), "no frame of a part within 5 s");
    println!("video: first frame of a part after {:?}", opened.elapsed());
    run(&mut once, Duration::from_millis(300), only_green).unwrap();
    let length = once.duration().unwrap();
    assert!(once.paused() && near(once.position(), 0.) && near(length, 1.), "waits at {} of {length} s", once.position());
    once.play();
    let started = Instant::now();
    run(&mut once, Duration::from_secs(5), |p| only_green(p) && !p.ended()).unwrap();
    println!("video: played a 1 s part in {:?}", started.elapsed());
    assert!(once.ended() && once.position() == length, "ended {}, at {} s", once.ended(), once.position());
    assert!((0.7..2.).contains(&started.elapsed().as_secs_f64()), "a 1 s part took {:?}", started.elapsed());
    run(&mut once, Duration::from_millis(300), only_green).unwrap();
    once.play();
    run(&mut once, Duration::from_secs(5), |p| only_green(p) && !(0.02..0.7).contains(&p.position())).unwrap();
    assert!(!once.ended() && (0.02..0.7).contains(&once.position()), "replay at {} s", once.position());
    once.pause();
    once.seek(0.5);
    run(&mut once, Duration::from_millis(500), only_green).unwrap();
    assert!(near(once.position(), 0.5), "a seek to 0.5 s is at {} s", once.position());
    once.play();
    run(&mut once, Duration::from_secs(5), |p| only_green(p) && !p.ended()).unwrap();
    assert!(once.ended(), "never ended after a seek");
    once.play();
    run(&mut once, Duration::from_secs(5), |p| only_green(p) && !(0.02..0.7).contains(&p.position())).unwrap();
    assert!(!once.ended() && (0.02..0.7).contains(&once.position()), "replay at once at {} s", once.position());
    drop(once);

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        // macOS now and then never says that one is at its start, where it waited for good: one of 25 or so. Windows now
        // and then never hands over the picture there.
        let limit = Duration::from_secs(if cfg!(windows) { 20 } else { 5 });
        let mut short: Vec<_> = (0..10).map(|_| open(1000, 1200, false)).collect();
        for round in 0..6 {
            short.iter_mut().for_each(Player::play);
            let asked = Instant::now();
            while short.iter().any(|p| !p.ended()) {
                for player in &mut short {
                    player.poll().unwrap();
                    green(player);
                }
                assert!(asked.elapsed() < limit, "round {round}: {:?}", short.iter().map(Player::ended).collect::<Vec<_>>());
                #[cfg(target_os = "windows")]
                pump();
                #[cfg(target_os = "macos")]
                // SAFETY: reads an immutable CoreFoundation constant.
                CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.005, false);
            }
        }
    }

    // A phone's clip, cued: macOS, which turns it frame by frame, showed red in one opening of six or so.
    let phone = as_filmed_upright(&clip);
    for _ in 0..if cfg!(target_os = "macos") { 30 } else { 3 } {
        let mut player = open_file(&phone, 1000, 2000, false);
        run(&mut player, Duration::from_secs(5), |p| !green(p)).unwrap();
        assert!(green(&player), "no frame of a phone's part within 5 s");
    }

    for file in [&clip, &phone] {
        let mut looped = open_file(file, 1000, 2000, true);
        looped.play();
        run(&mut looped, Duration::from_secs(5), |p| !green(p)).unwrap();
        let (mut loops, mut at, mut longest) = (0, looped.position(), Duration::ZERO);
        let (mut last, mut changed) = (looped.frames, Instant::now());
        run(&mut looped, Duration::from_millis(3600), |p| {
            green(p);
            loops += u32::from(p.position() < at - 0.5);
            at = p.position();
            if p.frames != last {
                longest = longest.max(changed.elapsed());
                (last, changed) = (p.frames, Instant::now());
            }
            true
        })
        .unwrap();
        println!("video: a looping 1 s part started over {loops} times in 3.6 s, longest gap {longest:?}");
        assert!(loops >= 2 && !looped.ended(), "{loops} loops, ended {}", looped.ended());
    }

    for (start_ms, end_ms, expected, length) in [(2000, 0, "blue", 1.), (0, 1000, "red", 1.)] {
        let mut player = open(start_ms, end_ms, true);
        player.play();
        let (mut loops, mut at) = (0, 0.);
        run(&mut player, Duration::from_millis(4000), |p| {
            let colour = colour(p);
            assert!(colour.is_none_or(|c| c == expected), "{colour:?} in {start_ms}–{end_ms} ms");
            loops += u32::from(p.position() < at - 0.5);
            at = p.position();
            true
        })
        .unwrap();
        println!("video: {start_ms}–{end_ms} ms started over {loops} times in 4 s");
        assert!(loops >= 2 && colour(&player) == Some(expected), "{start_ms}–{end_ms} ms: {loops} loops, {:?}", colour(&player));
        assert!(near(player.duration().unwrap(), length), "{start_ms}–{end_ms} ms lasts {:?} s", player.duration());
    }

    let mut whole = open(60_000, 90_000, false);
    run(&mut whole, Duration::from_secs(5), |p| p.duration().is_none() || colour(p).is_none()).unwrap();
    assert!(near(whole.duration().unwrap(), 3.) && colour(&whole) == Some("red"), "{:?} s, {:?}", whole.duration(), colour(&whole));
}

/// Sends a paused player on to `to` seconds, `between` after it was sent to `first`: how long the picture there took.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn overtake(player: &mut Player, first: f64, between: Duration, to: f64, expected: &str, what: &str) -> Duration {
    let what = format!("{what}: sent to {first} s, {between:?} later to {to} s");
    // As the app shows it: a picture the player doesn't count isn't drawn.
    let mut shown = (player.frames, colour(player));
    let mut shows = |p: &Player| {
        if p.frames != shown.0 {
            shown = (p.frames, colour(p));
        }
        shown.1
    };
    player.seek(first);
    if !between.is_zero() {
        run(player, between, |p| shows(p).is_some()).unwrap();
    }
    player.seek(to);
    let (sent, mut back) = (Instant::now(), None);
    run(player, Duration::from_secs(20), |p| {
        back = back.or(Some(p.position()).filter(|at| sent.elapsed() < Duration::from_millis(900) && (at - to).abs() > 0.1));
        shows(p) != Some(expected)
    })
    .unwrap();
    let took = sent.elapsed();
    assert_eq!(shows(player), Some(expected), "{what}");
    assert_eq!(back, None, "{what}: it said another place");
    // Nothing of the first comes after it, nor the picture after it.
    run(player, Duration::from_millis(50), |p| shows(p).is_some()).unwrap();
    player.poll().unwrap();
    assert_eq!(shows(player), Some(expected), "{what}, a moment later");
    took
}

/// Two pictures a second, sent to just before the next one: the one to show started long before.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn long_pictures(dir: &Path) {
    let colours = "color=c=red:size=320x180:rate=2:d=1[r];color=c=lime:size=320x180:rate=2:d=1[g];\
                   color=c=blue:size=320x180:rate=2:d=1[b];color=c=red:size=320x180:rate=2:d=1[e];[r][g][b][e]concat=n=4:v=1";
    let clip = make_clip(dir, "slow.mp4", colours, &["-t", "4", "-pix_fmt", "yuv420p", "-bf", "0"]).unwrap();
    let long = Duration::from_secs(10);
    for (start_ms, end_ms, [green, blue]) in [(0, 0, [1.9, 2.9]), (1000, 3000, [0.9, 1.9])] {
        let what = format!("two pictures a second, {start_ms}–{end_ms} ms");
        let mut player = Player::open_here(&clip, false).unwrap();
        player.pause();
        player.set_clip(Clip { volume: 0., start_ms, end_ms });
        run(&mut player, long, |p| p.duration().is_none() || colour(p).is_none()).unwrap();
        for between in [0, 10, 20, 40, 60, 90, 150].map(Duration::from_millis) {
            for (first, to, expected) in [(blue, green, "green"), (green, blue, "blue")] {
                overtake(&mut player, first, between, to, expected, &what);
            }
        }
        // From the last picture of a part, the end is near.
        player.play();
        run(&mut player, long, |p| !p.ended() && p.position() < blue + 0.05).unwrap();
        assert!(player.ended() || player.position() >= blue + 0.05, "{what}: it didn't play on, at {} s", player.position());
    }
    println!("video: with two pictures a second, it shows the one of the place it was sent to last");
}

/// A move so slow that another is sent more than a second later, before it is there.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn slow_moves(dir: &Path) -> Vec<String> {
    let mut problems = vec![];
    let part = |colour: &str, out: &str| format!("color=c={colour}:size=3840x2160:rate=30:d=5[{out}]");
    let colours = [part("red", "r"), part("lime", "g"), part("blue", "b"), "[r][g][b]concat=n=3:v=1".into()].join(";");
    let args = ["-t", "15", "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-g", "9999", "-sc_threshold", "0"];
    let clip = make_clip(dir, "heavy.mp4", &colours, &args).unwrap();
    let long = Duration::from_secs(20);
    for (start_ms, end_ms) in [(0, 0), (300, 14_700)] {
        let mut player = Player::open_here(&clip, false).unwrap();
        player.pause();
        player.set_clip(Clip { volume: 0., start_ms, end_ms });
        run(&mut player, long, |p| p.duration().is_none() || colour(p).is_none()).unwrap();
        player.seek(14.);
        let (sent, mut back) = (Instant::now(), None);
        run(&mut player, long, |p| {
            back = back.or(Some((p.position(), sent.elapsed())).filter(|(at, _)| (at - 14.).abs() > 0.1));
            colour(p) != Some("blue")
        })
        .unwrap();
        let alone = sent.elapsed();
        assert_eq!(colour(&player), Some("blue"), "a slow move never ended");
        if let Some((at, after)) = back {
            problems.push(format!("4K, {start_ms}–{end_ms} ms: on its way to 14 s, it said {at} s after {after:?}"));
        }
        player.seek(1.);
        run(&mut player, long, |p| colour(p) != Some("red")).unwrap();
        let between = Duration::from_millis(1100);
        let took = overtake(&mut player, 14., between, 7., "green", &format!("4K, {start_ms}–{end_ms} ms"));
        println!("video: 4K, {start_ms}–{end_ms} ms: a move took {alone:?}, and one sent {between:?} after another {took:?}");
    }
    problems
}

/// Sent into the file's last picture, which began long before the place and has none after it: it shows, Play goes on to
/// the end, and a loop starts over from there. One file has few pictures, the other more sound than picture.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn last_picture(dir: &Path) -> Vec<String> {
    let args = ["-t", "4", "-pix_fmt", "yuv420p", "-bf", "0"];
    let few = "color=c=red:size=320x180:rate=2:d=2[r];color=c=blue:size=320x180:rate=2:d=2[b];[r][b]concat=n=2:v=1";
    let few = make_clip(dir, "last-few.mp4", few, &args).unwrap();
    let sound = "color=c=red:size=320x180:rate=30:d=1.5[r];color=c=blue:size=320x180:rate=30:d=1.5[b];\
                 [r][b]concat=n=2:v=1[out0];anullsrc=d=4[out1]";
    let sound = make_clip(dir, "last-sound.mp4", sound, &[&args[..], &["-c:a", "aac"]].concat()).unwrap();
    let open = |clip: &Path, repeat| {
        #[cfg(target_os = "linux")]
        return Player::open_here(clip, repeat).unwrap();
        // GitHub's Windows has no sound device.
        #[cfg(not(target_os = "linux"))]
        return Player::open_silent(clip, repeat).unwrap();
    };
    let secs = Duration::from_secs;
    let mut problems = vec![];
    for (file, clip) in [("two pictures a second", &few), ("more sound than picture", &sound)] {
        for start_ms in [0, 1000] {
            for repeat in [false, true] {
                for (playing, twice) in [(false, false), (false, true), (true, false)] {
                    let what = format!("{file}, from {start_ms} ms, looping {repeat}, playing {playing}, sent twice {twice}");
                    let mut player = open(clip, repeat);
                    player.pause();
                    player.set_clip(Clip { volume: 0., start_ms, end_ms: 0 });
                    run(&mut player, secs(5), |p| p.duration().is_none() || colour(p).is_none()).unwrap();
                    let length = player.duration().unwrap();
                    let to = length - 0.1;
                    if playing {
                        player.play();
                        run(&mut player, Duration::from_millis(200), |_| true).unwrap();
                    }
                    if twice {
                        player.seek(to - 0.1);
                        run(&mut player, Duration::from_millis(700), |_| true).unwrap();
                    }
                    let mut shown = (player.frames, colour(&player));
                    player.seek(to);
                    if !playing {
                        run(&mut player, Duration::from_millis(1500), |p| {
                            if p.frames != shown.0 {
                                shown = (p.frames, colour(p));
                            }
                            true
                        })
                        .unwrap();
                        // Where the sound goes on alone, macOS and Windows have none: what was up stays.
                        if clip == &few && shown.1 != Some("blue") || shown.1 == Some("green") {
                            problems.push(format!("{what}: it shows {:?}", shown.1));
                        }
                        if player.ended() || !player.paused() || (player.position() - to).abs() > 0.11 {
                            problems.push(format!("{what}: paused at {to} s, it is at {} s, ended {}", player.position(), player.ended()));
                        }
                        player.play();
                    }
                    let (started, mut at, mut back) = (Instant::now(), to, None);
                    run(&mut player, secs(3), |p| {
                        if p.position() < at - 0.5 {
                            back = back.or(Some(p.position()));
                        }
                        at = p.position();
                        !p.ended() && !(repeat && back.is_some())
                    })
                    .unwrap();
                    let done = if repeat { back.is_some_and(|at| at < 0.5) && !player.ended() } else { back.is_none() && player.ended() };
                    if !done {
                        let (ended, after) = (player.ended(), started.elapsed());
                        problems.push(format!("{what}: played on, it is at {at} s after {after:?}, ended {ended}, went back to {back:?}"));
                    }
                }
            }
        }
    }
    println!("video: sent into the last picture of a file, {} problems", problems.len());
    problems
}

/// Where the sound goes on without a picture, a paused video stays with the picture that was up, looping too, also in a
/// window that takes it anew. Play plays on from there, whenever it comes: checked where there is a sound device, without
/// which the engine ends with the picture (GitHub's).
#[cfg(target_os = "windows")]
fn sound_alone(dir: &Path) -> Vec<String> {
    let clip = "color=c=red:size=320x180:rate=30:d=1.5[r];color=c=blue:size=320x180:rate=30:d=1.5[b];\
                [r][b]concat=n=2:v=1[out0];anullsrc=d=6[out1]";
    let clip = make_clip(dir, "sound-alone.mp4", clip, &["-t", "6", "-pix_fmt", "yuv420p", "-bf", "0", "-c:a", "aac"]).unwrap();
    let (secs, ms) = (Duration::from_secs, Duration::from_millis);
    let mut player = Player::open_here(&clip, false).unwrap();
    let mut plays_on = false;
    run(&mut player, secs(12), |p| {
        plays_on |= (4. ..5.).contains(&p.position());
        !plays_on && !p.ended()
    })
    .unwrap();
    println!("video: where the sound is alone, the engine plays on: {plays_on}");
    let mut problems = vec![];
    for (start_ms, repeat) in [(0, false), (0, true), (1000, false), (1000, true)] {
        let what = format!("sound alone, from {start_ms} ms, looping {repeat}");
        let from = start_ms as f64 / 1000.;
        let (picture, alone) = (2.5 - from, 4. - from);
        let mut player = Player::open_here(&clip, repeat).unwrap();
        player.pause();
        player.set_clip(Clip { volume: 0., start_ms, end_ms: 0 });
        run(&mut player, secs(5), |p| p.duration().is_none() || colour(p).is_none()).unwrap();
        for wait in (0..600).step_by(40).filter(|_| plays_on) {
            player.pause();
            player.seek(picture);
            run(&mut player, secs(1), |p| colour(p) != Some("blue")).unwrap();
            player.seek(alone);
            run(&mut player, ms(wait), |_| true).unwrap();
            player.play();
            let (played, mut odd) = (Instant::now(), None);
            run(&mut player, ms(900), |p| {
                let at = p.position() - alone;
                let right = !p.ended() && (-0.1..played.elapsed().as_secs_f64() + 0.15).contains(&at);
                if !right && odd.is_none() {
                    odd = Some(format!("{:?} later it is at {} s, ended {}", played.elapsed(), p.position(), p.ended()));
                }
                true
            })
            .unwrap();
            let at = player.position() - alone;
            if odd.is_some() || at < 0.3 {
                problems.push(format!("{what}, Play {wait} ms after a move to {alone} s: {odd:?}, then it is {at} s on"));
            }
        }
        for _ in 0..4 {
            player.pause();
            player.seek(picture);
            run(&mut player, secs(2), |p| colour(p) != Some("blue")).unwrap();
            player.seek(alone);
            let (sent, mut odd, mut frames) = (Instant::now(), None, player.frames);
            run(&mut player, ms(1500), |p| {
                let new = (p.frames != frames).then(|| colour(p));
                frames = p.frames;
                let right = (p.position() - alone).abs() < 0.11 && new.is_none_or(|new| new == Some("blue")) && !p.ended();
                if !right && odd.is_none() {
                    odd = Some(format!("after {:?} at {} s, a new picture {new:?}, ended {}", sent.elapsed(), p.position(), p.ended()));
                }
                true
            })
            .unwrap();
            problems.extend(odd.map(|odd| format!("{what}, paused at {alone} s: {odd}")));
        }
        let window = Hidden::new();
        let picture = picture_of(&player, (clip.clone(), 0), (320., 180.), true);
        let mut chain = video::Chain::new(&player, window.0, picture.clone()).unwrap();
        let mut there = false;
        run(&mut player, secs(1), |p| {
            chain.show(p, picture.clone(), true).unwrap();
            there = chain.landed(ms(100)).unwrap();
            !there
        })
        .unwrap();
        let shown = there.then(|| shown_by(&chain.swap).2[..3].to_vec());
        if !matches!(shown.as_deref(), Some([b, _, r]) if *b > 180 && *r < 60) {
            problems.push(format!("{what}, paused at {alone} s: a window that takes it anew shows {shown:?} (blue, green, red)"));
        }
        player.play();
        let (played, mut moved) = (Instant::now(), false);
        run(&mut player, secs(4), |p| {
            moved |= p.ended() || p.position() > alone + 0.3 || repeat && p.position() < alone - 0.5;
            !moved
        })
        .unwrap();
        if !moved {
            problems.push(format!("{what}: {:?} after Play it is still at {} s", played.elapsed(), player.position()));
        }
    }
    println!("video: paused and played on where the sound is alone, {} problems", problems.len());
    problems
}

/// Opened to start at a place, as one that was closed there: its first picture is that place's, paused it stays there, and
/// played it goes on from there to its end, or round again.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn opened_elsewhere(dir: &Path) -> Vec<String> {
    let colours = "color=c=red:size=320x180:rate=30:d=1[r];color=c=lime:size=320x180:rate=30:d=1[g];\
                   color=c=blue:size=320x180:rate=30:d=1[b];[r][g][b]concat=n=3:v=1";
    let clip = make_clip(dir, "opened.mp4", colours, &["-t", "3", "-pix_fmt", "yuv420p", "-g", "300", "-sc_threshold", "0"]).unwrap();
    let mut problems = vec![];
    for (start_ms, end_ms, to) in [(0, 0, 1.3), (600, 2400, 0.7)] {
        for (repeat, paused) in [(false, true), (false, false), (true, true), (true, false)] {
            let what = format!("opened {to} s into {start_ms}–{end_ms} ms, looping {repeat}, paused {paused}");
            let mut player = Player::open_here(&clip, repeat).unwrap();
            player.pause();
            player.set_clip(Clip { volume: 0., start_ms, end_ms });
            player.start_at(to);
            if !paused {
                player.play();
            }
            let (mut seen, mut first, mut frames) = (vec![], None, 0);
            let mut look = |p: &Player| {
                if std::mem::replace(&mut frames, p.frames) != p.frames
                    && let Some(colour) = colour(p)
                {
                    first.get_or_insert(p.position());
                    if seen.last() != Some(&colour) {
                        seen.push(colour);
                    }
                }
                seen.len() < if paused { 9 } else { 3 } && !p.ended()
            };
            run(&mut player, Duration::from_secs(if paused { 2 } else { 6 }), &mut look).unwrap();
            let (at, ended) = (player.position(), player.ended());
            let right = match (paused, repeat) {
                (true, _) => seen == ["green"] && (at - to).abs() < 0.1 && player.paused() && !ended,
                (false, false) => seen == ["green", "blue"] && ended,
                (false, true) => seen == ["green", "blue", "red"] && !ended,
            };
            if !right || first.is_none_or(|at| (at - to).abs() > 0.3) {
                problems.push(format!("{what}: it showed {seen:?}, first at {first:?}, and is at {at} s, ended {ended}"));
            }
        }
    }
    println!("video: opened at a place, {} problems", problems.len());
    problems
}

/// Paused where the sound plays on without a picture, none is waited for long.
#[cfg(target_os = "macos")]
fn no_picture_there(dir: &Path) {
    let both = "testsrc=size=320x180:rate=30:d=1[out0];anullsrc=d=4[out1]";
    let clip = make_clip(dir, "sound-longer.mp4", both, &["-t", "4", "-pix_fmt", "yuv420p", "-c:a", "aac"]).unwrap();
    for (start_ms, end_ms) in [(0, 0), (200, 3800)] {
        let mut player = Player::open_here(&clip, false).unwrap();
        player.pause();
        player.set_clip(Clip { volume: 0., start_ms, end_ms });
        run(&mut player, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0).unwrap();
        player.seek(2.5);
        run(&mut player, Duration::from_millis(1500), |_| true).unwrap();
        let wait = player.next_frame_in();
        assert!(wait > Duration::from_millis(500), "{start_ms}–{end_ms} ms: paused without a picture, it looks every {wait:?}");
    }
    println!("video: paused where there is no picture, it soon looks only now and then");
}

/// The position bar: a video played once to its end goes on from where a seek sends it then, more than once; paused, a
/// seek shows the picture there and stays paused. The clip is red, green and blue, a second each; its parts start and
/// end inside a colour.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn sent_elsewhere(dir: &Path) {
    let colours = "color=c=red:size=320x180:rate=30:d=1[r];color=c=lime:size=320x180:rate=30:d=1[g];\
                   color=c=blue:size=320x180:rate=30:d=1[b];[r][g][b]concat=n=3:v=1";
    let clip = make_clip(dir, "sent.mp4", colours, &["-t", "3", "-pix_fmt", "yuv420p", "-g", "300", "-sc_threshold", "0"]).unwrap();
    let long = Duration::from_secs(10);
    // (start, end) in ms; then a place in the red, the green and the blue, in seconds from the start.
    for (start_ms, end_ms, [red, green, blue]) in [(0, 0, [0.5, 1.5, 2.5]), (600, 2400, [0.2, 0.9, 1.6])] {
        for repeat in [false, true] {
            let what = format!("{start_ms}–{end_ms} ms, looping {repeat}");
            let mut player = Player::open_here(&clip, repeat).unwrap();
            player.pause();
            player.set_clip(Clip { volume: 0., start_ms, end_ms });
            run(&mut player, long, |p| p.duration().is_none() || colour(p).is_none()).unwrap();
            let length = player.duration().unwrap();

            // Paused, back and forth. Now and then a system loses one of them, so many.
            for round in 0..8 {
                for (to, expected) in [(green, "green"), (red, "red"), (blue, "blue")] {
                    player.seek(to);
                    assert!((player.position() - to).abs() < 0.1, "{what}: sent to {to} s, it says {} s", player.position());
                    run(&mut player, long, |p| colour(p) != Some(expected)).unwrap();
                    assert_eq!(colour(&player), Some(expected), "{what}, round {round}: paused, sent to {to} s");
                    assert!(player.paused() && (player.position() - to).abs() < 0.1, "{what}: at {} s, not {to}", player.position());
                }
            }
            // Sent on before it is there, each time to two places it isn't at: the last one counts, and its picture comes
            // as soon as one alone would, also when the first one's comes in between.
            for round in 0..2 {
                for between in [0, 5, 10, 15, 20, 25, 30, 40, 60].map(Duration::from_millis) {
                    for (first, to, expected) in [(red, green, "green"), (blue, red, "red"), (green, blue, "blue")] {
                        let took = overtake(&mut player, first, between, to, expected, &format!("{what}, round {round}"));
                        let soon = Duration::from_millis(if cfg!(target_os = "macos") { 600 } else { 10_000 });
                        assert!(took < soon, "{what}: {between:?} after another place, the picture at {to} s came after {took:?}");
                    }
                }
            }
            player.seek(green);
            player.play();
            run(&mut player, long, |p| p.position() < green + 0.2).unwrap();
            assert!(!player.paused() && !player.ended() && player.position() < green + 0.6, "{what}: at {} s", player.position());

            if repeat {
                // The next pass starts at the beginning, not where this one was sent to.
                player.seek(length - 0.3);
                let (mut at, mut began) = (player.position(), None);
                run(&mut player, long, |p| {
                    began = (p.position() < at - 0.5).then(|| p.position());
                    at = p.position();
                    began.is_none()
                })
                .unwrap();
                let began = began.unwrap_or_else(|| panic!("{what}: sent near its end, it never started over"));
                assert!(began < 0.3 && !player.ended(), "{what}: the next pass began at {began} s");
                continue;
            }
            for _ in 0..3 {
                run(&mut player, long, |p| !p.ended()).unwrap();
                assert!(player.ended() && player.position() == length, "{what}: ended {}, at {} s", player.ended(), player.position());
                player.seek(green);
                assert!(player.paused() && !player.ended() && (player.position() - green).abs() < 0.1, "{what}: after its end");
                player.play();
                run(&mut player, long, |p| !p.ended() && colour(p) != Some("green")).unwrap();
                assert_eq!(colour(&player), Some("green"), "{what}: sent to {green} s after its end, at {} s", player.position());
                let started = Instant::now();
                run(&mut player, long, |p| !p.ended() && colour(p) != Some("blue")).unwrap();
                assert_eq!(colour(&player), Some("blue"), "{what}: it didn't play on after its end");
                assert!(started.elapsed() < Duration::from_secs(2), "{what}: the blue came after {:?}", started.elapsed());
            }
            run(&mut player, long, |p| !p.ended()).unwrap();
            // Waiting there: the picture of that place comes before it plays.
            player.seek(red);
            run(&mut player, long, |p| colour(p) != Some("red")).unwrap();
            assert!(player.paused() && colour(&player) == Some("red"), "{what}: {:?} after its end", colour(&player));
            player.play();
            run(&mut player, long, |p| !p.ended()).unwrap();
            player.play();
            run(&mut player, long, |p| !p.ended() && colour(p) != Some("red")).unwrap();
            assert!(!player.ended() && player.position() < 0.6, "{what}: played after its end, at {} s", player.position());
        }
        println!("video: {start_ms}–{end_ms} ms went wherever it was sent, paused, playing and after its end");
    }
}

#[cfg(target_os = "macos")]
fn run(player: &mut Player, time: Duration, mut each: impl FnMut(&Player) -> bool) -> anyhow::Result<u32> {
    let start = Instant::now();
    let mut polls = 0;
    while start.elapsed() < time {
        player.poll()?;
        polls += 1;
        if !each(player) {
            break;
        }
        // SAFETY: reads an immutable CoreFoundation constant.
        let mode = unsafe { kCFRunLoopDefaultMode };
        let wait = player.next_frame_in().min(time.saturating_sub(start.elapsed()));
        CFRunLoop::run_in_mode(mode, wait.as_secs_f64(), false);
    }
    Ok(polls)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let dir = temp_dir();
    let Some(clip) = make_clip(&dir, "clip.mp4", "testsrc=size=320x180:rate=30", &["-pix_fmt", "yuv420p"]) else { return };

    // A first frame arrives, in the only format GPUI's renderer draws.
    let mut player = Player::open(&clip, true, mtm).unwrap();
    let opened = Instant::now();
    run(&mut player, Duration::from_secs(5), |p| p.frame.is_none()).unwrap();
    let first = player.frame.clone().expect("no frame within 5 s");
    assert_eq!(CVPixelBufferGetPixelFormatType(&first), kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    println!("video: first 420f frame after {:?}", opened.elapsed());

    let (mut frames, mut longest, mut last, mut changed) = (0, Duration::ZERO, first, Instant::now());
    let polls = run(&mut player, Duration::from_millis(2500), |p| {
        let frame = p.frame.as_ref().unwrap();
        if !std::ptr::eq(&**frame, &*last) {
            frames += 1;
            longest = longest.max(changed.elapsed());
            (last, changed) = (frame.clone(), Instant::now());
        }
        true
    })
    .unwrap();
    println!("video: {frames} new frames in 2.5 s from {polls} polls, longest gap {longest:?}");
    assert!(frames >= 65, "only {frames} new frames in 2.5 s at 30 fps");
    assert!(longest < Duration::from_millis(150), "stalled {longest:?}");
    assert!(polls < frames * 3 / 2, "{polls} polls for {frames} frames: redrawing faster than the video");

    let mut once = Player::open(&clip, false, mtm).unwrap();
    run(&mut once, Duration::from_secs(5), |p| p.duration().is_none() || p.frame.is_none()).unwrap();
    let length = once.duration().expect("no length within 5 s");
    assert!((length - 1.0).abs() < 0.1, "length {length}");
    once.pause();
    let paused_at = once.position();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!((once.position() - paused_at).abs() < 0.05, "moved while paused: {paused_at} → {}", once.position());
    assert!(once.next_frame_in() >= Duration::from_millis(500), "paused, redrawn every {:?}", once.next_frame_in());
    let shown = once.frame.clone().unwrap();
    once.seek(0.5);
    let sought = Instant::now();
    while std::ptr::eq(&**once.frame.as_ref().unwrap(), &*shown) && sought.elapsed() < Duration::from_secs(2) {
        once.poll().unwrap();
        // SAFETY: reads an immutable CoreFoundation constant.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.008, false);
    }
    assert!(!std::ptr::eq(&**once.frame.as_ref().unwrap(), &*shown), "a seek while paused showed no new frame");
    assert!(once.paused() && (once.position() - 0.5).abs() < 0.05, "paused seek at {} s", once.position());
    once.play();
    let started = Instant::now();
    run(&mut once, Duration::from_millis(150), |_| true).unwrap();
    assert!(once.ended() || once.position() >= 0.5, "didn't seek: at {} s", once.position());
    run(&mut once, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(once.ended(), "a 1 s clip played once never ended");
    println!("video: played once to its end {:?} after seeking to 0.5 s", started.elapsed());
    assert!(started.elapsed() < Duration::from_millis(900), "seeking to the middle didn't skip ahead");
    assert_eq!(once.position(), length);
    assert!(once.frame.is_some(), "the last frame stays up");
    assert!(once.next_frame_in() >= Duration::from_millis(500), "ended, redrawn every {:?}", once.next_frame_in());
    once.play();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(!once.ended() && once.position() < 0.5, "replay at {}", once.position());

    let mut cued = Player::open(&clip, false, mtm).unwrap();
    cued.pause();
    let opened = Instant::now();
    run(&mut cued, Duration::from_secs(5), |p| p.frame.is_none()).unwrap();
    assert!(cued.frame.is_some(), "opened paused, no first frame within 5 s");
    assert!(opened.elapsed() < Duration::from_secs(2), "opened paused, first frame after {:?}", opened.elapsed());
    run(&mut cued, Duration::from_millis(300), |_| true).unwrap();
    assert!(cued.paused() && cued.position() < 0.05, "a cued video moved to {} s", cued.position());
    cued.play();
    run(&mut cued, Duration::from_millis(300), |_| true).unwrap();
    assert!((0.1..0.6).contains(&cued.position()), "Go played from {} s at 0.3 s", cued.position());

    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new("/nonexistent/clip.mp4")] {
        let mut player = Player::open(bad, true, mtm).unwrap();
        let failed = run(&mut player, Duration::from_secs(5), |_| true);
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| e.to_string()));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }

    let made = Instant::now();
    let still = video::poster(&clip, (160, 160)).unwrap();
    println!("video: still made in {:?}", made.elapsed());
    assert_eq!(still.dimensions(), (160, 90));
    // testsrc's first frame is colour bars, not black.
    assert!(still.pixels().filter(|p| p.0[..3].iter().any(|&c| c > 100)).count() > 160 * 90 / 2, "a dark still");
    assert!(video::poster(&garbage, (160, 90)).is_err(), "a still of a file that isn't a video");
    parts(&dir);
    sent_elsewhere(&dir);
    no_picture_there(&dir);
    long_pictures(&dir);
    let problems = [opened_elsewhere(&dir), last_picture(&dir), slow_moves(&dir)].concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    phone_video(&dir);
    on_a_layer(&clip, mtm);
    undisturbed_on_a_layer(&dir, mtm);

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}

/// As `video_plane` plays it: one played once stays at its end, where the layer keeps the last picture, until it is played
/// again.
#[cfg(target_os = "macos")]
fn on_a_layer(clip: &Path, mtm: MainThreadMarker) {
    let open = |repeat| {
        let mut player = Player::open(clip, repeat, mtm).unwrap();
        player.layered = true;
        player
    };
    let mut looped = open(true);
    let (mut loops, mut at) = (0, 0.);
    run(&mut looped, Duration::from_millis(3600), |p| {
        loops += u32::from(p.position() < at - 0.5);
        at = p.position();
        true
    })
    .unwrap();
    assert!(loops >= 2 && !looped.ended(), "{loops} loops on a layer in 3.6 s");
    let mut once = open(false);
    run(&mut once, Duration::from_secs(5), |p| !p.ended()).unwrap();
    let length = once.duration().unwrap();
    assert!(once.ended() && (once.position() - length).abs() < 0.05, "ended {}, at {} s", once.ended(), once.position());
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(once.ended() && (once.position() - length).abs() < 0.05, "left its end for {} s", once.position());
    once.play();
    run(&mut once, Duration::from_secs(5), |p| !(0.02..0.7).contains(&p.position())).unwrap();
    assert!(!once.ended() && (0.02..0.7).contains(&once.position()), "replay on a layer at {} s", once.position());
    run(&mut once, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(once.ended(), "never ended again");
    for to in [0.3, 0.6, 0.1] {
        once.seek(to);
        assert!(once.paused() && !once.ended() && (once.position() - to).abs() < 0.05, "sent to {to} s, it is at {} s", once.position());
        once.play();
        let started = Instant::now();
        run(&mut once, Duration::from_secs(5), |p| !p.ended()).unwrap();
        let (took, left) = (started.elapsed().as_secs_f64(), length - to);
        assert!(once.ended() && (left - 0.15..left + 0.5).contains(&took), "from {to} s after its end it played {took} s on a layer");
    }
}

/// The windows share a player, so what one of them asks for must not move the picture in the others. Only the file's first
/// frame is a key frame: a player left to find one goes back to 0.
#[cfg(target_os = "macos")]
fn undisturbed_on_a_layer(dir: &Path, mtm: MainThreadMarker) {
    let clip = make_clip(dir, "one-key-frame.mp4", "testsrc=size=320x180:rate=30", &["-t", "3", "-pix_fmt", "yuv420p", "-g", "300"]).unwrap();
    let layer = |player: &Player| -> Retained<AnyObject> {
        // SAFETY: a new layer of the player, on the main thread.
        unsafe { msg_send![objc2::class!(AVPlayerLayer), playerLayerWithPlayer: &*player.player] }
    };
    // The picture's, not `position`, which is the length after the end.
    let now = |player: &Player| {
        // SAFETY: a plain getter, on the main thread.
        let time = unsafe { player.player.currentTime() };
        time.value as f64 / f64::from(time.timescale)
    };
    let open = |repeat| {
        let mut player = Player::open(&clip, repeat, mtm).unwrap();
        player.layered = true;
        let shown = layer(&player);
        run(&mut player, Duration::from_secs(5), |p| p.position() < 0.8).unwrap();
        (player, shown)
    };

    // An output opened, a window drawn frame by frame (covered, the theme editor).
    let (mut playing, _shown) = open(false);
    let _second = layer(&playing);
    let (mut at, mut seen) = (now(&playing), Instant::now());
    run(&mut playing, Duration::from_millis(1200), |p| {
        let (moved, passed) = (now(p) - at, seen.elapsed().as_secs_f64());
        assert!((moved - passed).abs() < 0.1, "{moved:.3} s of the video in {passed:.3} s, from {at:.3} s");
        (at, seen) = (now(p), Instant::now());
        true
    })
    .unwrap();

    // An output opened after the end.
    run(&mut playing, Duration::from_secs(5), |p| !p.ended()).unwrap();
    let _third = layer(&playing);
    run(&mut playing, Duration::from_millis(500), |_| true).unwrap();
    assert!(playing.ended() && now(&playing) > 2.9, "a window opened after the end sent it back to {:.3} s", now(&playing));

    // Sound longer than the picture, as many files have: there is no picture at the end, so it waits at the last one, green
    // for a tenth of a second. Looked at as seldom as a window does.
    let colours = "color=c=red:size=320x180:rate=30:d=1.9[r];color=c=lime:size=320x180:rate=30:d=0.1[g];\
                   [r][g]concat=n=2:v=1[out0];sine=frequency=440:duration=2.6[out1]";
    let sound = ["-t", "2.6", "-pix_fmt", "yuv420p", "-g", "300", "-af", "volume=0.1", "-c:a", "aac"];
    let longer = make_clip(dir, "longer-sound.mp4", colours, &sound).unwrap();
    let mut player = Player::open(&longer, false, mtm).unwrap();
    player.layered = true;
    let _shown = layer(&player);
    let asked = Instant::now();
    while !player.ended() && asked.elapsed() < Duration::from_secs(8) {
        player.poll().unwrap();
        let wait = if player.position() > 0. { 0.7 } else { 0.01 };
        // SAFETY: reads an immutable CoreFoundation constant.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, wait, false);
    }
    let _second = layer(&player);
    run(&mut player, Duration::from_millis(500), |_| true).unwrap();
    let (at, length) = (now(&player), player.duration().unwrap());
    assert!(length > 2.4 && player.ended() && player.position() == length, "ended {}, at {} s", player.ended(), player.position());
    assert!((1.9..2.0).contains(&at) && colour(&player) == Some("green"), "waits at {at:.3} s on {:?}", colour(&player));

    // *Play again at the end* turned off: in a window, told to stop before another copy, one goes back to 0 at its end.
    let (mut looped, _shown) = open(true);
    looped.repeat = false;
    run(&mut looped, Duration::from_secs(9), |p| {
        // SAFETY: plain getters, on the main thread. 1 is AVPlayerActionAtItemEndPause.
        let (queued, action): (usize, isize) = unsafe { (p.player.items().len(), msg_send![&*p.player, actionAtItemEnd]) };
        assert!(queued < 2 || action != 1, "stops with {queued} queued");
        !p.ended()
    })
    .unwrap();
    assert!(looped.ended() && now(&looped) > 2.9, "a loop turned off: ended {}, at {:.3} s", looped.ended(), now(&looped));
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn stills(dir: &Path, clip: &Path, garbage: &Path) {
    let made = Instant::now();
    let still = video::poster(clip, (160, 160)).unwrap();
    println!("video: still made in {:?}", made.elapsed());
    assert_eq!(still.dimensions(), (160, 90));
    // testsrc's first frame is colour bars, not black.
    assert!(still.pixels().filter(|p| p.0[..3].iter().any(|&c| c > 100)).count() > 160 * 90 / 2, "a dark still");
    assert!(still.pixels().all(|p| p.0[3] == 255), "a see-through still");
    assert_eq!(video::poster(clip, (960, 540)).unwrap().dimensions(), (320, 180), "a still bigger than the video");
    let red = make_clip(dir, "red.mp4", "color=c=red:size=320x180:rate=30", &["-pix_fmt", "yuv420p"]).unwrap();
    let [r, g, b, _] = video::poster(&red, (32, 18)).unwrap().get_pixel(16, 9).0;
    assert!(r > 200 && g < 60 && b < 60, "a red frame's still is {r},{g},{b}");
    let bad = video::poster(garbage, (160, 90));
    println!("video: a still of {} fails: {:?}", garbage.display(), bad.as_ref().map_err(|e| format!("{e:#}")));
    assert!(bad.is_err(), "a still of a file that isn't a video");
}

/// About each frame of a 120 Hz display, handling the thread's window messages as GPUI's main loop would.
#[cfg(target_os = "windows")]
fn run(player: &mut Player, time: Duration, mut each: impl FnMut(&Player) -> bool) -> anyhow::Result<()> {
    let start = Instant::now();
    while start.elapsed() < time {
        player.poll()?;
        if !each(player) {
            break;
        }
        pump();
    }
    Ok(())
}

/// Waits 8 ms or for a message, and handles what came.
#[cfg(target_os = "windows")]
fn pump() {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT};
    let mut msg = MSG::default();
    // SAFETY: plain Win32 calls on this thread's own message queue.
    unsafe {
        MsgWaitForMultipleObjects(None, false, 8, QS_ALLINPUT);
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(target_os = "windows")]
fn copy(player: &Player, size: (u32, u32)) -> anyhow::Result<Vec<u8>> {
    video::Target::new(player, size)?.read(player)
}

/// An output's video goes on a swap chain of its window (`video::Chain`): here of one that is never shown, and what
/// each picture put there looks like is read back.
#[cfg(target_os = "windows")]
fn under_a_window(dir: &Path) {
    use video::Chain;
    let halves = |size: &str, more: &str| format!("color=c=red:size={size}:rate=30[l];color=c=blue:size={size}:rate=30[r];[l][r]hstack{more}");
    let yuv = ["-pix_fmt", "yuv420p"];
    let wide = make_clip(dir, "halves.mp4", &halves("160x180", ""), &yuv).unwrap();
    // 160×180 pixels, each twice as wide as high: shown, it is 320×180.
    let narrow = make_clip(dir, "narrow.mp4", &halves("80x180", ",setsar=2"), &yuv).unwrap();
    let phone = as_filmed_upright(&wide);
    let window = Hidden::new();
    // The colours at the left, the middle's left and right, and the right, a quarter of the way down; then lower down.
    let cases = [
        (&wide, (640., 360.), true, ["red", "red", "blue", "blue", "red", "red", "blue", "blue"]),
        (&wide, (640., 180.), false, ["black", "red", "blue", "black", "black", "red", "blue", "black"]),
        (&wide, (640., 180.), true, ["red", "red", "blue", "blue", "red", "red", "blue", "blue"]),
        (&phone, (640., 360.), false, ["black", "red", "red", "black", "black", "blue", "blue", "black"]),
        (&phone, (640., 360.), true, ["red", "red", "red", "red", "blue", "blue", "blue", "blue"]),
        (&narrow, (640., 360.), false, ["red", "red", "blue", "blue", "red", "red", "blue", "blue"]),
    ];
    let mut chain: Option<Chain> = None;
    for (n, (path, client, cover, colours)) in cases.into_iter().enumerate() {
        let mut player = Player::open_silent(path, true).unwrap();
        run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
        let picture = picture_of(&player, (path.to_path_buf(), n as u64), client, cover);
        // The window takes a second one only once the first is destroyed.
        if n == 3 {
            chain = None;
        }
        let chain = match &mut chain {
            Some(chain) => chain,
            None => chain.insert(Chain::new(&player, window.0, picture.clone()).unwrap()),
        };
        chain.show(&player, picture, true).unwrap();
        assert!(chain.landed(Duration::from_secs(5)).unwrap(), "the GPU never drew {}", path.display());
        let (width, height, pixels) = shown_by(&chain.swap);
        let colour = |x: f32, y: f32| {
            let at = ((height as f32 * y) as usize * width + (width as f32 * x) as usize) * 4;
            match pixels[at..at + 3] {
                [b, _, r] if r > 180 && b < 60 => "red",
                [b, _, r] if b > 180 && r < 60 => "blue",
                [b, g, r] if r.max(g).max(b) < 20 => "black",
                _ => "something else",
            }
        };
        let seen: Vec<&str> = [0.2, 0.8].iter().flat_map(|&y| [0.02, 0.45, 0.55, 0.98].map(|x| colour(x, y))).collect();
        println!("video: under a window of {client:?}, {} is {width}×{height}: {seen:?}", path.file_name().unwrap().display());
        assert_eq!(seen, colours, "{} in {client:?}, cover {cover}", path.display());
    }
    drop(chain);

    // Windows that close while the video plays on, their swap chain dropped before them or after.
    let mut player = Player::open_silent(&wide, true).unwrap();
    run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
    let picture = picture_of(&player, (wide, 0), (640., 360.), true);
    for n in 0..8 {
        let window = Hidden::new();
        let mut chain = Chain::new(&player, window.0, picture.clone()).unwrap();
        let from = player.frames;
        run(&mut player, Duration::from_secs(5), |p| {
            chain.show(p, picture.clone(), false).unwrap();
            chain.landed(Duration::ZERO).unwrap();
            p.frames < from + 3
        })
        .unwrap();
        if n % 2 == 0 {
            drop((chain, window));
        } else {
            drop((window, chain));
        }
    }
    let from = player.frames;
    run(&mut player, Duration::from_secs(5), |p| p.frames < from + 3).unwrap();
    assert!(player.frames >= from + 3, "the video stopped with the windows");
    println!("video: played on under 8 windows that closed");
}

#[cfg(target_os = "windows")]
fn picture_of(player: &Player, key: (PathBuf, u64), client: (f32, f32), cover: bool) -> video::Picture {
    video::Picture::new(key, player.shape().unwrap().unwrap(), client, cover)
}

/// The engine adds bars wherever the shapes differ, even by part of a pixel.
#[cfg(target_os = "windows")]
fn filled_to_the_edges(dir: &Path) {
    use video::Chain;
    let red = |name, more: &str| make_clip(dir, name, &format!("color=c=red:rate=30:size={more}"), &["-pix_fmt", "yuv420p"]).unwrap();
    let old = red("old.mp4", "854x480");
    // The second and third have pixels wider than high, as DVDs do.
    let dvd = [red("dvd.mp4", "720x576,setsar=64/45"), red("dv.mp4", "720x480,setsar=8/9")];
    let clips = [red("full.mp4", "1920x1080"), red("hd.mp4", "1280x720"), red("tall.mp4", "480x854"), as_filmed_upright(&old), old];
    let screens = [(1280, 720), (1366, 768), (1600, 900), (1920, 1080), (1024, 768), (1280, 1024), (1720, 1440), (853, 481), (500, 901)];
    let odd = (320..1920).step_by(41).enumerate().map(|(n, width)| (width, 200 + n * 137 % 900));
    let windows: Vec<(usize, usize)> = screens.into_iter().chain(odd).collect();
    let clips: Vec<PathBuf> = dvd.into_iter().chain(clips).collect();
    let (window, mut lines) = (Hidden::new(), vec![]);
    for clip in &clips {
        let mut player = Player::open_silent(clip, true).unwrap();
        run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
        let mut chain: Option<Chain> = None;
        for &client in &windows {
            let picture = picture_of(&player, (clip.clone(), 0), (client.0 as f32, client.1 as f32), true);
            let chain = match &mut chain {
                Some(chain) => chain,
                None => chain.insert(Chain::new(&player, window.0, picture.clone()).unwrap()),
            };
            chain.show(&player, picture, true).unwrap();
            assert!(chain.landed(Duration::from_secs(5)).unwrap(), "the GPU never drew {}", clip.display());
            let (width, height, pixels) = shown_by(&chain.swap);
            let dark = |x: usize, y: usize| pixels[(y * width + x) * 4 + 2] < 180;
            let count = |far: usize, dark: &dyn Fn(usize) -> bool| (0..far).take_while(|&n| dark(n)).count();
            let (x, y) = (width / 2, height / 2);
            let edges = [
                count(width, &|n| dark(n, y)),
                count(width, &|n| dark(width - 1 - n, y)),
                count(height, &|n| dark(x, n)),
                count(height, &|n| dark(x, height - 1 - n)),
            ];
            if edges != [0; 4] {
                lines.push(format!("{} in {client:?}: {edges:?} of {width}×{height}", clip.file_name().unwrap().display()));
            }
        }
    }
    println!("video: {} of {} filled windows have a dark edge (left, right, top, bottom)", lines.len(), clips.len() * windows.len());
    assert!(lines.is_empty(), "{lines:#?}");
}

/// A decoder that opens asks the driver what it can decode, on a thread of its own, while the main thread copies and
/// presents. All of it is on one device, where Intel's driver stopped both for good if it had put off work for a thread
/// of its own.
#[cfg(target_os = "windows")]
fn drawing_while_decoders_open(dir: &Path) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use video::{Chain, Picture};
    use windows::Win32::Graphics::Direct3D11::{D3D11_DECODER_PROFILE_H264_VLD_NOFGT, ID3D11Device, ID3D11VideoDevice1};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL;
    use windows::core::Interface as _;
    const LONG: Duration = Duration::from_secs(2);
    let clip = make_clip(dir, "decoders.mp4", "testsrc=size=320x180:rate=30", &["-pix_fmt", "yuv420p"]).unwrap();
    let window = Hidden::new();
    let mut player = Player::open_silent(&clip, true).unwrap();
    run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
    // Each is another video to the swap chain, so it is drawn though the player has no new frame.
    let picture = |n| Picture::new((clip.clone(), n), (320., 180.), (640., 360.), true);
    let mut chain = Chain::new(&player, window.0, picture(0)).unwrap();
    // SAFETY: plain Direct3D call.
    let device: ID3D11Device = unsafe { chain.swap.GetDevice() }.unwrap();
    let Ok(decoders) = device.cast::<ID3D11VideoDevice1>() else {
        return println!("video: this GPU has no decoder to open");
    };
    let began = Instant::now();
    let asking = std::thread::spawn(move || {
        let (mut asked, rate) = (0, DXGI_RATIONAL { Numerator: 30, Denominator: 1 });
        while began.elapsed() < LONG {
            // SAFETY: valid arguments; a device may be used on any thread. The answer doesn't matter here.
            _ = unsafe { decoders.GetVideoDecoderCaps(&D3D11_DECODER_PROFILE_H264_VLD_NOFGT, 1280, 720, &rate, 0, None) };
            asked += 1;
        }
        asked
    });
    let drawn = Arc::new(AtomicU32::new(0));
    std::thread::spawn({
        let drawn = drawn.clone();
        move || {
            // Stuck in the driver, neither of the other two can end the test.
            std::thread::sleep(LONG * 5);
            if drawn.load(Relaxed) != u32::MAX {
                eprintln!("video: froze after {} pictures, while a decoder opened", drawn.load(Relaxed));
                std::process::exit(1);
            }
        }
    });
    while began.elapsed() < LONG {
        copy(&player, (320, 180)).unwrap();
        chain.show(&player, picture(u64::from(drawn.load(Relaxed)) + 1), false).unwrap();
        drawn.fetch_add(1, Relaxed);
    }
    let (asked, pictures) = (asking.join().unwrap(), drawn.swap(u32::MAX, Relaxed));
    println!("video: {pictures} pictures copied and presented while decoders were asked for {asked} times");
}

/// A window on this thread that is never shown.
#[cfg(target_os = "windows")]
struct Hidden(windows::Win32::Foundation::HWND);

#[cfg(target_os = "windows")]
impl Hidden {
    fn new() -> Self {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
        let class = windows::core::w!("STATIC");
        // SAFETY: a window of a system class, on this thread, destroyed below.
        Hidden(unsafe { CreateWindowExW(Default::default(), class, None, WS_POPUP, 0, 0, 640, 360, None, None, None, None) }.unwrap())
    }
}

#[cfg(target_os = "windows")]
impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: made above, on this thread.
        unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) }.unwrap();
    }
}

/// The picture last presented: its width, height and pixels, BGRA.
#[cfg(target_os = "windows")]
fn shown_by(swap: &windows::Win32::Graphics::Dxgi::IDXGISwapChain1) -> (usize, usize, Vec<u8>) {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device,
        ID3D11Texture2D,
    };
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: plain Direct3D calls with valid arguments; the mapping is read within its rows, then unmapped.
    unsafe {
        let device: ID3D11Device = swap.GetDevice().unwrap();
        let context = device.GetImmediateContext().unwrap();
        // Presented, the buffer drawn last is the one after the next to draw into.
        let shown: ID3D11Texture2D = swap.GetBuffer(1).unwrap();
        shown.GetDesc(&mut desc);
        (desc.Usage, desc.BindFlags, desc.MiscFlags) = (D3D11_USAGE_STAGING, 0, 0);
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut copy = None;
        device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
        let copy = copy.unwrap();
        context.CopyResource(&copy, &shown);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
        let (width, height, pitch) = (desc.Width as usize, desc.Height as usize, mapped.RowPitch as usize);
        let rows = (0..height).flat_map(|y| std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * pitch), width * 4));
        let pixels = rows.copied().collect();
        context.Unmap(&copy, 0);
        (width, height, pixels)
    }
}

#[cfg(target_os = "windows")]
fn main() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    // GPUI's main thread is a single-threaded apartment (OleInitialize); so is this one.
    // SAFETY: once, on this thread, which keeps COM until the process ends.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().expect("COM didn't start");
    // Windows Server and N editions may have no Media Foundation, a VM no video-capable Direct3D.
    if let Err(e) = video::mf().and_then(|_| video::gpu()) {
        println!("video: skipped, Media Foundation can't play video here: {e:#}");
        return;
    }
    let dir = temp_dir();
    let Some(clip) = make_clip(&dir, "clip.mp4", "testsrc=size=320x180:rate=30", &["-pix_fmt", "yuv420p"]) else { return };

    let mut player = Player::open_here(&clip, true).unwrap();
    let opened = Instant::now();
    // The first video of a Windows session loads the decoder and Direct3D: over 5 s on a slow CI machine.
    run(&mut player, Duration::from_secs(30), |p| p.frames == 0).unwrap();
    assert!(player.frames > 0, "no frame within 30 s");
    println!("video: first frame after {:?}", opened.elapsed());
    for size in [(320, 180), (160, 90)] {
        let pixels = copy(&player, size).unwrap();
        assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
        let pixels = pixels.as_chunks::<4>().0;
        assert!(pixels.iter().all(|px| px[3] == 255), "a see-through pixel at {size:?}");
        assert!(pixels.iter().any(|px| px[..3] != [0, 0, 0]), "a black frame at {size:?}");
    }

    let (first, mut longest, mut last, mut changed) = (player.frames, Duration::ZERO, player.frames, Instant::now());
    run(&mut player, Duration::from_millis(2500), |p| {
        if p.frames != last {
            longest = longest.max(changed.elapsed());
            (last, changed) = (p.frames, Instant::now());
        }
        true
    })
    .unwrap();
    let frames = player.frames - first;
    println!("video: {frames} new frames in 2.5 s, longest gap {longest:?}");
    assert!(frames >= 60, "only {frames} new frames in 2.5 s at 30 fps");
    assert!(longest < Duration::from_millis(250), "stalled {longest:?}");
    drop(player);

    let mut once = Player::open_here(&clip, false).unwrap();
    run(&mut once, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0).unwrap();
    let length = once.duration().expect("no length within 5 s");
    assert!((length - 1.0).abs() < 0.1, "length {length}");
    once.pause();
    let paused_at = once.position();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!((once.position() - paused_at).abs() < 0.05, "moved while paused: {paused_at} → {}", once.position());
    once.seek(0.5);
    once.play();
    let started = Instant::now();
    run(&mut once, Duration::from_millis(150), |_| true).unwrap();
    assert!(once.ended() || once.position() >= 0.5, "didn't seek: at {} s", once.position());
    run(&mut once, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(once.ended(), "a 1 s clip played once never ended");
    println!("video: played once to its end {:?} after seeking to 0.5 s", started.elapsed());
    assert!(started.elapsed() < Duration::from_millis(900), "seeking to the middle didn't skip ahead");
    assert_eq!(once.position(), length);
    copy(&once, (320, 180)).expect("the last frame stays up");
    once.play();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(!once.ended() && once.position() < 0.5, "replay at {}", once.position());
    drop(once);

    // Only this clip's first frame is white, so the picture says which frame it is. The position can't: Media
    // Foundation ignores an MP4's edit list, so a file with B-frames (as here) starts a few frames after 0, at its
    // first frame's raw time.
    let white_first = "color=c=black:size=320x180:rate=30,format=gray,geq=lum='if(eq(N,0),255,60)'";
    let white_first = make_clip(&dir, "white-first.mp4", white_first, &["-bf", "2", "-pix_fmt", "yuv420p"]).unwrap();
    let on_first = |p: &Player| copy(p, (320, 180)).unwrap().as_chunks::<4>().0.iter().all(|px| px[..3].iter().all(|&c| c > 200));
    let mut cued = Player::open_here(&white_first, false).unwrap();
    cued.pause();
    let opened = Instant::now();
    run(&mut cued, Duration::from_secs(5), |p| p.frames == 0).unwrap();
    assert!(cued.frames > 0, "opened paused, no first frame within 5 s");
    assert!(opened.elapsed() < Duration::from_secs(2), "opened paused, first frame after {:?}", opened.elapsed());
    assert!(on_first(&cued), "a cued video doesn't show its first frame");
    run(&mut cued, Duration::from_millis(300), |_| true).unwrap();
    let cued_at = cued.position();
    println!("video: cued on its first frame, at {cued_at} s");
    assert!(cued_at < 0.15, "a cued video waits at {cued_at} s");
    run(&mut cued, Duration::from_millis(300), |_| true).unwrap();
    assert!(cued.paused() && cued.position() == cued_at, "a cued video moved: {cued_at} → {} s", cued.position());
    assert!(on_first(&cued), "a cued video left its first frame, at {} s", cued.position());
    cued.play();
    run(&mut cued, Duration::from_millis(300), |_| true).unwrap();
    let played = cued.position() - cued_at;
    assert!((0.1..0.5).contains(&played), "Go played {played} s in 0.3 s");
    assert!(!on_first(&cued), "Go left the first frame up");
    drop(cued);
    parts(&dir);
    sent_elsewhere(&dir);
    long_pictures(&dir);
    let problems = [opened_elsewhere(&dir), last_picture(&dir), slow_moves(&dir), sound_alone(&dir)].concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    phone_video(&dir);
    under_a_window(&dir);
    filled_to_the_edges(&dir);
    drawing_while_decoders_open(&dir);

    let ms = video::length_ms(&clip).unwrap();
    assert!((900..=1100).contains(&ms), "length {ms} ms");
    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new(r"C:\nonexistent\clip.mp4")] {
        assert!(video::length_ms(bad).is_err(), "{} has a length", bad.display());
        // The first broken file of a Windows session took 0.7 s on an idle CI machine, 12 s on a very busy one.
        let failed = Player::open_here(bad, true).and_then(|mut p| run(&mut p, Duration::from_secs(30), |_| true));
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| format!("{e:#}")));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }
    stills(&dir, &clip, &garbage);

    // Playing needs a sound device, which CI runners lack: there the engine fails the first file and only its length is
    // checked. Whoever runs this hears the tones, so they are short and quiet.
    let quiet = ["-af", "volume=0.1", "-c:a", "aac"];
    if let Some(tone) = make_clip(&dir, "tone.m4a", "sine=frequency=440", &quiet) {
        let ms = video::length_ms(&tone).unwrap();
        assert!((900..=1100).contains(&ms), "tone length {ms} ms");
        assert!(video::poster(&tone, (160, 90)).is_err(), "a still of a file without video");
        match play_to_end(&tone) {
            Ok((audio, took)) => {
                println!("video: audio played to its end {took:?} after it loaded");
                sound_checks(audio, &tone, &dir, &quiet);
            }
            Err(e) => println!("video: audio not played here (no sound device?): {e:#}"),
        }
    }

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}

/// Timed from when it had loaded: loading includes opening the sound device, 0.5 to 2 s on a real PC, longer while it
/// is busy. Errors where the engine can't play it (no sound device).
#[cfg(any(target_os = "windows", target_os = "linux"))]
fn play_to_end(path: &Path) -> anyhow::Result<(Player, Duration)> {
    let mut audio = Player::open_here(path, false)?;
    audio.set_muted(false);
    run(&mut audio, Duration::from_secs(5), |p| p.duration().is_none())?;
    assert!(audio.duration().is_some(), "an audio file didn't load within 5 s");
    let loaded = Instant::now();
    run(&mut audio, Duration::from_secs(3), |p| !p.ended())?;
    assert!(audio.ended(), "a 1 s audio file never ended");
    Ok((audio, loaded.elapsed()))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn sound_checks(mut audio: Player, tone: &Path, dir: &Path, quiet: &[&str]) {
    let length = audio.duration().unwrap();
    assert!((length - 1.0).abs() < 0.1, "tone length {length}");
    assert_eq!(audio.position(), length);
    audio.play();
    run(&mut audio, Duration::from_millis(300), |_| true).unwrap();
    let at = audio.position();
    assert!(!audio.ended() && at > 0.0 && at < 0.6, "audio replay at {at}");
    audio.pause();
    let paused_at = audio.position();
    run(&mut audio, Duration::from_millis(300), |_| true).unwrap();
    assert!((audio.position() - paused_at).abs() < 0.05, "audio moved while paused: {paused_at} → {}", audio.position());
    // After its end it waits where it is sent, for `play`.
    audio.play();
    run(&mut audio, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(audio.ended(), "audio played on never ended");
    audio.seek(0.3);
    run(&mut audio, Duration::from_millis(300), |_| true).unwrap();
    let at = audio.position();
    assert!(audio.paused() && !audio.ended() && (at - 0.3).abs() < 0.05, "audio sent to 0.3 s after its end: at {at} s");
    audio.play();
    let started = Instant::now();
    run(&mut audio, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(audio.ended() && started.elapsed() > Duration::from_millis(400), "audio played on from 0.3 s for {:?}", started.elapsed());
    audio.play();
    audio.pause();
    audio.seek(0.8);
    audio.play();
    let started = Instant::now();
    run(&mut audio, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(audio.ended(), "audio sought to 0.8 s never ended");
    println!("video: audio paused, sought to 0.8 s and ended {:?} after playing on", started.elapsed());
    assert!(started.elapsed() < Duration::from_millis(700), "seeking audio didn't skip ahead");
    assert_eq!(audio.position(), length);
    drop(audio);

    let both = "testsrc=size=320x180:rate=30[out0];sine=frequency=440[out1]";
    let clip = make_clip(dir, "sound.mp4", both, &[&["-pix_fmt", "yuv420p"], quiet].concat()).expect("no video with sound");
    let mut video = Player::open_here(&clip, false).unwrap();
    video.set_muted(false);
    run(&mut video, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0).unwrap();
    assert!(video.frames > 0, "no frame of a video with sound within 5 s");
    run(&mut video, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(video.ended(), "a 1 s video with sound played once never ended");
    assert_eq!(Some(video.position()), video.duration());
    copy(&video, (320, 180)).expect("the last frame of a video with sound stays up");
    println!("video: a video with sound played to its end, {} frames", video.frames);
    drop(video);

    let mut background = Player::open_here(tone, true).unwrap();
    background.set_muted(false);
    run(&mut background, Duration::from_secs(5), |p| p.duration().is_none()).unwrap();
    let (mut loops, mut last) = (0, 0.0);
    run(&mut background, Duration::from_millis(2200), |p| {
        let at = p.position();
        loops += u32::from(at < last - 0.5);
        last = at;
        true
    })
    .unwrap();
    assert!(loops >= 1 && !background.ended(), "looping audio: {loops} loops, ended {}", background.ended());
    // Dropped while it plays, as when the operator stops it or the app quits. The test then exits: with
    // code 0, not the 2170 of a Direct3D device released during process exit.
    let dropping = Instant::now();
    drop(background);
    let took = dropping.elapsed();
    println!("video: looping audio started over {loops} times in 2.2 s; dropped while playing in {took:?}");
    assert!(took < Duration::from_millis(500), "dropping a playing player took {took:?}");
}

#[cfg(target_os = "linux")]
fn run(player: &mut Player, time: Duration, mut each: impl FnMut(&Player) -> bool) -> anyhow::Result<()> {
    let start = Instant::now();
    while start.elapsed() < time {
        player.poll()?;
        if !each(player) {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copy(player: &Player, size: (u32, u32)) -> anyhow::Result<Vec<u8>> {
    player.copy(size)
}

#[cfg(target_os = "linux")]
fn main() {
    // A run of this binary as a system with fewer GStreamer plugins (see `fewer_plugins`).
    if let Some(case) = std::env::args().nth(1).and_then(|a| a.strip_prefix("--fewer-plugins=").map(str::to_string)) {
        return fewer_plugins_child(&case);
    }
    if let Err(e) = video::gst() {
        println!("video: skipped, GStreamer can't play video here: {e:#}");
        return;
    }
    let dir = temp_dir();
    let Some(clip) = make_clip(&dir, "clip.mp4", "testsrc=size=320x180:rate=30", &["-pix_fmt", "yuv420p"]) else { return };

    let mut player = Player::open_here(&clip, true).unwrap();
    let opened = Instant::now();
    run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
    assert!(player.frames > 0, "no frame within 5 s");
    println!("video: first frame after {:?}", opened.elapsed());
    for size in [(320, 180), (160, 90), (64, 36)] {
        let pixels = copy(&player, size).unwrap();
        assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
        let pixels = pixels.as_chunks::<4>().0;
        assert!(pixels.iter().all(|px| px[3] == 255), "a see-through pixel at {size:?}");
        assert!(pixels.iter().any(|px| px[..3] != [0, 0, 0]), "a black frame at {size:?}");
    }

    let (first, mut longest, mut last, mut changed) = (player.frames, Duration::ZERO, player.frames, Instant::now());
    run(&mut player, Duration::from_millis(2500), |p| {
        if p.frames != last {
            longest = longest.max(changed.elapsed());
            (last, changed) = (p.frames, Instant::now());
        }
        true
    })
    .unwrap();
    let frames = player.frames - first;
    println!("video: {frames} new frames in 2.5 s, longest gap {longest:?}");
    assert!(frames >= 60, "only {frames} new frames in 2.5 s at 30 fps");
    assert!(longest < Duration::from_millis(150), "stalled {longest:?}");
    drop(player);

    let mut once = Player::open_here(&clip, false).unwrap();
    run(&mut once, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0).unwrap();
    let length = once.duration().expect("no length within 5 s");
    assert!((length - 1.0).abs() < 0.1, "length {length}");
    once.pause();
    let paused_at = once.position();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!((once.position() - paused_at).abs() < 0.05, "moved while paused: {paused_at} → {}", once.position());
    let shown = once.frames;
    once.seek(0.5);
    run(&mut once, Duration::from_secs(2), |p| p.frames == shown).unwrap();
    assert!(once.frames > shown, "a seek while paused showed no new frame");
    assert!(once.paused() && (once.position() - 0.5).abs() < 0.05, "paused seek at {} s", once.position());
    once.play();
    let started = Instant::now();
    run(&mut once, Duration::from_millis(150), |_| true).unwrap();
    assert!(once.ended() || once.position() >= 0.5, "didn't seek: at {} s", once.position());
    run(&mut once, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(once.ended(), "a 1 s clip played once never ended");
    println!("video: played once to its end {:?} after seeking to 0.5 s", started.elapsed());
    assert!(started.elapsed() < Duration::from_millis(900), "seeking to the middle didn't skip ahead");
    assert_eq!(once.position(), length);
    copy(&once, (320, 180)).expect("the last frame stays up");
    once.seek(0.3);
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(once.paused() && !once.ended(), "a seek after the end: paused {}, ended {}", once.paused(), once.ended());
    assert!((once.position() - 0.3).abs() < 0.05, "a seek after the end played on, to {} s", once.position());
    once.play();
    run(&mut once, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(once.ended(), "played on after a seek from the end, it never ended again");
    println!("video: a seek after the end waited paused at 0.3 s, then played to the end again");
    once.play();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(!once.ended() && once.position() < 0.5, "replay at {}", once.position());
    drop(once);

    let ms = video::length_ms(&clip).unwrap();
    assert!((900..=1100).contains(&ms), "length {ms} ms");
    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new("/nonexistent/clip.mp4")] {
        let length = video::length_ms(bad);
        println!("video: the length of {} fails: {:?}", bad.display(), length.as_ref().map_err(|e| format!("{e:#}")));
        assert!(length.is_err(), "{} has a length", bad.display());
        let failed = Player::open_here(bad, true).and_then(|mut p| run(&mut p, Duration::from_secs(5), |_| true));
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| format!("{e:#}")));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }
    stills(&dir, &clip, &garbage);
    parts(&dir);
    sent_elsewhere(&dir);
    long_pictures(&dir);
    let problems = [opened_elsewhere(&dir), last_picture(&dir), slow_moves(&dir)].concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    phone_video(&dir);
    loop_transport_stream(&dir);
    no_network(&dir);
    fewer_plugins(&dir, &clip);

    // Without a sound device GStreamer plays into a silent sink, timed like a real one, so these run on CI too.
    // Whoever runs this hears the tones, so they are short and quiet.
    let quiet = ["-af", "volume=0.1", "-c:a", "aac"];
    if let Some(tone) = make_clip(&dir, "tone.m4a", "sine=frequency=440", &quiet) {
        let ms = video::length_ms(&tone).unwrap();
        assert!((900..=1100).contains(&ms), "tone length {ms} ms");
        assert!(video::poster(&tone, (160, 90)).is_err(), "a still of a file without video");
        match play_to_end(&tone) {
            Ok((audio, took)) => {
                println!("video: audio played to its end {took:?} after it loaded");
                sound_checks(audio, &tone, &dir, &quiet);
            }
            Err(e) => println!("video: audio not played here (no sound device?): {e:#}"),
        }
    }
    loop_with_sound(&dir, &quiet);

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}

/// Playbin's gapless switch deadlocked on exactly this: a media-bin video with sound, played again at its end.
#[cfg(target_os = "linux")]
fn loop_with_sound(dir: &Path, quiet: &[&str]) {
    let both = "testsrc=size=320x180:rate=30[out0];sine=frequency=440[out1]";
    let Some(clip) = make_clip(dir, "loop-sound.mp4", both, &[&["-pix_fmt", "yuv420p"], quiet].concat()) else { return };
    let mut video = Player::open_here(&clip, true).unwrap();
    video.set_muted(false);
    run(&mut video, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0).unwrap();
    let (first, mut loops, mut at, mut longest, mut last, mut changed) =
        (video.frames, 0, video.position(), Duration::ZERO, video.frames, Instant::now());
    run(&mut video, Duration::from_millis(3300), |p| {
        loops += u32::from(p.position() < at - 0.5);
        at = p.position();
        if p.frames != last {
            longest = longest.max(changed.elapsed());
            (last, changed) = (p.frames, Instant::now());
        }
        true
    })
    .unwrap();
    let frames = video.frames - first;
    println!("video: a looping video with sound started over {loops} times, {frames} new frames in 3.3 s, longest gap {longest:?}");
    assert!(loops >= 2 && !video.ended(), "looping video with sound: {loops} loops, ended {}", video.ended());
    assert!(frames >= 80 && longest < Duration::from_millis(150), "{frames} frames, stalled {longest:?}");
    video.repeat = false;
    run(&mut video, Duration::from_secs(3), |p| !p.ended()).unwrap();
    assert!(video.ended(), "a looping video told to stop never ended");
}

/// A looping MPEG transport stream (here named `.mp4`; GStreamer goes by the content) keeps going round: its
/// second pass ends in EOS, not `SEGMENT_DONE`, which once left it on its last frame for good. 3 s long:
/// GStreamer finds no duration in a shorter one.
#[cfg(target_os = "linux")]
fn loop_transport_stream(dir: &Path) {
    let args = ["-t", "3", "-pix_fmt", "yuv420p", "-f", "mpegts"];
    let Some(clip) = make_clip(dir, "loop-ts.mp4", "testsrc=size=320x180:rate=30", &args) else { return };
    let mut video = Player::open_here(&clip, true).unwrap();
    // Its demuxer is in GStreamer's "bad" plugins, which not every system has.
    if let Err(e) = run(&mut video, Duration::from_secs(5), |p| p.duration().is_none() || p.frames == 0) {
        return println!("video: a looping transport stream wasn't checked: {e:#}");
    }
    let (mut loops, mut at) = (0, video.position());
    run(&mut video, Duration::from_millis(10_500), |p| {
        loops += u32::from(p.position() < at - 0.5);
        at = p.position();
        true
    })
    .unwrap();
    println!("video: a looping transport stream started over {loops} times in 10.5 s");
    // It stalled after its first restart; a busy machine may fit only two in.
    assert!(loops >= 2 && !video.ended(), "looping transport stream: {loops} loops, ended {}", video.ended());
}

/// A file that names something on a network (an HLS playlist dressed as an MP4) fails without any
/// connection being made: the players only read local files.
#[cfg(target_os = "linux")]
fn no_network(dir: &Path) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let playlist = dir.join("playlist.mp4");
    let segment = format!("http://127.0.0.1:{port}/segment.ts");
    let text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1.0,\n{segment}\n#EXTINF:1.0,\n{segment}\n#EXT-X-ENDLIST\n");
    std::fs::write(&playlist, text).unwrap();
    assert!(video::length_ms(&playlist).is_err(), "a playlist has a length");
    let failed = Player::open_here(&playlist, false).and_then(|mut p| run(&mut p, Duration::from_secs(3), |_| true));
    println!("video: a playlist fails: {:?}", failed.as_ref().map_err(|e| format!("{e:#}")));
    assert!(failed.is_err(), "a playlist naming a server played");
    std::thread::sleep(Duration::from_millis(200));
    match listener.accept() {
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => println!("video: nothing connected to the network"),
        other => panic!("a player connected to the network: {other:?}"),
    }
}

#[cfg(target_os = "linux")]
fn plugin_dir() -> Option<PathBuf> {
    ["/usr/lib/gstreamer-1.0", "/usr/lib64/gstreamer-1.0", "/usr/lib/x86_64-linux-gnu/gstreamer-1.0", "/usr/lib/aarch64-linux-gnu/gstreamer-1.0"]
        .into_iter()
        .map(PathBuf::from)
        .find(|dir| dir.join("libgstcoreelements.so").exists())
}

/// This binary run again as a system with fewer plugins: only GStreamer's base and the MP4 demuxer, so
/// no H.264 or AAC decoder (as a distribution without libav), and none at all.
#[cfg(target_os = "linux")]
fn fewer_plugins(dir: &Path, clip: &Path) {
    let Some(system) = plugin_dir() else { return println!("video: plugin checks skipped, no GStreamer plugin folder found") };
    let base = dir.join("base-plugins");
    std::fs::create_dir_all(&base).unwrap();
    let keep = ["coreelements", "playback", "app", "typefindfunctions", "videoconvertscale", "audioconvert", "audioresample", "volume", "autodetect", "isomp4", "pbtypes"];
    for name in keep {
        let file = format!("libgst{name}.so");
        if system.join(&file).exists() {
            std::os::unix::fs::symlink(system.join(&file), base.join(&file)).unwrap();
        }
    }
    let tone = make_clip(dir, "tone-nolibav.m4a", "sine=frequency=440", &["-af", "volume=0.1", "-c:a", "aac"]).unwrap();
    for (case, plugins) in [("no-decoder", base.as_path()), ("none", dir.join("no-plugins").as_path())] {
        std::fs::create_dir_all(plugins).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .arg(format!("--fewer-plugins={case}"))
            .args([clip, &tone])
            .env("GST_PLUGIN_SYSTEM_PATH_1_0", plugins)
            .env("GST_PLUGIN_PATH_1_0", "")
            .env("GST_PLUGIN_PATH", "")
            .env("GST_REGISTRY_1_0", dir.join(format!("registry-{case}.bin")))
            .output()
            .unwrap();
        print!("{}", String::from_utf8_lossy(&output.stdout));
        assert!(output.status.success(), "{case}: {}", String::from_utf8_lossy(&output.stderr));
    }
}

#[cfg(target_os = "linux")]
fn fewer_plugins_child(case: &str) {
    let args = std::env::args().skip(2).map(PathBuf::from).collect::<Vec<_>>();
    let (clip, tone) = (&args[0], &args[1]);
    if case == "none" {
        let error = video::gst().err().expect("GStreamer loads without its plugins");
        println!("video: without plugins: {error:#}");
        assert!(format!("{error:#}").contains("plugins are missing"), "{error:#}");
        assert!(Player::open_here(clip, false).is_err() && video::length_ms(clip).is_err());
        return;
    }
    video::gst().unwrap();
    for file in [clip, tone] {
        let length = video::length_ms(file).expect_err("a file without a decoder has a length");
        println!("video: without libav, the length of {} fails: {length:#}", file.file_name().unwrap().display());
        assert!(format!("{length:#}").contains("no decoder"), "{length:#}");
        let started = Instant::now();
        let mut player = Player::open_here(file, false).unwrap();
        let error = run(&mut player, Duration::from_secs(5), |_| true).expect_err("a file without a decoder played");
        assert!(format!("{error:#}").contains("no decoder"), "{error:#}");
        println!("video: without libav, {} fails after {:?}: {error:#}", file.file_name().unwrap().display(), started.elapsed());
        assert!(started.elapsed() < Duration::from_secs(3), "failing took {:?}", started.elapsed());
    }
}
