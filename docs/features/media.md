# Media bin

Images, videos, audio and PDFs copied into the library and shown as slides: the Media tab, media service items, slide shows that advance by themselves, background audio. Cross-cutting rules: [rendering.md](../agents/rendering.md), [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Kinds by extension, length and page probe, `Shown`/`Source`, drawing, PDF page and image thumbnail caches | [media.rs](../../src/media.rs) (`MediaKind`, `probe`, `render`, `page_image`, `image_thumb`) |
| Reading and drawing PDF pages, per OS | `pdf_pages`, `render_pdf` in [platform/](../../src/platform/mod.rs) ([platform](../agents/platform.md)) |
| Media tab, import, delete, slides of a media item, options menu, audio player, slide show, time left | [operator/media.rs](../../src/operator/media.rs) (`Bin`, `build_media`, `show_media`, `restart_slideshow`, `media_times`) |
| `media` table (v11), `Item::Media`, `delete_media` | [db.rs](../../src/db.rs) |
| Video takes and sound, play-once, seek, pause, a file's length | [video.rs](../../src/video.rs) (`media_video`, `set_sound`, `progress`, `Player`, `length_ms`); Windows: [video_windows.rs](../../src/video_windows.rs), Linux: [video_linux.rs](../../src/video_linux.rs), same API |
| `Live.media`, drawing order, which take has sound | [output.rs](../../src/output.rs) |
| Service rows, loading, first slide, readiness | `entry`, `load_item`, `first_slide`, `build_custom` in [operator/service.rs](../../src/operator/service.rs); `problems` in [operator/readiness.rs](../../src/operator/readiness.rs) |
| Packages carrying media files | `PackedMedia`, `import_media_files` in [package.rs](../../src/package.rs) |

## Library

- Kinds: image, video, audio, PDF, by file extension (`MediaKind::of`; the list is in [media.rs](../../src/media.rs)). Other files are named in a warning.
- Import (the tab's *+*, the empty state, or dropping files on the window) copies each file with `db::import_media` and reads a video's or audio file's length and a PDF's page count (`probe`) on a background thread, then records it (`add_media`). A copy that can't be read is removed and the error shown: on Windows N without the Media Feature Pack every video and audio file, with that fix named; on Linux a file GStreamer has no plugin for, with the plugin named. A kind the system can't show or play (`MediaKind::available`: PDFs without `platform::PDF_SLIDES`, videos and audio without `platform::video_plays()`, which on Linux is false without GStreamer) is refused with a warning before copying. The tab shows "Copying N files…" meanwhile.
- Windows reads only the container at import, so a video it has no decoder for (HEVC without the Store extension, ProRes) is added and then plays black, with the fix in the log. Linux decodes the whole file at import (`GstDiscoverer`), so it refuses one instead.
- `media` rows store the file relative to `media/` like theme backgrounds ([data](../agents/data.md#current-contracts)); `Db::media` lists by name ignoring case and leaves out kinds this version doesn't know.
- Delete (row menu, after a confirm) goes through `delete_media`: while a theme background is that file or a service's media item names it, nothing is deleted and a warning names them. Otherwise the row goes, and the file only if it is inside `media/`.
- Rows: a 64×36 thumbnail in one frame for every kind (border, radius, black behind: a small copy of the image ([image thumbnails](#image-thumbnails)), a PDF's first page, an icon for video and audio), the name (cut in the middle, so file-style names keep their end; the tooltip has it whole), the kind with length or pages. A video poster frame would need an `AVAssetImageGenerator` cache in `media.rs` beside the PDF pages; not built. Click loads the file as an item with its first slide cued; ⌘-click picks files for a slide show (*Load* / *Add to service* / clear in the bar under the list); picked rows look selected and carry a check on the thumbnail. *Rename…* in a row's menu renames the bin entry (`Db::rename_media`, the `name` column; service items keep the name they were added with). A loaded single file's subtitle is its row's detail ("Video · 10:02"); a slide show says "Media · n slides".

## Media items

- `Item::Media { ids, name, fill, advance, repeat }`: media ids in order, the name shown in the service list (kept for deleted files), and options written only when set (`skip_serializing_if`), so a plain item is `{"kind":"media","ids":[…],"name":…}`. Older versions load it as `Item::Unknown`.
- Slides (`media_shown`): an image is one slide, a PDF one per page, a video one, an audio file one that puts no picture up. Files deleted from the bin are left out; with none left the item is unavailable.
- Media items reuse `Operator.custom` like custom slides; `bin.slides` holds each slide's `Shown` beside `Operator.slides`, cleared by every `build_slides`. `slide_live` gives a media slide no text and `Live.media` (none for audio); `SlideItem.text` carries the name so the slide list and VoiceOver work unchanged.
- The theme is the default song theme: its background shows behind audio slides and in letterbox bars only where the picture doesn't cover (bars are black: `render` fills black).
- The slide header shows an options menu instead of the theme menu (and no Edit): *Letterbox* (default) or *Fill the screen*; for pictures *Advance by hand* or every 5–30 s; for video and audio *Play again at the end*. Changes save to the service item (`update_item`) and rebuild in place via `restyle`.

## Showing

- Everything goes through `show` (cue, Next, click, lock, Black, Clear). `show_media` gives a video a new **take** (`fresh`), so it starts from the beginning; `restyle` keeps the playing take when the file is the same (`keep_take`), so an option change doesn't restart it.
- Only one output plays a video's sound: the `OutputView` built with `sound` (`outputs::sound_output`, the first enabled output on a display) calls `video::set_sound` with the live take, none while Black or with that output closed; other outputs share the player silently. Previews and thumbnails draw take 0, the shared muted looping player backgrounds use ([rendering](../agents/rendering.md#video-backgrounds)).
- Audio: showing its slide starts it in the background (`bin.audio`, a `video::Player`); it plays on through other slides, Black and Clear until *Stop*. Its panel under NEXT has play/pause, stop, position (seeks on release) and volume sliders; playing again and seeking obey the output lock, pausing and stopping don't. A 250 ms poll (`poll_audio`) moves the slider while it plays and redraws the operator only when the readout changes (`readout`); paused or ended, nothing but the one update that flips the button. A file that stops playing shows "Can't play “name”: reason", the reason from the system (on Windows it names the fix).
- Slide show: showing a slide of an item with `advance` and two or more slides starts `bin.slideshow`. It moves on every N seconds (pure `advance`, tested), looping, keeping Black and layers, and follows in the slide list while the item is loaded. Any other `show` stops it; so do Esc, the logo, quick text or the test pattern, or the output showing another file. It keeps running under the lock.
- Time left (`media_times`): under the LIVE preview and in the stage header, a live video's and the audio's time left and the slide show's next slide.
- Stage display: a media slide's name stands in for its words, now and next ([stage](stage.md)).

## PDF pages

- Pages are rendered once per PDF on a background thread by `platform::render_pdf` (macOS: Core Graphics, `CGPDFDocument`; Windows: WinRT `Windows.Data.Pdf`, each page rendered to an in-memory PNG, its destination size divided by the display scale the renderer applies, read back from the first bitmap ([platform](../agents/platform.md#current-contracts)); both CropBox, rotation, white page, a password-locked file refused) to PNGs fitting 1920×1080 and 480×270, in the cache folder (`dirs::cache_dir()`: `~/Library/Caches` on macOS, Local AppData on Windows) under `worship-badi/pdf-pages/<name>-<hash of path, size, mtime>/`; a `pages` marker written last marks the folder complete. Until then the slide is black and windows redraw when done.
- `render_pdf` blocks on WinRT on Windows: keep it on a background thread ([platform](../agents/platform.md#current-contracts)).
- shortcut: pages fit 1920×1080, rendered pages stay cached after the PDF is deleted (both marked in source).

## Image thumbnails

- **The media list never shows an image file itself**: `image_thumb` gives a PNG fitting 128×72 (2× the frame, sharp on Retina), made once off the main thread (the `image` crate's decoders, turned by EXIF orientation as GPUI turns the full picture) and cached like PDF pages under `worship-badi/image-thumbs/<name>-<hash>-thumb.png`. GPUI keeps every decoded image for the session, so full-size photos here cost tens of MB each. The output, previews and slide thumbnails still draw the file.
- One made at a time, in request order (a `Thumbs` global queue); the frame is empty until then and windows redraw as each lands. A file it can't decode (HEIC, which the `image` crate can't read) is logged once and the list shows the file itself, as before.
- shortcut: 2×, so slightly soft on a 3× display (marked in source).

## Services and packages

- Service rows: *Images* icon, detail "Image", "Video · 3:20", "PDF · 12 pages", "Slide show · 4 files". The palette, `]`/`[` and `worshipbadi://item/<n>` treat it like any item.
- *Check service…* reports files deleted from the bin and files missing from `media/` (`Lookup.media`).
- Packages carry the files in `media/` (`Content.media`: id, name, kind, file); import reuses a file with the same name, kind and bytes, else copies it and probes it again rather than trusting the package, and maps `ids` (0 for a file not in the package) ([packages](packages.md)).

## Tests and verification

- Unit tests: `media.rs` (kinds, clock, an image thumbnail's size and EXIF turn and an undecodable file refused, rendering a four-page PDF to PNGs at exact sizes: plain, turned a quarter, cropped, cropped and turned; refusing one locked with a password; on the Windows CI job too, and passed on a Windows 11 PC at 125% scale), `db.rs` (v10→v11 upgrade, listing, renaming and `delete_media` users, item JSON), `operator/media.rs` (slide-show timing, keeping a take, picked files), `output.rs` (`media_crossfades_and_a_video_goes_underneath`: a change crossfades like a background), `readiness.rs` (deleted and missing files), `package.rs` (media round trip, reuse, a path out of the package). `tests/video.rs` covers play-once, pause (and the slow keep-alive while paused or ended), exact seek, a seek while paused, and replay (needs `ffmpeg`); on Windows also copied frames, lengths and, with a sound device, audio files (replay, pause, seek, loop, drop) and a video with sound; on Linux all of that (sound always, into a silent sink without a device), a looping video with sound, missing decoders and plugins, and no network.
- Checked in the running app (scratch library, 2026-12-13): a played-once video holds its last frame on the projector past the idle sweep; a looping video plays on under Black and is at the right second when it lifts; the audio panel flips to Play at the end.
- Checked on Linux (Hyprland VM, headless output, 2026-12-14): the same, plus video sound on the output only (one audio stream for output, capture window and previews), a capture window and the projector on the same frame, an HEVC file with its decoder hidden drawing black with the reason logged.
- Not checked in the running app: the Media tab and its five-tab bar, import and delete, thumbnails, letterbox/fill on a projector, video sound on the output, pausing, resuming and seeking audio, slide shows, the stage's name and time left.
