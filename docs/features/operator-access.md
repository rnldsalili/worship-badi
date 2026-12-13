# Operator access: palette, drop import, command URLs

Faster ways to reach what the operator needs: the ⌘K command palette, files dropped from Finder, and `worshipbadi://` URLs from a Stream Deck, Shortcuts or Terminal. Cross-cutting rules: [ui.md](../agents/ui.md), [architecture.md](../agents/architecture.md).

## Source

| Concern | Source |
|---|---|
| Command palette (`TogglePalette`, ⌘K) | [operator/palette.rs](../../src/operator/palette.rs) on gpui-kit's `command::Command` |
| URL dispatch, dropped files, shared "cue a song / passage" helpers | [operator/commands.rs](../../src/operator/commands.rs) (`open_url`, `import_dropped`, `cue_song`, `cue_passage`) |
| URL parser (pure, tested) | [command_url.rs](../../src/command_url.rs) (`parse_command_url`, `UrlCommand`) |
| URL delivery to the operator | [main.rs](../../src/main.rs): launch arguments (`urls_in_args`), `on_open_urls` (macOS) and later launches (`platform::claim_instance`, Windows and Linux) → one channel → `Operator::open_url` once the window exists |
| Scheme registration | macOS: `CFBundleURLTypes` in the Info.plist that [scripts/bundle.sh](../../scripts/bundle.sh) writes. Windows: `HKCU\Software\Classes\worshipbadi` from [scripts/windows/installer.iss](../../scripts/windows/installer.iss). Linux: `MimeType=x-scheme-handler/worshipbadi;` in [the .desktop file](../../assets/linux/org.worshipbadi.WorshipBadi.desktop), installed by the `.deb` or the `.tar.gz`'s `install.sh` ([release](../release.md#linux)) |

## Contracts

- **Nothing goes live by itself.** Palette rows and `song/`, `bible/`, `item/` URLs only load and cue (`cue_song`, `cue_passage`, `load_entry`); the slide URLs (`next`, `first`…) are the operator's own presses from another device, so they obey the output lock (⌘L) like the keys do.
- **The palette lives inside the operator's element tree** (a `deferred` overlay rendered by `render_palette`), not in a Dialog: its actions then bubble to the operator's handlers, key hints resolve from the operator's bindings, and its search field (an `Input`) keeps `NOT_TYPING` slide keys off. A Dialog would lose all three.
- Palette search is `filterable(false)`: songs come from `search_songs_up_to` (the first 8, read alone), the Bible group from `parse_reference` or `search_verses` (3+ characters) in the Bible tab's translation; Service and Actions rows are filtered here by every typed word. `targets` maps each row (group, row) to what Enter does, rebuilt on each render; empty groups are left out.
- Song, passage and service rows are custom children (`palette_row`): a kit `Label` with the muted part (author, verse text, item detail) as its secondary text, truncated with an ellipsis inside the row, since the kit's default row doesn't truncate. The translation is in the Bible group's heading, not on each row.
- Action rows carry their Action, which the palette dispatches (then `on_confirm` closes it; focus returns to the slides only if it is still inside the palette). Black and Logo have no Action (`.` and `l` are read in `on_key`), so their rows are handled in `palette_confirm` and draw their own key hint. The live controls (quick text, lock, test pattern, identify displays) dispatch `controls` actions; the layer rows (Messages, Hide message, Toggle overlay, Clear background, Clear all) come from `output_layers::palette_actions`, chained after the array, then the Sermon Listener's from `listener::palette_actions` (start/stop listening, captions, Listen tab).
- Action labels are English keys shown with `t!`; the search matches the translated label and the English one (`label_matches`), so English instructions still work. Rows the shortcuts sheet also names take its `what` (`shortcut(key)`), so both say the same.
- Esc follows the kit: the first press clears a typed query, the next closes the palette. A click outside closes it; ⌘K toggles.
- **Dropped files:** `.wbservice` files are imported as services (`import_package`, [packages](packages.md)); folders, song databases and `.pro`/`.pptx`/`.docx` files go to the song import (`songimport::takes`); the rest are sorted by their first 4 KB (`classify`, tested): a Bible root element (`<XMLBIBLE`, `<osis`, `<bible`) goes to `import_bible_file` (the Bible menu's import, `bible::read_bible`), other text to `settings::import_song_files` (Settings → Library → Import: duplicate rule, batch insert, unreadable-files report), and other binary files (archives…) are named in one warning. Before `classify`, images, videos, audio and PDFs go to the media bin by extension (`Dropped::Media`, `import_media_files`, [media](media.md#library)). The drop highlight is a `drag_over::<ExternalPaths>` overlay on the operator window.
- **URLs:** an unknown or malformed URL logs one error and does nothing. A well-formed one that finds nothing (no such song, item or reference) logs and shows a warning. `song/<id or title>`: an all-digit argument is an id; otherwise an exact title (ignoring case) wins over the first search match. `item/<n>` counts from 1, as the service list numbers items (headers don't count). `logo` and `lock` toggle like L and ⌘L. `message/hide`, `overlay` (toggle), `clearall` (like ⇧Esc) and `captions` (toggle, like ⌘⇧C) go through the output lock.
- Only the bundled `.app`, the Windows installer and the Linux packages register the scheme; a `cargo run` binary never receives clicked links, but takes one as an argument (`cargo run -- worshipbadi://next`). URLs arriving before the operator window opens (a cold launch from a URL) wait in the channel.
- **Windows:** each clicked link starts `worship-badi.exe "<url>"`. With a copy already running on that library, the new process hands the link over the pipe and exits; the running copy runs it without taking the focus (a launch with no link brings it to the front) ([platform](../agents/platform.md#current-contracts)). Arguments that aren't `worshipbadi:` URLs are ignored, so there is no `.wbservice` file association yet.
- **Linux:** the same through a Unix socket: `worship-badi worshipbadi://stage` hands the link to the running copy (checked under Hyprland). The packages' launcher entry runs `worship-badi %u`; `xdg-open worshipbadi://…` reached a running copy and started a stopped one (Hyprland, `.tar.gz` install; Xvfb in an Ubuntu 22.04 container, `.deb`). Trap: xdg-utils' generic mode takes `Exec`'s first word literally, so `install.sh` quotes the path only when it must. A launch with no link only asks the compositor to raise the window (Hyprland doesn't by default).

## Change safely

- A new URL command: add a `UrlCommand` variant and its parser arm with tests, handle it in `open_url`, and list it in the README *Command URLs* section.
- A new palette action: add a row in `palette_groups` with its Action so the key hint shows; keep loading actions cue-only.
- New Bible import formats need their root element in `classify` so dropped files reach them. Folders, song databases and binary song files skip `classify` through `songimport::takes`; a new binary song format needs a line there.
- Headers are not loadable: the palette's Service group lists only numbered items and `item/<n>` finds the n-th of them, both through `service::item_numbers`. Keep any new service-item command on it.

## Tests and verification

- Unit tests: `command_url::tests` (case, slashes, query, percent-encoding, bad input, URLs among arguments), `platform::instance::tests` (pipe names, message framing), `platform::linux::tests` (the socket handover, stale socket, races), `commands::tests` (drop classification), `palette::tests` (matching, labels, search in two languages).
- Unverified in the running app at the time of writing: the palette's look and keys, the drop highlight, URL delivery from the bundled app (`open worshipbadi://next`), and everything on Windows (links, the second launch, coming to the front).
