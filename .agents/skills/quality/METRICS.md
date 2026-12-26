# App metrics: what each `app_` number measures

Read when: judging a change by `bench --only app` (`app.py measure`), or adding a measurement. Every number comes from `suite_app` in [app.py](app.py) and the QA channel's counters in [src/qa.rs](../../../src/qa.rs) (`frame`, `render`, the `quiet/` command). Kinds and tolerances: `CATALOG` in [qa.py](qa.py).

## How it runs

- Seven kinds of launch, each on a fresh scratch library: 5 empty and 5 with the benchmarks' 3,000-song library (startup); a capture window behind your windows (as the first records measured); then four that **come to the front once and take the keyboard** (a display output, the render counts, a video background in the list and in the grid view). macOS draws no covered operator window, so behind it its draws and its share of the key path would not be real.
- The `display` seed's output follows a display, as a projector's does. With one display it opens as a 960×540 window on it, without the capture window's extra drawing.
- Idle and video windows quiet the channel first (`quiet/<ms>`), so its 30 ms look is not in them. CPU and wake-ups are read from the OS outside the app. macOS uses `proc_pid_rusage` (CPU to the nanosecond; wake-ups are timer and interrupt wake-ups). Linux uses `/proc`, where wake-ups are every thread's context switches. Windows uses PowerShell's CPU time (1/64 s steps, about 1 s a call) and has no wake-up count, so it reports no `wakeups` metric.
- "Present" is the app's first turn after GPUI's frame: GPUI draws and presents a window in one turn, so this is just after the frame went to the system. When the screen showed it (the next refresh) is not observable from the app.

## The metrics

| Metric | Measures | Does not measure |
|---|---|---|
| `app_startup_ms` | Top of `main` to the operator window's first frame request, empty library (median of 5) | The present; library size |
| `app_startup_wall_ms` | The driver's spawn to `state.json` appearing | Anything the app can split |
| `app_first_frame_ms` | Top of `main` to just after the first present, empty library | Pre-`main` time; when the screen shows it |
| `app_startup_3000_ms`, `app_first_frame_3000_ms` | The same two, on the 3,000-song, 31,102-verse library with a service and a picture (`perf::qa_library`) | A cold start: all launches are warm |
| `app_idle_capture_cpu_pct`, `app_idle_capture_wakeups_per_s` | 10 s idle with a capture window open behind your windows and a song live (`keep_drawing` pumps it only while something moves) | The channel (quiet) |
| `app_idle_display_cpu_pct`, `app_idle_display_wakeups_per_s` | 10 s idle, app in front, a display output and a song live: a projector service at rest | Stage display, timers, the server |
| `app_idle_memory_mb` | Resident memory at the end of the capture idle window | GPU memory; shared pages are in it |
| `app_service_memory_mb` | Memory with its graphics part (macOS: the footprint Activity Monitor shows; elsewhere resident) after five 12-megapixel photo backgrounds, 60 slides coming in with Zoom, no two at one text size, and 8 s at rest | What macOS takes back only when memory runs short |
| `app_idle_output_draws` | Output draws in the capture idle window (a ratchet: an idle output draws nothing) | |
| `app_capture_transition_frames`, `_ms`, `_max_gap_ms` | A Next's fade on the capture window behind your windows (median of 12): at the display's rate, as `keep_drawing` pumps it | A visible output's pacing |
| `app_display_transition_frames` | Output draws of one fade on the visible display output (median of 12) | |
| `app_display_frame_p50_ms`, `_p95_ms`, `_max_ms` | Every interval between output draws in 12 fades on the visible display output, pooled | Presents the system dropped |
| `app_key_to_output_ms`, `app_key_to_output_max_ms` | A `key/right` or `key/left` line taken to just after the output's first frame of the change (with a fade the new slide starts at 0), median and worst of 12 | The file hop into the app (about 30 ms of polling, before the clock starts); the screen's refresh |
| `app_key_to_output_first_ms`, `_first_max_ms` | The same, for 12 keys through a song nobody has shown yet: each slide is one the output has never drawn (laid out ahead while cued); its lines are new but most of its letters were drawn by the slides before, so it times shaping more than glyph drawing | A song's first slide, shown before the keys |
| `app_key_missed_refresh_pct` | Of those 24 keys, the share whose first frame was presented after the end of the first display refresh after the key line: a refresh late. The refreshes are placed by the fade's later frames, which run on the display's ticks | When the screen showed it; a refresh that came too soon after the key for any app (counted as missed) |
| `app_key_operator_draw_ms`, `_max_ms` | Within that path, the operator window's draw from its root render to the end of the draw, when it drew before the output (the channel draws the key window after a key, as macOS does after input) | Draws of the operator after the output's first frame |
| `app_renders_next_<view>` | Renders per view for one Next with the stage display and the server on (median of 3) | How long each took |
| `app_renders_search_<view>` | Renders per view for one character typed into the song search | The query's time |
| `app_renders_timer_<view>_per_s` | Renders per view per second while the sermon timer runs (3 s) | |
| `app_video_cpu_pct`, `app_video_wakeups_per_s`, `app_video_output_draws_per_s` | 10 s of a looping 1280×720 30 fps clip as the song background on the display output, app in front (needs `ffmpeg`; left out without it) | Decoding on other systems; sound |
| `app_grid_video_cpu_pct`, `app_grid_video_center_renders_per_s`, `app_grid_video_preview_renders_per_s` | The same clip and song with the slides in the grid view (`grid` seed), 10 s: CPU, and renders per second of the centre (its thumbnails show stills: 0) and the preview (its LIVE at about 15; about 1 on macOS, which draws the video itself) | The output's own cost (the `app_video_` launch) |
| `app_binary_bytes` | The release binary's size | |

Views: `operator` (the window's root), `toolbar`, `library`, `center`, `preview` (its panes), `stage`, `output` (all output draws), and `remote_feed` (calls to the local-network feed's refresh, whether or not it sends).
