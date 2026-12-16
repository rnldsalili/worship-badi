<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.png">
    <img src="assets/logo/logo-light.png" alt="Worship Badi" height="72">
  </picture>
</h1>

**Worship Badi puts song lyrics and Bible verses on the projector during a church service.**

It is a free, cross-platform app for **macOS, Windows and Linux**, made for volunteers: you find a song
or a verse, press a key, and the room sees it. It works without the internet, needs no account and
never connects to the internet. Built with Rust and [GPUI](https://gpui-kit.com).

![The Worship Badi window during the song Amazing Grace: the service order on the left, the song's slides in the middle with verse 2 marked Live, and the live and next slides on the right.](site/public/img/operator-service-1280.f9f00f3c.webp)

## Contents

- [What it does](#what-it-does)
- [Install](#install)
- [Your first service](#your-first-service)
- [User guide](#user-guide)
  - [Songs](#songs) · [Bible](#bible) · [Service](#service) · [Media](#media)
  - [Service packages](#service-packages) · [Inbox](#inbox) · [Drag and drop](#drag-and-drop)
  - [Command palette](#command-palette) · [Print](#print) · [Slides and themes](#slides-and-themes)
  - [Output](#output) · [More outputs](#more-outputs) · [Streaming and OBS](#streaming-and-obs)
  - [Stage display](#stage-display) · [Wireless stage display](#wireless-stage-display) · [Phone remote](#phone-remote)
  - [Sermon Listener](#sermon-listener) · [Captions](#captions)
  - [Settings](#settings) · [Library](#library) · [Song usage](#song-usage)
- [Keys](#keys)
- [Command URLs](#command-urls)
- [Report a problem](#report-a-problem)
- [Privacy and diagnostics](#privacy-and-diagnostics)
- [For developers](#for-developers)
- [License](#license)

## What it does

- **Songs** with sections, chords for the band, a translation under each line, and a fast search.
- **Bible** passages: type `jn 3:16` and press Enter. Import your own translations.
- **Service** planning: put songs, passages, countdowns and custom slides in order ahead of time.
- **Media**: pictures, videos, audio and PDFs as slides.
- **Several screens**: the audience output, a stage display for the band, extra outputs for a
  lobby TV or a livestream (lower third, green screen).
- **Sermon Listener**: hears the Bible references the preacher says and queues them for you.
  It can also show live captions. Mac only.
- **Live controls**: clear, black, logo, lock, quick text and messages to the audience.
- **Imports** from ProPresenter, EasyWorship, OpenLP, FreeShow, SongSelect, OpenLyrics, ChordPro,
  PowerPoint and Word.

Worship Badi comes with no songs and no Bible text. You bring your own.

## Install

Download the file for your system from the
[latest release](https://github.com/rnldsalili/worship-badi/releases/latest).

### Mac

1. Open `Worship-Badi-<version>-macos-universal.dmg`.
2. Drag *Worship Badi* to *Applications*.

It needs macOS 12 or later.

**If macOS warns the first time you open it** (this happens when the build wasn't signed with a
Developer ID): right-click the app → *Open*, or go to *System Settings → Privacy & Security →
Open Anyway*.

**To update:** quit the app and replace it in *Applications* with the new one. Your library and
logs stay where they are. There is no auto-update, so nothing can interrupt a live service.

### Windows

1. Download `Worship-Badi-<version>-x64-setup.exe` and open it. If the browser holds the file back,
   choose *Keep*.
2. Windows shows *Windows protected your PC*, because the app isn't signed. Click *More info*, then
   *Run anyway*. This comes back with every new version.
3. Follow the installer. It needs no administrator password.

It needs 64-bit Windows 10 or later. A PC with *Smart App Control* on may refuse unsigned apps.

**To update,** run the new installer over the old version. Updating or uninstalling never removes your
library, media, backups or logs in `%LOCALAPPDATA%\worship-badi`.

### Linux

There are two kinds of package, each for 64-bit PCs (x86_64) and ARM computers (arm64):

- **Debian 12, Ubuntu 22.04, Linux Mint 21, LMDE 6 or later:** open
  `Worship-Badi-<version>-amd64.deb` (or `-arm64.deb`) with your software installer, or run
  `sudo apt install ./Worship-Badi-<version>-amd64.deb`. It brings what the app uses: the Vulkan
  driver, GStreamer for video and audio, Poppler's tools for PDF slides, and the file dialogs.
  Remove it with `sudo apt remove worship-badi`.
- **Other distributions** (glibc 2.35 or later): unpack
  `Worship-Badi-<version>-linux-x86_64.tar.gz` (or `-arm64`) and run `./install.sh` in its folder.
  It installs for you only, without root, and lists anything your system still lacks; its
  `README.txt` names the packages. Remove it with `worship-badi-uninstall`.

Both add Worship Badi to your app menu and make `worshipbadi://` links open it. **To update,**
install the new package the same way. Removing the app never removes your library, media,
backups or logs in `~/.local/share/worship-badi/`.

## Your first service

Three words you will see everywhere:

| Word | Means |
| --- | --- |
| **Load** | Open a song, passage or other item so you can see its slides. Nothing goes on screen yet. |
| **Cued** | The slide that the next press of *Next* will show. Loading cues the first slide. |
| **Live** | What the audience sees right now. |

Nothing goes live on its own. You always press a key or click a slide.

This guide writes keys the Mac way. On Windows and Linux, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift, so ⌘⇧O
is Ctrl+Shift+O.

1. **Add your songs.** Open *Songs* (⌘1) and press ⌘N to type one, or bring in the ones you
   already have with *Settings → Library → Import…* ([formats](#import-songs)).
2. **Add a Bible.** Open *Bible* (⌘2), open the translation menu and choose *Import Bible…*
   ([formats](#bible)).
3. **Plan the service.** Right-click a song → *Add to service*. For a passage, look it up and
   press *Add to service* above its slides. Open *Service* (⌘3) to see the order and drag items
   into place.
4. **Open the output.** Pick the projector in the toolbar's display menu, then press ⌘⇧O.
5. **Run it.** Double-click the first item to load it. Press → or Space to show the first slide,
   and again for each next slide. At the end of an item, the same key loads the next one.
6. **When you need the screen empty:** Esc hides the words, `.` fades to black. Press the same
   key again to come back.

The window has three parts. On the left are the tabs (*Songs*, *Bible*, *Service*, *Listen*,
*Media*). In the middle are the slides of what you loaded. On the right you see what is *LIVE*
and what is *NEXT*.

## User guide

### Songs

Open the *Songs* tab with ⌘1.

#### Write a song

Press ⌘N or *+* for a new song. The editor's *Lyrics* tab holds the title, writers and lyrics;
*Details* holds the rest. ⌘S saves.

```
[Verse 1]
Amazing grace, how sweet the sound
That saved a wretch like me

I once was lost, but now am found
Was blind, but now I see

[Chorus]
…
```

- `[Verse 1]`, `[Chorus]`, `[Bridge]`… start a section.
- A blank line starts a new slide.
- *Order* (for example `V1 C V2 C B C`) repeats sections. Sections left out of it are skipped.
- Copyright and the CCLI song number go in the footer of the first slide.
- *Theme* picks the song's look. *Default* follows the default song theme. The preview beside
  the editor shows each slide in that theme.

In *Details* a song can also keep:

- its key and tempo
- tags (comma-separated)
- song book and number
- an alternate title
- notes for you (never shown on the output)
- its own *Lines per slide* (*Default* follows Settings)

#### Chords

Chords are for the band. The audience never sees them.

- Write a chord before the syllable it is played on:
  `[G]Amazing [G7]grace, how [C]sweet the [G]sound`. It can go mid-word: `glo[D]ry`.
- A line of only chords (`[G] [C] [D]`) is a chord line. It is never shown to the audience, and
  *Lines per slide* counts only sung lines.
- A bracket alone on its line (`[Chorus]`, even `[C]`) still starts a section.
- *Transpose* − / + beside *Key* moves every chord a semitone, and the key with them. Chords are
  spelled with flats in F, B♭, E♭, A♭, D♭, G♭ and their minors. Save to keep the change.

#### Clean up pasted lyrics

*Clean up* above the lyrics tidies text you pasted from somewhere else:

- Headings like `VERSE 1:` or `Pre-Chorus` become `[Verse 1]` markers.
- Chords written on their own line above the words move inline (`[G]Amazing [C]grace`).
- A CCLI or © footer at the end fills the empty writers, copyright and CCLI fields.
- Extra blank lines and spaces go.

A note says what changed. *Revert* (or ⌘Z in the lyrics) undoes it.

#### Arrangements

A song can have named arrangements ("Short", "Christmas") beside its default order.

- Pick one in *Arrangement*, next to *Order*, to edit it. Add, rename or delete one there too.
- *New arrangement…* starts from the order you are editing.
- Loading a song from *Songs* always plays its default order. A song in a service can play a
  named one ([Options for one service](#options-for-one-service)).

#### Translation

The *Translation* switch above the lyrics opens a second box for the song in another language.
Use the same section markers in it.

- Each translated line shows under the matching lyric line of that section, smaller and in
  italics (the theme's *Translation* settings).
- *Lines per slide* counts a line and its translation as one.
- A section the translation lacks shows alone.
- Loading a song from *Songs* shows its translation. A song in a service can hide it
  (right-click → *Translation*).

#### Find a song

Type in the search box, move with ↑/↓ and press Enter to cue a song.

- Every word you type matches the start of a word in the title, alternate title, writers, tags,
  song book number, lyrics or translation. Case and accents are ignored. Title matches come first.
- Each song in the list shows its key and the day it was last shown.
- Click a tag above the list to see only songs with it. Click it again to clear it.
- Right-click a song to add it to the service, edit it or delete it.

### Bible

Open the *Bible* tab with ⌘2.

**Import a translation.** Choose *Import Bible…* in the translation menu. It reads Zefania, OSIS,
Beblia (Holy-Bible-XML-Format) and OpenSong XML Bibles.

**Look up a passage.** Type a reference and press Enter, or click a book and chapter.

| You type | It finds |
| --- | --- |
| `John 3:16` | one verse |
| `jn 3:16-18` | verses 16 to 18 |
| `ps 23` | Psalm 23 |
| `1 cor 13:4-` | verse 4 to the end of the chapter |

The whole chapter loads as slides, with the verse you asked for cued. A verse range shares
slides where it fits.

**Search the text.** Anything that isn't a reference searches the text. Every word matches the
start of a word, case and accents are ignored, and verses with the exact phrase come first.

**Show two translations.** With two or more translations installed, *Second translation* beside
the translation menu shows another one under each verse. The caption names both. It applies to
what you look up next, and to the loaded passage from its next slide. A passage added to the
service keeps it.

### Service

Open the *Service* tab with ⌘3. Here you plan a service order ahead of time.

#### Create and manage services

The service's name is its title. Double-click it (or choose *Rename…* in the menu beside it) to
rename; Enter keeps the name, Esc goes back.

The menu beside the name:

- lists services by date: coming up first (nearest first), then past ones, then undated
- opens another service
- starts a new one (named and dated today)
- duplicates this one, to reuse last week's order (the copy is dated today)
- sets its date (*Set date…*) and start time (*Set start time…*)
- checks it (*Check service…*, [below](#check-service))
- deletes it

The open service is remembered. If its date has passed when you start the app and another
service is coming up, that one opens instead, and a notice says so.

#### Add items

- **From Songs or Bible:** right-click a song, a verse in the search results, or a chapter. The
  item goes after the selected item.
- **What is loaded now:** press *Add to service* in the slide header.
- **With *+* in the Service tab:** go to Songs or Bible to find one, or add one of these:

| Item | What it is |
| --- | --- |
| Custom slide | A name (shown only in the service list), text where a blank line starts a slide, and a theme. Leave the text empty to show only the theme's image or video. |
| Countdown | A caption, and either *For* a number of minutes or *Until* a time of day. It starts when you show it and stops at 0:00. A time that has already passed shows 0:00. |
| Header | A divider such as "Worship" or "Word". It is never loaded, numbered or stepped onto. Double-click renames it. |

A notice says where the new item went.

Any item can carry a **note** for you (right-click → *Note…*, or in the custom slide and
countdown editor). A note icon shows it on hover. It never reaches the output.

#### Options for one service

A song in the service can differ from the song in your library, for this service only. It can
play one of its named arrangements, in another theme, with other lines per slide, or without
its translation.

- Right-click it → *Arrangement*, *Theme*, *Lines per slide* or *Translation*.
- Or choose *Options for this service…* for all of them, with a preview.

Small badges on the row show what was changed (hover for details). The song itself, and loading
it from *Songs*, stay as they were. If the song later loses that arrangement, the item plays its
default order and *Check service…* says so.

#### Run the service

- Click an item to select it. Double-click it or press Enter to load it with its first slide
  cued.
- `]` and `[` load the next and previous item, counted from the last one you loaded from the
  service, even if you loaded a song from *Songs* in between.
- *Next* on the last slide of an item loads the following item, so one more press shows it.
  Nothing goes live on its own.
- On an item's last slide, the *NEXT* preview already shows the following item's first slide.
- A passage keeps its own translation; the Bible tab keeps yours.

What the list tells you:

- Items are numbered, and the ones already done are dimmed. The header shows "Item 3 of 9".
- An item is marked *Live* while on screen, *Loaded* when loaded, and *Up next* for what `]`
  loads when you have loaded something else.
- A deleted song or a removed translation shows as unavailable.

Editing during a service is safe. Saving never changes what the next press shows while a slide
is on screen: an edited loaded item updates in place, and a new one is only selected. A
countdown keeps running when you load it again; *Restart* (in the slide header) starts a *For*
countdown over.

#### Reorder, edit and remove

- Drag items to reorder them, or use the arrows under the list (⌥↑/⌥↓).
- The right-click menu also has Move to top/bottom, Load, Edit and Remove.
- The pencil edits a song, custom slide or countdown.
- × (or Backspace) takes the item out of the service. *Undo* is in the notice.

#### Timing

Give items a planned length (right-click → *Length…*) and give the service a start time. Then:

- Each row shows when it should start and how long it takes (for example *10:05 · 5 min*).
- The line under the title shows the planned start, end and total.
- Headers take as long as their items. An item without a length counts as taking none.
- Once the service has started (an item loaded at or after its start time, on its day), that
  line says whether you are on time, behind or ahead. It compares when you loaded the last item
  with when it was planned.

#### Check service

*Check service…* lists what would go wrong, before it does. Each line's button selects the item
and opens its editor.

Problems:

- deleted songs
- removed translations (also a passage's second translation)
- song orders with problems
- arrangements a song no longer has
- missing background files
- media files deleted from the media bin, or missing
- empty custom slides without an image or video
- *Until* countdowns already past on the service day

Warnings:

- songs without a CCLI number or copyright
- items without a length when others have one

### Media

The *Media* tab is the fifth tab. It holds pictures, videos, audio and PDFs.

- **Add files** with *+* or by dropping them on the window. They are copied into the library.
- **Find files** by name. Each one shows a thumbnail and its length or page count.
- **Load** one with a click (first slide cued). ⌘-click several and *Load* or *Add to service*
  them as one slide show.
- **Right-click** for *Add to service* and *Delete…*. A file that a theme or service still uses
  is kept, and the notice says where.

How each kind plays:

| File | On the output |
| --- | --- |
| Picture | One slide. |
| PDF | One slide per page. |
| Video | One slide that plays full screen. Its sound plays on the output only. *Black* silences it. |
| Audio | Nothing on screen. Showing it starts it in the background, with play/pause, stop, position and volume under the previews. It plays on until you stop it. |

The menu in the slide header sets:

- *Letterbox* (the default) or *Fill the screen*
- a slide show that moves on by itself every 5 to 30 seconds and loops until you show something
  else
- *Play again at the end*, for video and audio

The time left shows under the *LIVE* preview and on the stage display, which shows the file's
name instead of words.

### Service packages

A service package is one `.wbservice` file with everything a service needs. Plan at home, send
the file, and the operator gets it all.

**Export:** *Export service…* in the services menu saves the open service, named after the
service and its date. The file holds its songs, themes, background pictures and videos, media
files, and the text of its Bible passages.

**Import:** *Import service…* (also in an empty Service tab), or drop the file on the window. It
is added as a new service with its date and opened. Nothing goes on screen. A notice says what
was added.

- Songs already in the library (same title and lyrics) are reused.
- A theme that looks the same is reused. One with the same name but another look comes in as
  `<name> (imported)`.
- A passage whose translation isn't installed becomes a custom slide with its verses.
- A file from a newer version imports what this version understands, and the notice says so.

### Inbox

The inbox watches a shared folder, so services and songs sent to you show up in the app.

1. Choose a folder in *Settings → Library → Inbox folder*. Use one shared with iCloud Drive,
   Dropbox or Syncthing.
2. New service packages and song files in it appear in the *Inbox* menu in the toolbar, with a
   count. Files in folders inside it are not looked at.
3. Import or dismiss each one. It is not offered again.

The folder is checked at launch, every 2 minutes, and with *Check inbox*. Worship Badi never
deletes, moves or changes anything in that folder. If the folder is missing you get one warning
and the app carries on.

### Drag and drop

Drop files from Finder, File Explorer or your file manager onto the window to import them.

| You drop | What happens |
| --- | --- |
| Song files, song folders, other apps' song libraries | The same import as *Settings → Library*. Songs already here are skipped; unreadable files are listed. |
| A Bible XML file | Imported like *Import…* in the translation menu. |
| A `.wbservice` file | Imported like *Import service…*. |
| Pictures, videos, audio, PDFs | Added to the media bin. |
| Anything else | Left alone, with a notice naming it. |

### Command palette

Press ⌘K (it works while typing too) for one search over everything:

- songs
- Bible passages
- the open service's items
- actions, each with its key: Black, Clear, logo, quick text, output lock, test pattern,
  identify displays, output, stage display, sermon timer, Sermon Listener, next/previous item,
  new song, print, Settings, the tabs, messages, hide message, overlay, clear background, clear
  all, keyboard shortcuts

Type a title, a reference (`jn 3:16`) or words from a verse. ↑/↓ and Enter load it with its
first slide cued, so nothing reaches the screen until you press *Next*. Esc clears what you
typed, then closes the palette.

### Print

Press ⌘P, or choose *Print…* in the services menu. You can print:

- **The run sheet** of the open service: its name and date, the items numbered as in the list
  with headers as dividers, each song's writers, key, tempo and order, the passage, countdown or
  custom slide, and your notes in italics.
- **Lyric sheets** for every song in the service.
- **One song:** the song loaded or being edited. Lyrics are in the song's order, without chords,
  with its copyright and CCLI line.

Pick A4 or US Letter (the default follows your region), margins, text size, one or two columns
for lyrics, and whether each song starts a page. Your choices are remembered.

*Open in Preview* (*Open in PDF viewer* on Windows and Linux) opens the PDF there, where you print
it. *Save PDF…* saves it.

### Slides and themes

**Slides.** The toggle in the slide header switches between a text list and thumbnails, each
slide drawn as it will look on the output. Click a slide to show it.

**Themes.** The theme menu in the slide header changes the look of what is loaded, the live
slide included. What it sets depends on what is loaded:

| Loaded | The menu sets |
| --- | --- |
| A song, custom slide or countdown | its own theme (or *Default*) |
| A Bible passage | the theme every passage uses |
| A song whose service item has its own theme | that item's theme |

*Edit themes…* opens the theme editor.

**Text size.** *Largest size* (*Settings → Themes → Text*) is a limit: text shrinks below it when
a slide's lines are long or many. Each slide of a song is sized on its own, as large as it fits.
Turn on *One size per song* to keep the text from changing size between slides: they all take the
smallest size any of them needs. To make a slide's text larger, break its longest line in two.

### Output

The output is what the audience sees.

#### Open it

Pick the display in the toolbar, then press ⌘⇧O. A borderless window covers that display. On
your own screen it opens as a normal window. With more than one output
([More outputs](#more-outputs)), ⌘⇧O and *Show output* show or hide all of them together.

On some Linux desktops (GNOME, and any X11 session) the app can't put a window on a display
itself, and says so when you show the output. The output then opens as a window with a bar
across its top naming the display it is for: drag it there by the bar, then click *Fill screen*
(or double-click it, or press F11). Esc, F11 or a double-click in it makes it a window again.
Your keys keep driving the slides. Hiding and showing the output opens the windows afresh, so
during a service use *Black* or *Clear* instead. The stage display works the same way.

The right-hand pane shows what is live and what is next. A red dot marks *LIVE* while the
audience sees it. Under it are *Previous* and *Next* buttons that work like the arrow keys, and
where you are ("2 / 4").

#### Clear, Black, Logo and Lock

| Button | Key | What it does |
| --- | --- | --- |
| *Clear* | Esc | Hides the text and keeps the background. |
| *Black* | `.` | Fades everything to black. It stays black while you move between slides, until you press it again. |
| *Logo* | L | Shows your church's logo. Press L again, or show any slide, to leave it. Your place in the song and the cued slide are kept. |
| *Lock* | ⌘L | Locks the output. Until you unlock it, nothing but *Black* changes what the audience sees. You can still cue, load, search and edit. |

These four buttons keep their place and name. While one is on, it is filled (amber, black or
white, blue, red). Press it again to turn it off. In a narrow window the less urgent toolbar
buttons show only their icons; hover for their names.

To set the logo, pick a theme with the logo as its background in *Settings → Outputs → Logo
theme*.

#### Quick text

⌘T opens *Quick text*. Type a line and press Enter to show it at once in the default song theme
(Esc cancels). It isn't saved, and the next slide or Esc takes it away.

#### Messages to the audience

⌘J opens *Messages*, for notices such as "Parent of child 42 please come to the nursery".

1. Pick a saved message or type one. A `{}` in it asks for the part to fill in (the child's
   number).
2. *Show* puts it in a band across the bottom (or top) of the output, over whatever is on screen.
3. It stays up while you change slides or items, until you hide it (the *Message* pill in the
   toolbar, or ⌘J → *Hide message*), or after the minutes you set for *Auto-hide*.

In the same dialog you can save messages (saving under a name you already used updates that
one), delete them, and choose the position, text size and *Ticker*. With *Ticker* the text
scrolls across; it stands still with Reduce Motion.

*Black* covers the message. The stage display tells the musicians *On screen: …*.

#### Hide one thing at a time

The menu beside *Clear*:

| Item | Does |
| --- | --- |
| *Clear text* (Esc) | Hides the words. Esc again brings them back. |
| *Clear background* | Puts black behind the text. Press again to bring the background back. Showing the logo turns it off. |
| *Hide message* | Hides the audience message. |
| *Overlay* | Shows or hides your corner image, chosen in *Settings → Outputs → Overlay*. |
| *Clear all* (⇧Esc) | Text, background, message and overlay at once. *Black* stays as it is. Esc then brings the text back. |

The overlay stays up while you change slides. It never shows on the stage display or in the
slide thumbnails.

#### Set up the projector

The display menu also has:

- *Identify displays*: each display shows its number, and the names of the outputs on it, for
  3 seconds. Where the app can't place windows (see [Open it](#open-it)) a notice says so
  instead, and the display menus name each display by its size.
- *Show test pattern*: a grid, circles, grey steps, colour bars and the safe-area edges, for
  lining up the projector. Esc or the next slide takes it away.

#### Transitions

Each theme sets how its slides come in (*Settings → Themes → Effects → Transition*): Fade, Cut,
Slide, Zoom, or Rise, line by line. *Preview* plays it. *Length* sets how long it takes; 0 is a
hard cut. With Reduce Motion on, every style crossfades.

#### If the projector disconnects

A loose cable or a power cycle is handled for you:

1. The output window closes at once, so it never lands on your own screen, and *Black* turns on.
2. The toolbar shows *Projector disconnected*. Your place in the song or passage is kept.
3. When the same display comes back (or, if you never picked one, any display other than
   yours), the output reopens on it, still black.
4. Press `.` or *Black* when you want the audience to see it.

Where you place the output yourself ([Open it](#open-it)), it comes back as a window, still
black: drag it onto the projector and click *Fill screen* again. On X11 the app isn't told about
a projector unplugged, so none of this happens there.

Picking another display meanwhile opens the output there. A change of resolution, or waking the
computer, refits the output to its display. Any other output whose display disconnects closes and
comes back when that display does, without turning anything black.

### More outputs

Add an output for an overflow room, a lobby TV or a livestream in *Settings → Outputs*. Each
output has:

- a name
- an on/off switch
- where it shows: a display, *Any free display*, or *Window, for screen capture* (an ordinary
  window whose picture stays 16:9 as you resize it)
- a *look*

The first output is the one the toolbar's display menu sets, and the only one that turns black
when its projector disconnects. A video's sound plays from the first output that is on and on a
display; the others stay silent.

#### Looks

A look decides how an output draws what is live:

- in the slide's own theme or another one
- with the theme's background, black, a chroma-key colour (green, blue or magenta) or
  transparent (window outputs only)
- with or without the text, media, message, overlay and captions

| Built-in look | Shows |
| --- | --- |
| *Full* (the default) | Everything. |
| *Lower third on green* | The words in the *Lower third* theme on green, with captions. |
| *Text only* | The words on black. |

*New look* copies any look for you to change, rename or delete.

Black, Clear, Clear all, the logo, quick text, the test pattern and the lock act on every
output. On a chroma-key or transparent look, Black takes the words away and leaves the key
colour, so the camera picture stays clean.

### Streaming and OBS

To put lyrics over your camera picture in OBS:

1. In *Settings → Outputs*, add an output with *Window, for screen capture* and a look such as
   *Lower third on green*.
2. Turn on the outputs (⌘⇧O).
3. In OBS, add a *Window Capture* source (on a Mac, *macOS Screen Capture* works too) and pick the
   Worship Badi window with the output's name.
4. Add a *Chroma Key* filter to it, with the key colour type set to the look's colour (Green by
   default).
5. Put it above your camera source.

With a *Transparent* look you can skip the filter: the window's empty areas are see-through to
the capture. If OBS shows them black instead, use a chroma-key look.

Keep the window at the size you want to capture, and not fully covered (macOS pauses drawing a
window nobody can see). Worship Badi sends nothing over the network for this: OBS reads the
window from your computer.

### Stage display

The stage display (⌘⇧M) is a plain black screen for the band and singers. Nothing it does
changes what the audience sees.

It shows:

- the slide on screen now, in large white type, with its song and section (for example
  *Verse 2*)
- the slide coming next (what the *NEXT* preview shows), dimmed below it
- the next service item, with its planned length
- the time of day
- a running countdown's time left
- the loaded item's time left, when it has a planned length (amber in its last minute, red with
  the overtime past it)

When you clear the text or go black, the band still sees the words, marked *CLEARED* or
*BLACK*. The logo screen is marked *LOGO*. An audience message reads *On screen: …*.

#### Choose its display

- Pick its display with the *Stage* menu in the toolbar, or *Off*. The display showing the
  audience output is listed but can't be picked.
- On another display the stage covers the whole screen. On your own screen it opens as a normal
  window, and closing that window turns it off.
- ⌘⇧M turns it off, or on. It turns on on a display that is neither yours nor the output's, or
  on yours if there is no such display.
- The choice is remembered: it comes back on its display at the next launch.
- If its display disconnects, the stage closes at once and reopens when the display comes back.
  It also steps aside, with a notice, if the audience output moves onto its display.

#### Layouts

*Stage → Layout*. The choice is remembered. Only *Chords* shows chords.

| Layout | Shows |
| --- | --- |
| *Lyrics* | Everything listed above. |
| *Lyrics, large* | Only the slide on screen, as large as it fits. |
| *Next up* | The slide now and the next one at the same size, for singers. |
| *Timer* | A huge clock and the timers, for the pulpit. |
| *Chords* | The slide now and the next one, with each chord in blue above the syllable it is played on. Slides without chords look as in *Lyrics*. |

#### Transpose for the band

*Stage → Transpose for the band*: *Down a semitone*, *Up a semitone* and *Reset* move the chords
on the stage only, for a capo or a singer's key. The header shows, for example, *Transpose +2*.
The song itself doesn't change, and the transpose starts at none at each launch.

#### Timers

*Stage → Timers* has a *Service* and a *Sermon* timer. Both count up (12:34, then 1:02:03 past
an hour). Start, pause and reset them there.

- ⌘⇧T starts or pauses the sermon timer. So does clicking the timer readout in the toolbar.
- Pick the *Sermon length* (30 minutes unless you change it). On the stage the sermon timer
  turns amber in the last 5 minutes and red past the length, then shows the overtime (+3:12).
- Running timers show beside the stage's clock and in the toolbar.
- Timers start from zero at each launch.

#### Stage message

*Stage → Stage message…*: type a message, or click a preset (*Repeat chorus*, *One more time*,
*Wrap up*, *5 minutes*, *2 minutes*) to send it at once. It shows large in an amber banner on
the stage only, flashing for 3 seconds (steady with Reduce Motion), until you clear it. The
audience never sees it.

### Wireless stage display

A TV, tablet or phone can show the stage display in its web browser, with no cable and nothing
to install. It shows the same layout, slides, timers and message as the stage display.

1. Open *Connect a phone or screen* from ⌘K or *Settings → Remote* (on a Mac, also the app menu),
   and click *Turn on*.
2. On the device, scan the code with its camera, or type the address shown (for example
   `192.168.1.20`) into its browser. On a Mac, `name.local` works too and keeps working when the
   address changes.
3. The device must be on the same Wi-Fi as this computer. The dialog counts the screens connected.

- The first time, the computer may ask whether Worship Badi may accept incoming connections:
  allow it, or screens can't connect.
- On a tablet or phone used as a stage screen, turn off auto-lock so its screen stays on. Use its
  *Full screen* button where the browser has one.
- If the computer goes to sleep or the app quits, the screen shows *Reconnecting…* and catches up
  by itself when the app is back.
- It is off until you turn it on, and nothing goes to the internet: the app only answers the
  devices on your network. The port is under *Settings → Remote → Advanced*; leave it empty
  unless another program needs the same one.

### Phone remote

A phone can run the slides from anywhere in the room: a volunteer at the back, the worship leader
on stage. It uses the phone's web browser; there is nothing to install.

1. Open *Connect a phone or screen* (⌘K or *Settings → Remote*) and click *Turn on*.
2. Scan the **Phone remote** code with the phone's camera and open the link. That's all: the
   phone is signed in and remembers it, also after the computer restarts.
3. Without the code, open the address shown with `/remote` after it (for example
   `192.168.1.20/remote`) and type the six-digit PIN from *Settings → Remote*.

- **Live** shows what is on screen and what comes next, with *Black*, *Clear* and
  *Logo*. Tap a slide to show it. The big *Next* and *Previous* at the bottom work from every
  tab.
- **Service** lists the service. Tap an item to load it (nothing shows until *Next*). *Change
  order* gives arrows to move items and × to remove one; *Undo* brings it back. The computer shows
  what a phone changed.
- **Bible** finds a passage: type a reference such as `jn 3:16`, `ps 23` or `1 cor 13:4-` (no
  colon needed: `jn 3 16` works too), or words such as `the lord is my shepherd`. Or tap *Books*,
  then a book, a chapter and a verse. Each result has three buttons: *Load* gets it ready on the
  computer (the next *Next* shows it), *Show* puts it on screen at once, and *Add* puts it at the
  end of the service. While a passage is up, *+ verse* adds the next verse to the screen and *All
  verses* opens its verses on the Live tab. The translation's name at the top switches the
  translation, on the computer too.
- Passages you used stay at the top of the Bible tab on that phone. Tap the star to pin one, so a
  preacher can line up the sermon's verses beforehand without changing anything on the computer.
- **Songs** searches the song library (an empty search lists the songs). Tap a song for *Load*,
  *Show* (its first slide on screen) and *Add* (to the end of the service); after *Load* or *Show*
  the Live tab opens, so you can tap straight to the chorus.
- **Tools** has the sermon and service timers (*Start*, *Pause*, and a small *Reset* under the
  time); they are the same timers as the computer's *Stage* menu, so the stage display follows.
  *Message to the stage* sends a short note only the band and preacher see: type it and tap
  *Send*, or tap a ready-made one such as *Wrap up*; *Clear* takes it down. *On the screen* turns
  the overlay and, on a Mac, captions on and off. *Themes* picks which theme the loaded service
  item uses (a song item, custom slide or countdown, only in this service), and the theme for
  songs and for Bible passages.
- The phone can choose among the themes you already have, but it can't change how a theme looks,
  edit songs (a song's own theme included) or change any other setting. When you lock the output
  (⌘L) everything the audience would see greys out and does nothing, the theme pickers too;
  timers and stage messages still work. If a
  song or slide has unsaved edits, the computer asks about them first and the phone says so.
- The phone must be on the same Wi-Fi as the computer. If it says *Can't reach the computer*,
  check that first.
- *New PIN* in *Settings → Remote* signs every phone out; they then scan the new code or type the
  new PIN. Five wrong PINs make a phone wait a minute; a phone that was already signed in then
  reconnects by itself.
- The code's link holds the PIN. The phone takes it out of the address bar, but its browser's
  history may still keep the link: *New PIN* makes an old link useless.
- To keep it on the home screen, use the browser's *Add to Home Screen*. On an iPhone, the home
  screen app asks for the PIN once more, the first time.

### Sermon Listener

The Sermon Listener hears the Bible references the preacher says and lists them for you. It needs a
Mac: on Windows and Linux the app hides it, and [Captions](#captions) too.

**Turn it on** with ⌘⇧L, or *Listen* in the toolbar (it works while typing too). *Listen* turns
red while it is on, and its tooltip names the language. Press ⌘⇧L or click it to stop. It is off
at every launch and never starts by itself.

**What you see.** References such as "John three sixteen", "Romans 8:28" or "First Corinthians
thirteen four through seven" appear in the *Listen* tab, newest first, with the verse text from
the Bible tab's translation and the words heard around it.

**Load one** with Enter (the selected row, else the newest), a double click, or *Load*. The
passage loads with the verse cued; nothing reaches the screen until you press *Next*.

The same reference heard again within two minutes stays one row. *Clear queue* empties the list.

#### Microphone, language and privacy

- Speech is recognized on this Mac only. Audio never leaves it, and neither audio nor text is
  recorded.
- The first time, macOS asks to allow the microphone and speech recognition. If you said no,
  allow them in *System Settings → Privacy & Security*.
- Pick the language in *Settings → Sermon Listener*. The list shows the dictation languages
  installed under *System Settings → Keyboard → Dictation* that work offline (English variants
  on most Macs).
- A language without an offline model is refused, never sent to a server.

### Captions

Captions (Mac only) show what the preacher says, as they say it. The last lines appear on the output and
in the *LIVE* preview, with older words scrolling off the top.

**Turn them on** with ⌘⇧C, the *Captions* switch in the *Listen* tab, ⌘K, or
`worshipbadi://captions` (the key works while typing too). They are off at every launch.

- Turning captions on starts listening if needed. Stopping listening takes them down.
- They stay up across slides.
- *Black* covers them, and the test pattern hides them.
- ⇧Esc (*Clear all*) takes them down; listening goes on.
- The output lock applies to turning them on and off.
- With an audience message on the same edge, they sit just above (or below) it.

Captions are made by the Mac's speech recognizer, so they can be wrong. Like the listener,
nothing is recorded.

*Settings → Sermon Listener → Captions* sets the lines (1–3), top or bottom, text size and
background, and whether the stage display shows them too (off unless you turn it on).

### Settings

Open Settings with ⌘, or the gear. Changes show on the output straight away.

| Page | Holds |
| --- | --- |
| *General* | Light or dark appearance, the interface language, lines per song slide, CCLI licence number. |
| *Outputs* | Outputs and looks, the logo theme, the corner overlay's image, corner, size, margin and opacity. |
| *Sermon Listener* | Its language, and how captions look (Mac only). |
| *Library* | The library's files and backups, the song usage report. |
| *Remote* | Letting phones and screens connect ([Wireless stage display](#wireless-stage-display), [Phone remote](#phone-remote)), the PIN for phones, and the port. |
| *Themes* | The theme editor. |

The interface language can be System, English, Filipino, Español, Português (Brasil), 한국어 or
Bahasa Indonesia. The translations are machine-made, so wording may be rough.

### Library

Everything here is in *Settings → Library*.

#### Import songs

*Import…* adds songs from one or many files, or from every song file directly inside a folder
you pick. *Import songs…* in an empty song list does the same.

| Format | What comes in |
| --- | --- |
| Plain text | The first line is the title. Lines like `Verse 1`, `Chorus` or `Bridge:` start sections. Chord sheets with chords above the words get them inline. |
| CCLI SongSelect lyrics `.txt` | Song number, writers and copyright come from the footer. |
| CCLI SongSelect `.usr` | The same, plus key and themes (as tags). |
| OpenLyrics `.xml` | With its verse order and chords. Verses in a second language become the song's translation. |
| ChordPro (`.cho`, `.chordpro`, `.chopro`, `.pro`) | Chords are kept, tabs are dropped. |

OpenSong song files are read too.

It also reads other presentation apps' songs, with their title, writers, copyright, CCLI number
and, where the app keeps one, the section order:

| App | What to pick |
| --- | --- |
| OpenLP | The library, `songs.sqlite`. Chords are kept. |
| EasyWorship 6 or 7 | `Songs.db`. `SongWords.db` must be in the same folder. |
| ProPresenter 6 and 7 | `.pro6` and `.pro` presentations. |
| FreeShow | `.show` files. |
| PowerPoint `.pptx` | One song per file, a slide per slide. The file name is the title. |
| Word `.docx` | One song per file, read like a text file. |

Pictures and formatting in PowerPoint and Word files are left behind.

A song whose title and lyrics are already in the library is skipped. Files that can't be read
are listed afterwards.

#### Find duplicates

*Find duplicates* lists songs that are probably one song imported twice, most likely first.
Two songs match when they have:

- the same title or alternate title, ignoring case, accents, punctuation, a leading "The" and a
  bracketed "(Live)", or
- the same opening lines and mostly the same lyrics.

Each song is shown with its writers, key, first line, how often it was shown and the services
using it.

1. Pick the song to keep.
2. Compare the lyrics side by side.
3. *Merge…* shows what will happen before you confirm. The others' service items, song usage
   and named arrangements move to the kept song, its empty details are filled from them, and
   they are deleted.

*Not duplicates* hides the group for good, until another song joins it.

#### Export songs

*Export songs* saves every song in a folder you pick, for other software or as a readable copy.

- *OpenLyrics…* writes `.xml` files. Importing them brings back the title, alternate title,
  writers, copyright, CCLI number, key, tempo, song book, tags, notes, order, lyrics, chords and
  translation.
- *ChordPro…* writes `.cho` chord sheets for the band's apps: title, writers, key, tempo,
  copyright, CCLI number, sections and chords. It does not write the order.

#### Back up and restore

- *Back up…* saves songs, Bibles, themes, settings and backgrounds in one `.zip` file.
- *Restore…* checks a backup, then replaces the library with it and restarts. The library it
  replaces is kept in a `before-restore-…` folder next to `library.db`. Backups from a newer
  version of Worship Badi are refused. Theme backgrounds come back too, even on another computer.
- *Automatic backups* (off until you turn it on) saves a backup once a day into a folder you
  choose, when the app starts or while it stays open. Files are named
  `Worship Badi backup <date time>.zip` and hold the library; backgrounds and media files are
  copied once into a `Worship Badi backup media` folder beside them, which every automatic backup
  shares, so a big video is stored once, not once a day. Restore an automatic backup from that
  folder, with the media folder beside it; if some media files are missing or damaged there, the
  restore names them before you confirm and brings back everything else. *Keep the last* (10 by default) deletes older automatic
  backups in that folder, and media files no backup there uses (one you renamed or copied to keep
  counts); nothing else there is touched. If
  the folder is missing (say, an unplugged drive) you get one warning and the app carries on.
  Automatic backups made before this version hold their media themselves and still restore.

#### Inbox folder

*Inbox folder* (off until you choose one) watches a shared folder for service packages and song
files. *Turn off* stops it. See [Inbox](#inbox).

### Song usage

Each song shown on the output is noted once per day. *Export…* under *Settings → Library → Song
usage* saves the list as a CSV file (date, title, author, CCLI song number, copyright) for your
CCLI report.

## Keys

⌘/ (on a Mac, also *Help → Keyboard Shortcuts*) lists every key in the app, grouped, with a search
field.

- Keys with ⌘, and PgUp/PgDn (clickers send them), work while you type in a field. The others
  work only while nothing is being typed.
- On Windows and Linux every ⌘ key is Ctrl and ⌥ is Alt (⌘⇧O is Ctrl+Shift+O), and the
  app shows keys that way. There is no Ctrl+Q: close the window or press Alt+F4. Keys for
  features that system lacks, such as the Sermon Listener, are absent.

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
| F11 · Esc | in an output or stage window you place yourself (some Linux desktops): fill its screen / back to a window |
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
| ⌘Q | quit (Mac) |

## Command URLs

The app answers `worshipbadi://` links, so a Stream Deck, a script or a macOS Shortcut can
drive it.

| From | How |
| --- | --- |
| Stream Deck | A *Website* action with the URL. Untick *GET request in background* if your version shows it. |
| Shortcuts (Mac) | An *Open URLs* action. |
| Terminal | Mac: `open worshipbadi://next`. Windows: `start worshipbadi://next`. Linux: `xdg-open worshipbadi://next`. |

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

Case and a trailing `/` don't matter. Spaces are written `%20`. A link the app doesn't
understand is noted in `errors.log` and does nothing.

Only the installed app registers the scheme: the `.app` from `scripts/bundle.sh`, the Windows
installer, or a Linux package. `cargo run` does not receive clicked links, but takes one as an argument:
`cargo run -- worshipbadi://next`.

## Report a problem

Fill in the [problem form](https://github.com/rnldsalili/worship-badi/issues/new?template=problem.yml) on
GitHub (it needs a free account). Say:

1. **What happened:** what you did, what you expected, and what you saw instead. A screenshot or a photo of
   the screen helps.
2. **What you use:** your system (such as macOS 15, Windows 11 or Ubuntu 24.04) and the app's version, which
   is in the name of the file you downloaded.
3. **The logs,** if the app closed by itself or showed an error: drag `crash.log` and `errors.log` into the
   form. One of them may not exist.

To open the folder the logs are in, copy its path from [the table below](#privacy-and-diagnostics). On a Mac,
choose *Go → Go to Folder…* in Finder and paste it; on Windows, paste it into File Explorer's address bar;
on Linux, press Ctrl+L in most file managers and paste it.

Anyone can read a report. The logs can hold file and folder names, so look through them first, and never
attach `library.db` or a backup: they hold your whole library.

## Privacy and diagnostics

Worship Badi never connects to the internet. Its only network use is optional: with *Let phones and
screens connect* on (off until you turn it on), devices on your own Wi-Fi can open the stage display,
and a phone with the PIN can run the slides; the app only answers them. The Sermon Listener
(Mac only) recognizes speech on the Mac itself and keeps no audio or text.

Your library, `library.db`, lives in:

| System | Folder |
| --- | --- |
| macOS | `~/Library/Application Support/worship-badi` |
| Windows | `%LOCALAPPDATA%\worship-badi` |
| Linux | `~/.local/share/worship-badi` |

Next to it are two logs: crashes are written to `crash.log` and errors to `errors.log`. Nothing sends them
anywhere; you can attach them when you [report a problem](#report-a-problem). A log over 1 MB is renamed to `.log.old` at the next launch.

## For developers

### Run from source

```sh
cargo run --release
```

- The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it on first build).
- **macOS:** the Sermon Listener needs the built app (below), since macOS gives microphone and speech
  permission only to an app bundle.
- **Windows** needs the Visual Studio 2022 Build Tools with *Desktop development with C++*
  ([details](docs/agents/development.md#building-on-windows)).
- **Linux** needs a C compiler, `pkg-config` and a few development packages; to run, a Vulkan driver,
  GStreamer for video and audio, and Poppler's tools for PDF slides
  ([package names](docs/agents/development.md#building-on-linux)).
- Set `WORSHIP_BADI_DB=/path/to.db` to use another library file.

### Build a release

Pushing a `v<version>` tag builds the packages for all three systems on GitHub Actions. The version
comes from `Cargo.toml`. Details: [docs/release.md](docs/release.md).

#### macOS

```sh
scripts/bundle.sh               # this Mac's architecture
scripts/bundle.sh --universal   # Apple silicon and Intel (adds the Rust targets if missing)
```

This writes `target/bundle/Worship Badi.app` and `target/bundle/Worship Badi <version>.dmg`,
using only the Xcode command-line tools and rustup.

Optional environment variables:

| Variable | Does |
| --- | --- |
| `SIGN_IDENTITY="Developer ID Application: … (TEAMID)"` | Signs with hardened runtime. Without it the app is signed ad hoc and Gatekeeper warns on other Macs. |
| `NOTARY_PROFILE=<profile>` | Notarizes and staples the dmg. Create the profile once with `xcrun notarytool store-credentials`. Needs `SIGN_IDENTITY`. |
| `BUNDLE_ID` | Default `org.worshipbadi.WorshipBadi`. |
| `BUILD_NUMBER` | Default: the version. |

#### Windows

The tag builds a per-user installer (no admin prompt). It can only be built on Windows
([steps](docs/release.md#windows)).

#### Linux

`scripts/linux/package.sh` builds the `.deb` and the `.tar.gz` for this machine's architecture in
`target/linux/` (needs `dpkg-dev`); the tag builds both architectures ([steps](docs/release.md#linux)).

#### Icon

The icon is `assets/icon/icon.svg`. After changing it, render `icon.png` (1024×1024)
and run `scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns`, `app.ico` and Linux icons.

## License

[MIT](LICENSE)
