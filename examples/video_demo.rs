//! Draws a video background full-window, with text on top and a 30%-opacity preview in the
//! corner that shares the same player. Every 8 s it stops drawing the video for 8 s, like a
//! theme change: the player should stop within a few seconds and start again after.
//! `cargo run --release --example video_demo -- clip.mp4`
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

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use {gpui_kit::*, std::path::PathBuf, std::time::Duration};

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
struct Demo {
    path: PathBuf,
    hidden: bool,
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.hidden {
            return div().size_full().bg(black()).text_color(white()).child("Video hidden");
        }
        div()
            .size_full()
            .relative()
            .child(video::video_layer(&self.path, window, cx))
            .child(div().absolute().top_8().left_8().text_3xl().text_color(white()).child("Text over the video"))
            .child(
                div()
                    .absolute()
                    .bottom_8()
                    .right_8()
                    .size_64()
                    .border_4()
                    .border_color(red())
                    .opacity(0.3)
                    .child(video::video_layer(&self.path, window, cx)),
            )
    }
}

// The players are AVFoundation, Media Foundation and GStreamer: elsewhere there is nothing to show.
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn main() {}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn main() {
    let path = PathBuf::from(std::env::args().nth(1).expect("usage: video_demo <video file>"));
    gpui_kit::application().run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(700.), px(700.)), cx))),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| {
            cx.new(|cx| {
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(8)).await;
                        let toggled = this.update(cx, |demo: &mut Demo, cx| {
                            demo.hidden = !demo.hidden;
                            cx.notify();
                        });
                        if toggled.is_err() {
                            break;
                        }
                    }
                })
                .detach();
                Demo { path, hidden: false }
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
