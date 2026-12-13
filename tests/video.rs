//! Plays clips through the video background player and checks the frames GPUI would draw.
//! `harness = false` (Cargo.toml): the players live on the main thread, as in the app (libtest runs
//! tests on other threads). On macOS AVFoundation reports player status on its run loop; on Windows
//! the thread is a COM single-threaded apartment pumping messages, like GPUI's main thread.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/video.rs"]
mod video;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../src/video_windows.rs"]
mod video;

#[cfg(target_os = "macos")]
use {
    objc2::MainThreadMarker,
    objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode},
    objc2_core_video::{CVPixelBufferGetPixelFormatType, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange},
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use {
    std::path::{Path, PathBuf},
    std::process::Command,
    std::time::{Duration, Instant},
    video::Player,
};

/// Makes a 1 s clip in a new temp folder with ffmpeg, from `input` (a lavfi source) and `output_args`;
/// None, after saying so, without ffmpeg.
#[cfg(any(target_os = "macos", target_os = "windows"))]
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("worship-badi-video-{}", std::process::id()))
}

/// Polls like a window redrawn when `next_frame_in` says, for `time`, calling `each` after
/// every poll. Returns the number of polls.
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
        CFRunLoop::run_in_mode(mode, player.next_frame_in().as_secs_f64(), false);
    }
    Ok(polls)
}

// The players are AVFoundation and Media Foundation: elsewhere there is nothing to test.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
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

    // The 1 s clip keeps playing through two loops without a visible stall.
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

    // Media-bin videos: played once, they end on their last frame and report where they are.
    let mut once = Player::open(&clip, false, mtm).unwrap();
    run(&mut once, Duration::from_secs(5), |p| p.duration().is_none() || p.frame.is_none()).unwrap();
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
    assert!(once.frame.is_some(), "the last frame stays up");
    // Play again after the end: from the start.
    once.play();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(!once.ended() && once.position() < 0.5, "replay at {}", once.position());

    // Files that can't be played fail instead of staying black forever.
    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new("/nonexistent/clip.mp4")] {
        let mut player = Player::open(bad, true, mtm).unwrap();
        let failed = run(&mut player, Duration::from_secs(5), |_| true);
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| e.to_string()));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}

/// Polls every 8 ms, as the app's ticker does, for `time`, calling `each` after every poll, while
/// handling the thread's window messages as GPUI's main loop would.
#[cfg(target_os = "windows")]
fn run(player: &mut Player, time: Duration, mut each: impl FnMut(&Player) -> bool) -> anyhow::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT};
    let start = Instant::now();
    while start.elapsed() < time {
        player.poll()?;
        if !each(player) {
            break;
        }
        let mut msg = MSG::default();
        // SAFETY: plain Win32 calls on this thread's own message queue.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 8, QS_ALLINPUT);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

/// The frame `player` shows, copied at `size` the way a view would.
#[cfg(target_os = "windows")]
fn copy(player: &Player, size: (u32, u32)) -> anyhow::Result<Vec<u8>> {
    video::Target::new(player, size)?.read(player)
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

    // A first frame arrives and copies, opaque and not black, at the sizes it is drawn.
    let mut player = Player::open_here(&clip, true).unwrap();
    let opened = Instant::now();
    run(&mut player, Duration::from_secs(5), |p| p.frames == 0).unwrap();
    assert!(player.frames > 0, "no frame within 5 s");
    println!("video: first frame after {:?}", opened.elapsed());
    for size in [(320, 180), (160, 90)] {
        let pixels = copy(&player, size).unwrap();
        assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
        let pixels = pixels.as_chunks::<4>().0;
        assert!(pixels.iter().all(|px| px[3] == 255), "a see-through pixel at {size:?}");
        assert!(pixels.iter().any(|px| px[..3] != [0, 0, 0]), "a black frame at {size:?}");
    }

    // The 1 s clip keeps playing through two loops without a visible stall.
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

    // Media-bin videos: played once, they end on their last frame and report where they are.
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
    // Play again after the end: from the start.
    once.play();
    run(&mut once, Duration::from_millis(300), |_| true).unwrap();
    assert!(!once.ended() && once.position() < 0.5, "replay at {}", once.position());
    drop(once);

    // Lengths for the media bin; files that can't be played fail instead of staying black forever.
    let ms = video::length_ms(&clip).unwrap();
    assert!((900..=1100).contains(&ms), "length {ms} ms");
    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new(r"C:\nonexistent\clip.mp4")] {
        assert!(video::length_ms(bad).is_err(), "{} has a length", bad.display());
        let failed = Player::open_here(bad, true).and_then(|mut p| run(&mut p, Duration::from_secs(5), |_| true));
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| format!("{e:#}")));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }

    // Audio files go through the same engine, without a view. Playing needs a sound device, which CI
    // runners lack, so only the length is required here.
    if let Some(tone) = make_clip(&dir, "tone.m4a", "sine=frequency=440", &["-c:a", "aac"]) {
        let ms = video::length_ms(&tone).unwrap();
        assert!((900..=1100).contains(&ms), "tone length {ms} ms");
        let mut audio = Player::open_here(&tone, false).unwrap();
        audio.set_muted(false);
        let played = run(&mut audio, Duration::from_secs(3), |p| !p.ended());
        match played {
            Ok(()) if audio.ended() => println!("video: audio played to its end"),
            Ok(()) => panic!("a 1 s audio file never ended"),
            Err(e) => println!("video: audio not played here (no sound device?): {e:#}"),
        }
    }

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}
