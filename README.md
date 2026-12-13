<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.png">
    <img src="assets/logo/logo-light.png" alt="Worship Badi" height="72">
  </picture>
</h1>

Lyrics and Bible projection for macOS, built with Rust and [GPUI](https://gpui-kit.com).

## Install

Open `Worship Badi <version>.dmg` and drag *Worship Badi* to *Applications*. It needs
macOS 12 or later. If the build wasn't signed with a Developer ID, macOS warns the first
time: right-click the app → *Open*, or *System Settings → Privacy & Security → Open Anyway*.

There is no auto-update, so nothing can interrupt a live service. To update, quit the app and
replace it in *Applications* with the new one. The library and logs stay where they are.

## Run from source

```sh
cargo run --release
```

The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it on first build).
The Sermon Listener needs the built app (below): macOS gives microphone and speech permission
only to an app bundle.
The library lives in `~/Library/Application Support/worship-badi/library.db`
(set `WORSHIP_BADI_DB=/path/to.db` to use another one).

## Build a release

```sh
scripts/bundle.sh               # this Mac's architecture
scripts/bundle.sh --universal   # Apple silicon and Intel (adds the Rust targets if missing)
```

This writes `target/bundle/Worship Badi.app` and `target/bundle/Worship Badi <version>.dmg`,
using only the Xcode command-line tools and rustup. The version comes from `Cargo.toml`.
Optional environment variables:

- `SIGN_IDENTITY="Developer ID Application: … (TEAMID)"` signs with hardened runtime;
  without it the app is signed ad hoc and Gatekeeper warns on other Macs.
- `NOTARY_PROFILE=<profile>` notarizes and staples the dmg (create the profile once with
  `xcrun notarytool store-credentials`). Needs `SIGN_IDENTITY`.
- `BUNDLE_ID` (default `org.worshipbadi.WorshipBadi`) and `BUILD_NUMBER` (default: the version).

The icon is `assets/icon/icon.svg`; after changing it, render `icon.png` (1024×1024) and run
`scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns` and `app.ico`.

Windows (in progress): pushing a `v<version>` tag builds a per-user installer (no admin prompt)
on GitHub Actions; see [docs/release.md](docs/release.md#windows).

## Use

- **Songs** (⌘1): ⌘N or *+* for a new song. `[Verse 1]`, `[Chorus]`, `[Bridge]`… start
  sections; a blank line starts a new slide. *Order* (`V1 C V2 C B C`) repeats sections;
  sections left out of it are skipped. The editor's *Lyrics* tab holds title, writers and the
  lyrics; *Details* holds the rest. Copyright and CCLI song number go in the footer of
  the first slide. *Theme* picks the song's look (*Default* follows the default song theme);
  the preview beside the editor shows each slide in it. A song can also keep its key, tempo,
  tags (comma-separated), song book and number, an alternate title, notes for you (never
  shown on the output) and its own *Lines per slide* (*Default* follows Settings). ⌘S saves.
  Chords for the band go inline, before the syllable they're played on:
  `[G]Amazing [G7]grace, how [C]sweet the [G]sound`, also mid-word (`glo[D]ry`). A line of only
  chords (`[G] [C] [D]`) is a chord line. The audience never sees chords or chord lines, and
  lines per slide count only sung lines; a bracket alone on its line (`[Chorus]`, even `[C]`)
  still starts a section. *Transpose* − / + beside *Key* moves every chord a semitone and the
  key with them (spelled with flats in F, B♭, E♭, A♭, D♭, G♭ and their minors); save to keep it.
  *Clean up* above the lyrics tidies pasted text: headings like `VERSE 1:` or `Pre-Chorus`
  become `[Verse 1]` markers, chords written on their own line above the words move inline
  (`[G]Amazing [C]grace`), a CCLI or © footer at the end fills the empty writers, copyright and
  CCLI fields, and extra blank lines and spaces go. A note says what changed; *Revert* (or ⌘Z in
  the lyrics) undoes it.
  Named arrangements ("Short", "Christmas") sit beside the default order: pick one in
  *Arrangement* next to *Order* to edit it, or add, rename or delete one there (*New
  arrangement…* starts from the order you are editing). Loading a song from Songs always plays
  its default order.
  The *Translation* switch above the lyrics opens a second box for the song in another
  language, with the same section markers: each of its lines shows under the matching lyric line of that section, smaller and in
  italics (the theme's *Translation* settings), and lines per slide count a line and its
  translation as one. A section the translation lacks shows alone. Loading a song from Songs
  shows its translation; a song in the service can hide it (right-click → *Translation*).
  Type in the search box, ↑/↓ and Enter to cue a song: every word you type matches the start
  of a word in the title, alternate title, writers, tags, song book number, lyrics or
  translation (case and accents ignored), titles first. Each song in the list shows its key and
  the day it was last shown; click a tag above the list to list only songs with it, click it
  again to clear it. Right-click a song to add it to the service, edit it or delete it.
- **Bible** (⌘2): import a Zefania, OSIS, Beblia (Holy-Bible-XML-Format) or OpenSong XML
  Bible with *Import Bible…* in the translation menu, then type a
  reference (`John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-`) and press Enter, or click
  a book and chapter. A verse range shares slides where it fits. Anything that isn't a
  reference searches the text: every word matches the start of a word, case and accents
  ignored, verses with the exact phrase first. With two or more translations, *Second
  translation* beside the translation menu shows another one under each verse (the caption
  names both); it applies to what you look up next and to the loaded passage from its next
  slide, and a passage added to the service keeps it.
- **Service** (⌘3): plan a service order ahead of time. The service's name is its title:
  double-click it (or choose *Rename…* in the menu beside it) to rename, Enter to keep the
  name, Esc to go back. The menu lists services by date (coming up first, nearest first, then
  past ones, then undated), opens another, starts a new one (named and dated today),
  duplicates this one (to reuse last week's order; the copy is dated today), sets its date
  (*Set date…*) and start time (*Set start time…*), checks it (*Check service…*) or deletes it. The open one is remembered; if
  its date has passed when you start the app and a service is coming up, that one opens
  instead and a notice says so. *Check service…* lists what would go wrong: deleted songs,
  removed translations (also a passage's second translation), song orders with problems, arrangements a song no longer has, missing
  background files, media files deleted from the media bin or missing, empty custom slides without an image or video, *Until* countdowns already past on the service day, and
  (as warnings) songs without a CCLI number or copyright, and items without a length when others have one; each line's button selects the item
  and opens its editor. Add a song or passage after the selected item by right-clicking it in Songs or
  Bible (a song, a verse in the search results, or a chapter), or press *Add to service* in
  the slide header to add what is loaded; the notice says where it went. *+* takes you to
  Songs or Bible to find one, or adds a custom slide (a name shown only
  in the service list, text where a blank line starts a slide, and a theme; leave the text
  empty to show only the theme's image or video) or a countdown (a caption, and either *For*
  a number of minutes or *Until* a time of day; it starts when you show it and stops at 0:00,
  and a time that has already passed shows 0:00), or a header ("Worship", "Word") that
  divides the list: it is never loaded, numbered or stepped onto, and double-click renames
  it. Any item can carry a note for you (right-click → *Note…*, or the custom slide and
  countdown editor): a note icon shows it on hover, and it never reaches the output. A song
  in the service can play one of its named arrangements, in another theme, or with other lines
  per slide, or without its translation, for this service only: right-click it → *Arrangement*,
  *Theme*, *Lines per slide*, *Translation*, or *Options for this service…* for all of them with a
  preview. Small badges on the row show
  them (hover for details); the song itself, and loading it from Songs, stay as they were. If
  the song loses that arrangement, the item plays its default order and *Check service…* says
  so. Saving never changes what the next press
  shows while a slide is on screen: an edited loaded item updates in place, a new one is only
  selected. A countdown keeps running when you load it again; *Restart* (in the slide header)
  starts a *For* countdown over. Click an item to select it; double-click it or press
  Enter to load it with its first slide cued (a passage keeps its own translation; the
  Bible tab keeps yours). `]` and `[` load the next and previous item after the last one you
  loaded, even if you loaded a song from Songs in between, and Next on the last slide of an
  item loads the following one, so one more press shows it: nothing goes live on its own. On
  an item's last slide, the NEXT preview already shows the following item's first slide.
  Drag items to reorder them, or use the arrows under the list (⌥↑/⌥↓) and the right-click
  menu (also Move to top/bottom, Load, Edit, Remove). The pencil edits a song, custom slide
  or countdown; × (or Backspace) takes the item out of the service, with *Undo* in the
  notice. Items are numbered; the ones already done are dimmed, and the header shows "Item 3
  of 9". Items are marked *Live* while on screen, *Loaded*, and *Up next* for what `]` loads
  when you have loaded something else; a deleted song or a removed translation shows as
  unavailable. Give items a planned length (right-click → *Length…*) and the service a start
  time: each row shows when it should start and how long it takes (e.g. *10:05 · 5 min*), and the
  line under the title shows the planned start, end and total. Headers take as long as their
  items; an item without a length counts as taking none. Once the service has started (an item
  loaded at or after its start time, on its day), that line says whether you're on time, behind
  or ahead, from when you loaded the last item against when it was planned.
- **Media** (the fifth tab): add pictures, videos,
  audio and PDFs with *+* or by dropping them on the window; they are copied into the library.
  Search by name; each file shows a thumbnail and its length or page count. Click one to load
  it with its first slide cued, or ⌘-click several and *Load* or *Add to service* them as one
  slide show; right-click for *Add to service* and *Delete…* (a file a theme or service still
  uses is kept, and the notice says where). A picture is one slide, a PDF one slide per page, a
  video one slide that plays full screen with its sound on the output only (Black silences it).
  Audio puts nothing on screen: showing it starts it in the background, with play/pause, stop,
  position and volume under the previews, and it plays on until you stop it. The menu in the
  slide header sets *Letterbox* (the default) or *Fill the screen*, a slide show that moves on
  by itself every 5 to 30 seconds and loops until you show something else, and *Play again at
  the end* for video and audio. The time left shows under the LIVE preview and on the stage
  display, which shows the file's name instead of words.
- **Service packages**: *Export service…* in the services menu saves the open service as one
  `.wbservice` file (named after the service and its date) with its songs, themes, background
  pictures and videos, media files, and the text of its Bible passages, so you can plan at home and the
  operator gets everything in one file. *Import service…* (also in an empty Service tab), or
  dropping the file on the window, adds it as a new service with its date and opens it; nothing
  goes on screen. Songs already in the library (same title and lyrics) are reused, a theme that
  looks the same is reused (one with the same name but another look comes in as "<name>
  (imported)"), and a passage whose translation isn't installed becomes a custom slide with its
  verses. A notice says what was added. Files from a newer version import what this version
  understands, and the notice says so.
- **Inbox**: choose a folder in Settings → Library → *Inbox folder* (one shared with iCloud
  Drive, Dropbox or Syncthing). New service packages and song files in it (not in folders inside
  it) appear in the *Inbox* menu in the toolbar, with a count; each can be imported or dismissed,
  and is not offered again. The folder is checked at launch, every 2 minutes and with *Check
  inbox*. Worship Badi never deletes, moves or changes anything in that folder; if it is missing
  you get one warning and the app carries on.
- **Command palette** (⌘K, works while typing too): one search over songs, Bible passages,
  the open service's items and actions (Black, Clear, logo, quick text, output lock, test
  pattern, identify displays, output, stage display, sermon timer, Sermon Listener, next/previous
  item, new song, print, Settings, the tabs, messages, hide message, overlay, clear background,
  clear all, keyboard shortcuts, each with its key). Type a title, a reference
  (`jn 3:16`) or words from a verse; ↑/↓ and Enter load it with its first slide cued, so
  nothing reaches the screen until you press Next. Esc clears what you typed, then closes it.
- **Print** (⌘P, or *Print…* in the services menu): print the open service's run sheet (its
  name and date, the items numbered as in the list with headers as dividers, each song's
  writers, key, tempo and order, the passage, countdown or custom slide, and your notes in
  italics), lyric sheets for every song in the service, or just the song loaded or being
  edited (lyrics in the song's order, without chords, with its copyright and CCLI line). Pick
  A4 or US Letter (the default follows your region), margins, text size, one or two columns
  for lyrics and whether each song starts a page; your choices are remembered. *Open in
  Preview* opens the PDF in Preview, where you print it; *Save PDF…* saves it.
- **Drag and drop**: drop files from Finder onto the window to import them. Song files, song
  folders and other apps' song libraries go through the same import as Settings → Library
  (songs already here are skipped, unreadable files are listed); a Bible XML file is imported like *Import…* in the translation menu,
  a `.wbservice` file like *Import service…*, and pictures, videos, audio and PDFs go into the
  media bin. Anything else is left alone, with a notice naming it.
- **Slides**: the toggle in the slide header switches between a text list and thumbnails,
  each slide drawn as it will look on the output. Click a slide to show it.
- **Themes**: the theme menu in the slide header changes the look of what's loaded, live
  slide included. For a song, custom slide or countdown it sets its own theme (or *Default*); for a Bible passage
  it sets the theme every passage uses; for a song whose service item has its own theme, that item's. *Edit themes…* opens the theme editor.
- **Output** (⌘⇧O): opens a borderless window covering the chosen display (pick it in the
  toolbar). On the operator's own screen it opens as a normal window. With more than one output
  (Settings → *Outputs*, below), ⌘⇧O and *Show output* show or hide all of them together. The right-hand pane
  shows what is live (a red dot marks *LIVE* while the audience sees it) and what is next, with
  *Previous* and *Next* buttons under it that work like the arrow keys, and where you are ("2 / 4").
  *Clear* (Esc) hides the text and keeps the
  background; *Black* (.) fades everything to black, and stays black while you move between
  slides until you press it again. *Clear*, *Black*, *Logo* and *Lock* keep their place and name:
  while on, each is filled (amber, black or white, blue, red); press it again to turn it off. In a
  narrow window the less urgent toolbar buttons show only their icons (hover for their names).

  *Logo* (L) shows your church's logo: pick a theme with the logo as its background in
  Settings → Outputs → *Logo theme*. Press L again, or show any slide, to leave it; your place
  in the song and the cued slide are kept. ⌘T opens *Quick text*: type a line and press Enter
  to show it at once in the default song theme (Esc cancels); it isn't saved, and the next
  slide or Esc takes it away. *Lock* (⌘L) locks the output: until you unlock it, nothing but
  *Black* changes what the audience sees, while you can still cue, load, search and edit.

  ⌘J opens *Messages*, for notices to the congregation ("Parent of child 42 please come to the
  nursery"). Pick a saved message or type one; a `{}` in it asks for the part to fill in (the
  child's number), then *Show* puts it in a band across the bottom (or top) of the output,
  over whatever is on screen. It stays up while you change slides or items, until you hide it
  (the *Message* pill in the toolbar, or ⌘J → *Hide message*), or after the minutes you set
  for *Auto-hide*. Save messages there (saving under a name you already used updates that
  one), delete them, and choose the position, text size and *Ticker* (the text scrolls across;
  it stands still with Reduce Motion). *Black* covers it, and the stage display tells the
  musicians *On screen: …*.

  The menu beside *Clear* hides one thing at a time: *Clear text* (Esc), *Clear background*
  (black behind the text, press again to bring the background back; showing the logo turns
  it off), *Hide message*, *Overlay* (shows or hides your corner image, chosen in
  Settings → Outputs → *Overlay*), and *Clear all* (⇧Esc: text, background, message and overlay
  at once; *Black* stays as it is). Esc then brings the text back. The overlay stays up while you
  change slides and never shows on the stage display or in the slide thumbnails.

  The display menu also has *Identify displays* (each display shows its number, and the names of
  the outputs on it, for 3 seconds)
  and *Show test pattern* (a grid, circles, grey steps, colour bars and the safe-area edges,
  for lining up the projector; Esc or the next slide takes it away). Each theme sets how its
  slides come in (Settings → Themes → Effects → *Transition*: Fade, Cut, Slide, Zoom, or Rise,
  line by line; *Preview* plays it) and how long that takes (*Length*; 0 is a hard cut). With
  Reduce Motion on, every style crossfades.

  If the projector disconnects (a loose cable, a power cycle), the output window closes at once,
  so it never lands on your own screen, and *Black* turns on. The toolbar shows *Projector
  disconnected*, and your place in the song or passage is kept. When the same display comes
  back (or, if you never picked one, any display other than yours), the output reopens on it,
  still black. Press . or *Black* when you want the audience to see it. Picking another
  display meanwhile opens the output there. A change of resolution, or waking the Mac, refits
  the output to its display. Any other output whose display disconnects closes and comes back
  when that display does, without turning anything black.
- **More outputs** (Settings → *Outputs*): add an output for an overflow room, a lobby TV or a
  livestream. Each has a name, an on/off switch, where it shows (a display, *Any free display*,
  or *Window, for screen capture*: an ordinary window whose picture stays 16:9 as you resize
  it) and a *look*. The first output is the one the toolbar's display menu sets, and the only
  one that turns black when its projector disconnects. A video's sound plays from the first
  output that is on and on a display; the others stay silent.

  A look decides how an output draws what is live: in the slide's own theme or another one, with
  the theme's background, black, a chroma-key colour (green, blue or magenta) or transparent
  (window outputs only), and with or without the text, media, message, overlay and captions.
  *Full* shows everything (the default), *Lower third on green* puts the words in the *Lower
  third* theme on green with captions, and *Text only* puts the words on black. *New look*
  copies any look for you to change, rename or delete. Black, Clear, Clear all, the logo, quick
  text, the test pattern and the lock act on every output; on a chroma-key or transparent look
  Black takes the words away and leaves the key colour, so the camera picture stays clean.
- **Streaming and OBS**: add an output with *Window, for screen capture* and a look such as
  *Lower third on green*, and turn on the outputs (⌘⇧O). In OBS add a *macOS Screen Capture*
  (or *Window Capture*) source, pick the Worship Badi window with the output's name, and add a
  *Chroma Key* filter to it with the key colour type set to the look's colour (Green by
  default); put it above your camera source. With a *Transparent* look you can skip the filter:
  the window's empty areas are see-through to the capture. If OBS shows them black instead, use
  a chroma-key look. Keep the window at the size you want to capture and not fully covered (macOS pauses drawing a
  window nobody can see). Worship
  Badi sends nothing over the network for this: OBS reads the window from macOS.
- **Stage display** (⌘⇧M): a plain black screen for the band and singers. It shows the slide
  on screen now in large white type, with its song and section (e.g. *Verse 2*), the slide
  coming next (what the NEXT preview shows) dimmed below it, the next service item (with its
  planned length), the time of day, a running countdown's time left and, when the loaded item
  has a planned length, its time left (amber in its last minute, red with the overtime past it). When you clear the text or go black, the band still
  sees the words, marked *CLEARED* or *BLACK*; the logo screen is marked *LOGO*; an audience
  message reads *On screen: …*. Nothing it does changes what the audience sees.

  Pick its display with the *Stage* menu in the toolbar, or *Off*. The display showing the
  audience output is listed but can't be picked. On another display the stage covers the whole
  screen; on your own screen it opens as a normal window, and closing that window turns it off.
  ⌘⇧M turns it off, or on, on a display that is neither yours nor the output's (else on yours).
  The choice is remembered: it comes back on its display at the next launch. If its display
  disconnects, the stage closes at once and reopens when the display comes back; it also steps
  aside, with a notice, if the audience output moves onto its display.

  The *Stage* menu also holds:
  - *Layout*: *Lyrics* (as above), *Lyrics, large* (only the slide on screen, as large as it
    fits), *Next up* (the slide now and the next one at the same size, for singers), *Timer*
    (a huge clock and the timers, for the pulpit) or *Chords* (the slide now and the next one
    with each chord in blue above the syllable it's played on; slides without chords look as in
    *Lyrics*). The choice is remembered. Only *Chords* shows chords.
  - *Transpose for the band*: *Down a semitone*, *Up a semitone* and *Reset* move the chords on
    the stage only (the header shows e.g. *Transpose +2*), for a capo or a singer's key. The song
    itself doesn't change, and it starts at none at each launch.
  - *Timers*: a *Service* and a *Sermon* timer that count up (12:34, then 1:02:03 past an hour);
    start, pause and reset them here. ⌘⇧T starts or pauses the sermon timer. Pick the *Sermon
    length* (30 minutes unless you change it): on the stage the sermon timer turns amber in the
    last 5 minutes and red past the length, then shows the overtime (+3:12). Running timers show
    beside the stage's clock and in the toolbar; clicking the toolbar readout starts or pauses
    the sermon timer. Timers start from zero at each launch.
  - *Stage message…*: type a message, or click a preset (*Repeat chorus*, *One more time*, *Wrap
    up*, *5 minutes*, *2 minutes*) to send it at once. It shows large in an amber banner on the
    stage only, flashing for 3 seconds (steady with Reduce Motion), until you clear it. The
    audience never sees it.
- **Sermon Listener** (⌘⇧L, or *Listen* in the toolbar; works while typing too): while the
  preacher speaks, the Bible references they say ("John three sixteen", "Romans 8:28", "First
  Corinthians thirteen four through seven") appear in the *Listen* tab, newest first, with the
  verse text from the Bible tab's translation and the words heard around it. Enter (the selected
  row, else the newest), a double click or *Load* loads the passage with the verse cued; nothing
  reaches the screen until you press Next. The same reference heard again within two minutes stays
  one row; *Clear queue* empties it. *Listen* in the toolbar turns red while it is on (its
  tooltip names the language); press ⌘⇧L or click it to stop. It is off at every launch and never
  starts by itself.
- **Captions** (⌘⇧C, the *Captions* switch in the Listen tab, ⌘K or `worshipbadi://captions`;
  works while typing too): the last lines of what the preacher says appear on the output and in
  the LIVE preview as they are spoken, older words scrolling off the top. Turning captions on
  starts listening if needed; stopping listening takes them down. They stay up across slides,
  Black covers them, the test pattern hides them, ⇧Esc (Clear all) takes them down (listening
  goes on) and the output lock applies to turning them on and off. With an audience message on
  the same edge they sit just above (or below) it. Captions are made by the Mac's speech
  recognizer, so they can be wrong; like the listener, nothing is recorded. Settings → Sermon
  Listener → *Captions* sets the lines (1–3), top or bottom, text size and background, and whether the stage
  display shows them too (off unless you turn it on). Off at every launch.

  Speech is recognized on this Mac only: audio never leaves it, and neither audio nor text is
  recorded. The first time, macOS asks to allow the microphone and speech recognition; if you
  said no, allow them in System Settings → Privacy & Security. Pick the language in Settings →
  *Sermon Listener*: the list shows the dictation languages installed under System
  Settings → Keyboard → Dictation that work offline (English variants on most Macs). A language
  without an offline model is refused, never sent to a server.
- **Settings** (⌘,, or the gear), on five pages: *General* (light or dark appearance, the interface language (System, English, Filipino, Español, Português (Brasil), 한국어 or Bahasa Indonesia; machine-translated, so wording may be rough), lines per song slide, CCLI licence number); *Outputs* (outputs and looks, the logo theme, the corner overlay's image,
  corner, size, margin and opacity); *Sermon Listener* (its language, how captions look); *Library* (the
  library's files and backups, the song usage report); and *Themes*. Changes show on the output straight away.
- **Library** (Settings → Library):
  - *Import…* adds songs from one or many files, or from every song file directly inside a
    folder you pick: plain text (the first line is the title; lines like `Verse 1`, `Chorus` or
    `Bridge:` start sections; chord sheets with chords above the words get them inline), CCLI
    SongSelect lyrics `.txt` (song number, writers and copyright come from the footer) and `.usr`
    files (also key and themes, as tags), OpenLyrics `.xml` (with its verse order and chords;
    verses in a second language become the song's translation),
    ChordPro (`.cho`, `.chordpro`, `.chopro`, `.pro`; chords are kept, tabs are dropped) and
    OpenSong files. OpenLP libraries keep their chords too.
  - It also reads other presentation apps' songs, with their title, writers, copyright, CCLI
    number and, where the app keeps one, the section order: an OpenLP library (`songs.sqlite`),
    an EasyWorship 6 or 7 library (pick `Songs.db`; `SongWords.db` must be in the same folder),
    ProPresenter 6 (`.pro6`) and 7 (`.pro`) presentations, and FreeShow `.show` files. PowerPoint
    `.pptx` and Word `.docx` files give their text, one song per file: a slide per slide (the file
    name is the title), or a Word document read like a text file. Pictures and formatting are
    left behind.
  - A song whose title and lyrics are already in the library is skipped, and files that can't be
    read are listed afterwards. *Import songs…* in an empty song list does the same.
  - *Find duplicates* lists songs that are probably one song imported twice (the same title or
    alternate title, ignoring case, accents, punctuation, a leading "The" and a bracketed "(Live)",
    or the same opening lines and mostly the same lyrics), most likely first, with each song's
    writers, key, first line, how often it was shown and the services using it. Pick the song to
    keep, compare the lyrics side by side, then *Merge…* shows what will happen before you
    confirm: the others' service items, song usage and named arrangements move to the kept song,
    its empty details are filled from them, and they are deleted. *Not duplicates* hides the group
    for good, until another song joins it.
  - *Export songs* saves every song in a folder you pick, for other software or a readable
    copy: *OpenLyrics…* writes `.xml` files, and importing them brings back the title, alternate
    title, writers, copyright, CCLI number, key, tempo, song book, tags, notes, order, lyrics,
    chords and translation. *ChordPro…* writes `.cho` chord sheets (title, writers, key, tempo, copyright, CCLI
    number, sections and chords; not the order) for the band's apps.
  - *Back up…* saves songs, Bibles, themes, settings and backgrounds in one `.zip` file.
  - *Restore…* checks a backup, then replaces the library with it and restarts. The library it
    replaces is kept in a `before-restore-…` folder next to `library.db`. Backups from a newer
    version of Worship Badi are refused. Theme backgrounds come back too, even on another Mac.
  - *Automatic backups* (off until you turn it on) saves a backup once a day into a folder you
    choose, when the app starts or while it stays open, named `Worship Badi backup <date
    time>.zip`. *Keep the last* (10 by default) deletes older automatic backups in that folder;
    nothing else there is touched. If the folder is missing (say, an unplugged drive) you get one
    warning and the app carries on.
  - *Inbox folder* (off until you choose one) watches a shared folder for service packages and
    song files; *Turn off* stops it. See **Inbox** above.
- **Song usage**: each song shown on the output is noted once per day. *Export…* under
  Settings → Library → *Song usage* saves them as a CSV file (date, title, author, CCLI song number,
  copyright) for your CCLI report.

### Keys

Help → *Keyboard Shortcuts* (⌘/) lists every key in the app, grouped, with a search field.
Keys with ⌘, and PgUp/PgDn (clickers send them), work while you type in a field; the others
only while nothing is being typed. On Windows (and later Linux) every ⌘ key is Ctrl, ⌥ is Alt
(⌘⇧O is Ctrl+Shift+O), and the app shows keys that way; there is no Ctrl+Q (close the window or
press Alt+F4), and keys for features that system lacks, such as the Sermon Listener, are absent.

| Key | Action |
| --- | --- |
| → ↓ Space · PgDn | next slide; on the last slide of a service item, load the next item |
| ← ↑ · PgUp | previous slide |
| Home / End | first / last slide |
| Esc | clear the text, press again to bring it back |
| ⇧Esc | clear all: text, background, message, overlay and captions (Black stays) |
| . | fade to black, background included; press again to bring it back |
| L | show the logo, press again to leave it |
| C B P T I E | next chorus, bridge, pre-chorus, tag, intro, ending |
| 1–9 | verse n |
| + | add the next verse to the passage on screen |
| ] / [ | load the next / previous service item, first slide cued |
| ⌥↑ / ⌥↓ | move the selected service item up / down |
| Enter | Service tab: load the selected item, first slide cued |
| Enter | Listen tab: load the selected (else newest) reference, verse cued |
| Backspace / Delete | Service tab: remove the selected item (Undo in the notice) |
| ⌘⇧O | show or hide every output that is on |
| ⌘⇧M | turn the stage display on or off |
| ⌘K | command palette |
| ⌘⇧T | start or pause the sermon timer |
| ⌘T | quick text: show a line typed now |
| ⌘L | lock or unlock the output |
| ⌘J | messages for the audience |
| ⌘P | print a run sheet or lyric sheets, or save them as a PDF |
| ⌘⇧L | start or stop the Sermon Listener |
| ⌘⇧C | captions of the sermon on the output, on or off |
| ⌘F | jump to the search box |
| ⌘1 ⌘2 ⌘3 | Songs, Bible, Service |
| ⌘N / ⌘S | new song / save the song |
| ⌘, | Settings; ⌘W closes it |
| ⌘/ | keyboard shortcuts |
| ⌘Q | quit |

### Command URLs

The app answers `worshipbadi://` links, so a Stream Deck, a macOS Shortcut or a script can
drive it: in Stream Deck use a *Website* action with the URL (untick *GET request in
background* if your version shows it), in Shortcuts an *Open URLs* action, in Terminal
`open worshipbadi://next` (on Windows, `start worshipbadi://next`). Only the app installed from
`scripts/bundle.sh` (the `.app`) or the Windows installer registers the scheme; `cargo run` does
not receive clicked links, but takes one as an argument: `cargo run -- worshipbadi://next`.

| URL | Does |
| --- | --- |
| `worshipbadi://next`, `previous`, `first`, `last` | slide controls, like → ← Home End |
| `worshipbadi://clear`, `black` | clear the text / fade to black, again to bring it back |
| `worshipbadi://output`, `stage` | show or hide the output / the stage display |
| `worshipbadi://logo`, `lock` | show or leave the logo screen / lock or unlock the output, like L and ⌘L |
| `worshipbadi://message/hide` | hide the audience message |
| `worshipbadi://overlay` | show or hide the corner overlay |
| `worshipbadi://clearall` | clear text, background, message, overlay and captions, like ⇧Esc |
| `worshipbadi://captions` | turn captions of the sermon on or off, like ⌘⇧C |
| `worshipbadi://item/next`, `item/previous` | load the next / previous service item, cued |
| `worshipbadi://item/3` | load service item 3, cued |
| `worshipbadi://song/Amazing%20Grace` | load a song by title (or by its number in the library), cued |
| `worshipbadi://bible/John%203:16` | load a passage in the Bible tab's translation, cued |

Case and a trailing `/` don't matter; spaces are written `%20`. A link the app doesn't
understand is noted in `errors.log` and does nothing.

## Diagnostics

Worship Badi sends nothing anywhere; the Sermon Listener recognizes speech on this Mac and
keeps no audio or text. Crashes are written to `crash.log` and errors to
`errors.log`, next to `library.db`. Attach them to a bug report if you like. A log over 1 MB
is renamed to `.log.old` at the next launch.

## License

[MIT](LICENSE)
