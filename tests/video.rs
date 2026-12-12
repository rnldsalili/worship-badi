//! Plays clips through the video background player and checks the frames GPUI would draw.
//! `harness = false` (Cargo.toml): AVFoundation reports player status on the main thread's
//! run loop, and libtest runs tests on other threads.
#[allow(dead_code)]
#[path = "../src/video.rs"]
mod video;

use objc2::MainThreadMarker;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_core_video::{CVPixelBufferGetPixelFormatType, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use video::Player;

/// Polls like a window at ~120 Hz for `time`, calling `each` after every poll.
fn run(player: &mut Player, time: Duration, mut each: impl FnMut(&Player) -> bool) -> anyhow::Result<()> {
    let start = Instant::now();
    while start.elapsed() < time {
        // SAFETY: reads an immutable CoreFoundation constant.
        let mode = unsafe { kCFRunLoopDefaultMode };
        CFRunLoop::run_in_mode(mode, 0.008, false);
        player.poll()?;
        if !each(player) {
            break;
        }
    }
    Ok(())
}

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
    let mut player = Player::open(&clip, mtm).unwrap();
    let opened = Instant::now();
    run(&mut player, Duration::from_secs(5), |p| p.frame.is_none()).unwrap();
    let first = player.frame.clone().expect("no frame within 5 s");
    assert_eq!(CVPixelBufferGetPixelFormatType(&first), kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    println!("video: first 420f frame after {:?}", opened.elapsed());

    // The 1 s clip keeps playing through two loops without a visible stall.
    let (mut frames, mut longest, mut last, mut changed) = (0, Duration::ZERO, first, Instant::now());
    run(&mut player, Duration::from_millis(2500), |p| {
        let frame = p.frame.as_ref().unwrap();
        if !std::ptr::eq(&**frame, &*last) {
            frames += 1;
            longest = longest.max(changed.elapsed());
            (last, changed) = (frame.clone(), Instant::now());
        }
        true
    })
    .unwrap();
    println!("video: {frames} new frames in 2.5 s, longest gap {longest:?}");
    assert!(frames >= 65, "only {frames} new frames in 2.5 s at 30 fps");
    assert!(longest < Duration::from_millis(150), "stalled {longest:?}");

    // Files that can't be played fail instead of staying black forever.
    let garbage = dir.join("garbage.mp4");
    std::fs::write(&garbage, "not a video").unwrap();
    for bad in [garbage.as_path(), Path::new("/nonexistent/clip.mp4")] {
        let mut player = Player::open(bad, mtm).unwrap();
        let failed = run(&mut player, Duration::from_secs(5), |_| true);
        println!("video: {} fails: {:?}", bad.display(), failed.as_ref().map_err(|e| e.to_string()));
        assert!(failed.is_err(), "{} should fail", bad.display());
    }

    std::fs::remove_dir_all(&dir).unwrap();
    println!("video: ok");
}
