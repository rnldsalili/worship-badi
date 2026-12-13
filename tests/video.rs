//! Plays clips through the video background player and checks the frames GPUI would draw.
//! `harness = false` (Cargo.toml): AVFoundation reports player status on the main thread's
//! run loop, and libtest runs tests on other threads.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/video.rs"]
mod video;

#[cfg(target_os = "macos")]
use {
    objc2::MainThreadMarker,
    objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode},
    objc2_core_video::{CVPixelBufferGetPixelFormatType, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange},
    std::path::Path,
    std::process::Command,
    std::time::{Duration, Instant},
    video::Player,
};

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

// The player is AVFoundation: elsewhere there is nothing to test.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let dir = std::env::temp_dir().join(format!("worship-badi-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mp4");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=30", "-t", "1", "-pix_fmt", "yuv420p"])
        .arg(&clip)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        println!("video: skipped, needs ffmpeg to make a test clip");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }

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
