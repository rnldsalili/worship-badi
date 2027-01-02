<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.png">
    <img src="assets/logo/logo-light.png" alt="Worship Badi" height="72">
  </picture>
</h1>

**Church projection built for calm Sundays.** Light, fast and free, for Mac, Windows and Linux.

Worship Badi is free church projection software: it puts song lyrics and Bible verses on your church's
screen from one clean window. The download is under 15 MB and the app opens in under a second. Nothing hits
the screen until you're ready, and one press of Next changes every screen you use together: the projector,
the band's, people's phones and the livestream. It never connects to the internet and needs no account. Built with Rust and
[GPUI](https://gpui-kit.com).

See [worship.tellbadi.com](https://worship.tellbadi.com) for the tour, or jump to [Install](#install).

![The Worship Badi window: the order of service at left, the words of Be Thou My Vision with verse 2 marked live and verse 3 marked next in the middle, and at right the slide on the screen and the next one over hills at dusk.](site/public/img/window-hero-1600.9586424c.webp)

## Contents

- [What it does](#what-it-does)
- [Install](#install)
- [Your first service](#your-first-service)
- [User guide](#user-guide)
  - [Songs](#songs) · [Bible](#bible) · [Service](#service) · [Media](#media)
  - [Service packages](#service-packages) · [Inbox](#inbox) · [Drag and drop](#drag-and-drop)
  - [Search everything](#search-everything) · [Print](#print) · [Slides and themes](#slides-and-themes)
  - [Output](#output) · [More outputs](#more-outputs) · [Streaming and OBS](#streaming-and-obs)
  - [Stage display](#stage-display) · [Wireless stage display](#wireless-stage-display) · [Words on people's phones](#words-on-peoples-phones) · [Phone remote](#phone-remote)
  - [Sermon Listener](#sermon-listener) · [Captions](#captions)
  - [Settings](#settings) · [Library](#library) · [Song usage](#song-usage)
- [Keys](#keys)
- [Command URLs](#command-urls)
- [Report a problem](#report-a-problem)
- [Privacy and diagnostics](#privacy-and-diagnostics)
- [For developers](#for-developers)
- [License](#license)

## What it does

### Why Worship Badi

- **Light and fast:** a download of under 15 MB that opens in under a second with 3,000 songs in the
  library and draws the next slide in under 0.02 seconds. It uses under 200 MB of memory at rest and about
  1% of the processor with a slide showing (from our own tests on Mac, Windows and Linux, rounded up).
- **Safe to run live:** opening a song or a verse only gets it ready; the room sees nothing new until
  you show it. With Lock on, Black is the only control that changes the screen, and Practice mode lets
  you rehearse while the room sees none of it.
- **Easy on the eyes:** the live slide is larger and outlined, the next one sits right under it, and the
  list glides along as you press Next. Pick light or dark, one of eight window backgrounds, or your own
  photo. The room only ever sees the slides.
- **Free, with nothing held back:** a church of thirty gets the exact same app as a church of three
  thousand, with no paid tier, no trial, no account, and open source code under the GNU GPL, version 3.
- **Mac, Windows and Linux:** the same app and the same `.wbservice` service file across all three
  systems, so you can plan on one computer and run on another.

### Core features

- **Songs:** write lyrics with `[Verse 1]` and `[Chorus]` to make slides. Keep chords for the band and off
  the screen, put a translation under each line, and find any song by a phrase in its lyrics.
- **Bible:** type `jn 3:16-18` and press Enter, or search words inside a verse. Show a second translation
  under each verse, and import your own Bible files ([how to get a free one](#bible)).
- **Service:** line up songs, passages, countdowns and custom slides ahead of time, or paste an order of
  service as a list. Run *Check service* to catch missing files or screens before Sunday.
- **Phone remote:** scan a code and run the slides from your phone's browser with nothing to install
  (Next, Previous, Black, Clear, the service order, and song or Bible search). Works on your Wi-Fi with a
  PIN, off until you turn it on.
- **Sermon Listener:** hears the Bible references the preacher says out loud and lists them in the *Listen*
  tab ready to show with one click. It can also show live captions. Mac only; speech is recognised on the
  device, and audio and text are never saved or sent.

### During the service

- **Live controls:** clear text, fade to black, show your logo, lock the screen, flash a quick line, post
  a message for the room, or run live captions on a Mac.
- **Media:** show pictures, videos, PDFs and PowerPoint slides as they look, play audio, and start a backing
  track with a song.
- **Practice mode:** run a full service, or train a new volunteer, while the room sees none of it.
- **Shortcuts and Stream Deck:** search everything with `⌘K` (`Ctrl+K` on Windows and Linux), and press
  Next from a Stream Deck with `worshipbadi://` links.

### Band, room and stream

- **Stage display:** show the band the live slide, the next one, chords and timers on a screen, or
  wirelessly in the browser of any tablet or TV.
- **Several outputs:** drive a projector, a lobby TV, and an OBS lower third or green screen at once, each
  with its own look.
- **Words on phones:** turn it on so people on your Wi-Fi can read along in their browser, or send clean
  lower-third lyrics straight to OBS.
- **Print:** run sheets, lyric sheets with chords for the band, a song index and a one-page guide for new
  volunteers, on paper or as PDF.

### Prep and switching

- **Service packages:** plan at home, export one `.wbservice` file with all songs and media, and import it
  in one step at church.
- **Inbox folder:** watch a shared folder such as iCloud Drive, Dropbox or Syncthing so new services, songs
  and Bibles arrive ready to import.
- **Your old library:** import songs from ProPresenter, EasyWorship, OpenLP, FreeShow, VideoPsalm,
  FreeWorship, SongSelect, OpenLyrics, ChordPro, OnSong, PowerPoint and Word.
- **Six languages:** switch the app's menus between English, Filipino, Spanish, Brazilian Portuguese,
  Korean and Indonesian.

Worship Badi comes with no songs and no Bibles: type your songs in, or bring your own
([how to import a Bible](#bible), [how to import songs](#import-songs)).

## Install

The easiest way is the [download page](https://worship.tellbadi.com/download/): it picks the file for your
computer and has a picture of each step. Every file is also in the
[latest release](https://github.com/rnldsalili/worship-badi/releases/latest).

### Mac

There are two files, one for each kind of Mac. To see which Mac you have, open the Apple menu and choose
*About This Mac*:

| *About This Mac* says | Download |
| --- | --- |
| *Chip*, such as Apple M1 | `Worship-Badi-<version>-macos-apple-silicon.dmg` |
| *Processor*, such as Intel Core i5 | `Worship-Badi-<version>-macos-intel.dmg` |

1. Open the file you downloaded.
2. Drag *Worship Badi* to *Applications*.

It needs macOS 12 or later. If your Mac says it doesn't support the app, you have the file for the other
kind of Mac. The Intel file can also run on a Mac with Apple silicon, but
[only up to macOS 27](https://support.apple.com/en-us/102527). The app tells you if you have it there.

**macOS warns the first time you open it**, because the app isn't signed with a Developer ID.
Close the warning, go to *System Settings → Privacy & Security*, scroll down and click *Open
Anyway*. The button is there for about an hour after you tried to open the app. On macOS 14 or
earlier, right-click the app → *Open* works too.

**To update:** make a backup first (*Settings → Library → Back up…*), then quit the app and replace it in
*Applications* with the new one. Your library and logs stay where they are. There is no auto-update, so nothing can interrupt a live service. If the
new version changes how the library is stored, it keeps a copy of the old one first
([going back](#go-back-to-an-earlier-version)).

### Windows

1. Download `Worship-Badi-<version>-x64-setup.exe` and open it. If the browser holds the file back,
   choose *Keep*.
2. Windows shows *Windows protected your PC*, because the app isn't signed. Click *More info*, then
   *Run anyway*. This comes back with every new version.
3. Follow the installer. It needs no administrator password.

It needs 64-bit Windows 10 or later.

**No *Run anyway*?** *Smart App Control* may be on (*Windows Security → App & browser control*). It
blocks unsigned apps and can't make an exception for one. Use another computer, or ask the person who
looks after this one: turning it off lowers protection for the whole computer, and it has to stay off
for Worship Badi to run.

**To update,** make a backup first (*Settings → Library → Back up…*), quit the app and run the new
installer over the old version. Updating or uninstalling never removes your
library, media, backups or logs in `%LOCALAPPDATA%\worship-badi`.

### Linux

The Linux version is new, so try it with your projector before a service. There are two kinds of
package, each for 64-bit PCs (x86_64) and ARM computers (arm64):

- **Debian 12, Ubuntu 22.04, Linux Mint 21, LMDE 6 or later:** open
  `Worship-Badi-<version>-amd64.deb` (or `-arm64.deb`) with your software installer, or run
  `sudo apt install ./Worship-Badi-<version>-amd64.deb`. It brings what the app uses: the Vulkan
  driver, GStreamer for video and audio, Poppler's tools for PDF slides, and the file dialogs.
  Remove it with `sudo apt remove worship-badi`.
- **Other distributions** (glibc 2.35 or later): unpack
  `Worship-Badi-<version>-linux-x86_64.tar.xz` (or `-arm64`) and run `./install.sh` in its folder.
  It installs for you only, without root, and lists anything your system still lacks; its
  `README.txt` names the packages. Remove it with `worship-badi-uninstall`.

Both add Worship Badi to your app menu and make `worshipbadi://` links and `.wbservice` files open
it. **To update,** make a backup first (*Settings → Library → Back up…*), quit the app and install
the new package the same way. Removing the app never removes your
library, media, backups or logs in `~/.local/share/worship-badi/`.

## Your first service

Three words you will see everywhere:

| Word | Means |
| --- | --- |
| **Load** | Open a song, passage or other item so you can see its slides. Nothing goes on screen yet. |
| **Ready** | The slide that the next press of *Next* will show. Loading an item makes its first slide ready. |
| **Live** | What the audience sees right now. |

Nothing goes live on its own. You always press a key or click a slide.

This guide writes keys the Mac way. On Windows and Linux, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift, so ⇧⌘O
is Ctrl+Shift+O.

1. **Add your songs.** Open *Songs* (⌘1) and press ⌘N to type one, or bring in the ones you
   already have with *Settings → Library → Import…* ([formats](#import-songs)).
2. **Add a Bible.** Open *Bible* (⌘2) and click *Import Bible…* to bring in a Bible file
   you have ([formats, and where to find one](#bible)).
3. **Plan the service.** Point at a song and press *Add to service*, the button at its end. For a passage, look it up and
   press *Add to service* above its slides. Open *Service* (⌘3) to see the order and drag items
   into place.
4. **Open the output.** Pick the projector in the menu beside *Start projecting*, then press ⇧⌘O.
5. **Run it.** Press *Next*, → or Space to load the first item, again to show its first slide, and
   again for each next slide. At the end of an item, the same key loads the next one. To start
   somewhere else, double-click that item.
6. **When you need the screen empty:** Esc hides the words, `.` fades to black. Press the same
   key again to come back.
7. **When you finish:** hide the output (⇧⌘O) and quit. Quitting or closing the main window while
   an output is open asks first.

At the top are the tabs of your library (*Songs*, *Bible*, *Service*, *Listen*, *Media*) and the
controls. Below them, the window has three parts. On the left is the open tab. In the middle are the
slides of what you loaded. On the right you see what is on the screen and what is next.

## User guide

### Songs

Open the *Songs* tab with ⌘1.

#### Write a song

Press ⌘N or *+* for a new song. The editor's *Lyrics* tab holds the title, writers and lyrics;
*Details* holds the rest. ⌘S saves; if the song is on screen, the corrected words show at once.

To correct a word during a service, right-click its slide → *Edit this slide* (or find it in ⌘K,
for the live slide): the editor opens with the cursor at that slide's first line. It works for
songs and custom slides.

Anything that would close the editor with unsaved edits asks first: opening another song or passage,
quitting, closing the window. A crash, a shutdown or *Quit* in the Dock doesn't ask, so save before
you leave the computer.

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
- *Order of verses and choruses*, in *Details* (for example `V1 C V2 C B C`), repeats sections. Sections left
  out of it are skipped.
- Copyright and the CCLI song number go in the footer of the first slide. Write "Public domain"
  for a song nobody owns: it shows without ©.
- *Theme* picks the song's look. *Song default* follows the theme set for all songs. The preview beside
  the editor shows each slide in that theme.

In *Details* a song can also keep:

- its key and tempo (BPM)
- tags (comma-separated)
- song book and number
- an alternate title
- notes for you (never shown on the output)
- its own *Lines per slide* (*Default* follows Settings)
- a [backing track](#backing-tracks)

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

A song can have named arrangements ("Short", "Christmas") beside its default one.

- Pick one in *Arrangement*, next to *Order of verses and choruses*, to edit it. Add, rename or delete one
  there too.
- *New arrangement…* starts from the one you are editing.
- Loading a song from *Songs* always plays its default arrangement. A song in a service can play a
  named one ([Options for one service](#options-for-one-service)).

#### Translation

The *Second language* switch above the lyrics opens a second box for the song in another language.
Use the same section markers in it.

- Each translated line shows under the matching lyric line of that section, smaller and in
  italics (the theme's *Translation* settings).
- *Lines per slide* counts a line and its translation as one.
- A section the translation lacks shows alone.
- Loading a song from *Songs* shows its translation. A song in a service can hide it
  (right-click → *Change for this service only…*).

#### Find a song

Type in the search box and press Enter to load the first song found, or move with ↑/↓ first to
pick another. When nothing matches, that is the first of the *Closest matches*.

- Every word you type matches the start of a word in the title, alternate title, writers, tags,
  song book number, lyrics or translation. Case and accents are ignored. Title matches come first.
- When only the lyrics match, the song shows the matching line, and choosing it loads the song with that
  slide ready. So type the line the band is singing, and press Enter.
- When nothing matches, the list shows the *Closest matches*: a small spelling mistake
  (`amazng grace`) or one wrong word (`a wretch like you`) still finds the song.
- Each song in the list shows its key and the day it was last shown. Rest the pointer on a song to
  read its first lines. Songs with the same title and writers show their first line, to tell them apart.
- Click a tag above the list to see only songs with it. Click *All* to see every song again.
- Opening a search box with its key or tab (⌘1, ⌘2, ⌘F) selects the old text, so you just type
  the next search. Esc leaves the box for the slides; only the next Esc clears the screen. The
  *Bible* and *Media* boxes work the same way.
- Right-click a song, or click the *⋯* at its end, to add it to the service, edit it or delete it.
  The *⋯* shows on the row under the pointer and on the selected one, in every list whose rows
  have a menu. *Undo* brings a deleted song back, and so does [Recently deleted](#recently-deleted) for 30 days.
- To give many songs one theme, see [Slides and themes](#slides-and-themes).

### Bible

Open the *Bible* tab with ⌘2.

**Import a translation.** Worship Badi comes with no Bibles and never downloads files itself. For a free
Bible, download one in your browser from [eBible.org](https://ebible.org/Scriptures/), a separate site
with translations in over a thousand languages:

1. **Pick a Bible** from the full list at [eBible.org](https://ebible.org/Scriptures/), or from one of
   these quick links (each opens the Bible's own page, where its licence is):
   - English: [World English Bible](https://ebible.org/details.php?id=engwebp),
     [King James Version](https://ebible.org/details.php?id=eng-kjv2006)
   - [Tagalog](https://ebible.org/details.php?id=tglulb)
   - [Cebuano](https://ebible.org/details.php?id=cebulb)
   - Spanish: [Reina Valera 1909](https://ebible.org/details.php?id=spaRV1909)
   - Portuguese: [Bíblia Livre](https://ebible.org/details.php?id=porbr2018)
   - Korean: [Korean Bible 1910](https://ebible.org/details.php?id=kor)
   - Indonesian: [Alkitab Yang Terbuka](https://ebible.org/details.php?id=indayt)
2. **Download the USFX file.** On that Bible's page, find the *USFX* row in the table of formats and click
   the file whose name ends in `_usfx.zip`. Do not open or unzip it. Read the Bible's licence on the same
   page before showing it in church.
3. **Import it into Worship Badi.** Open the *Bible* tab, click *Import Bible…* and pick the zip file in
   Downloads. The first time, that is the big button in the empty Bible tab; later, choose *Import Bible…*
   in the translation menu. If Safari already unpacked the zip, drop the folder onto the Worship Badi
   window.

If you already have a Bible file, Zefania, OSIS, Beblia (Holy-Bible-XML-Format) and OpenSong XML Bibles
work too. The translation menu shows the licence line the Bible came with. Many modern translations belong
to publishers and are not available as free files.

**Give a Bible a short name.** Its name shows under every verse on screen, and some files come with a
very long one. Pick the translation, choose *Rename…* in the same menu and type a short name such as
`ESV`. Passages already in your services keep working. *Delete* in that menu removes the translation you
picked, after a question.

**Look up a passage.** Type a reference and press Enter, or click a book and chapter.

| You type | It finds |
| --- | --- |
| `John 3:16` | one verse |
| `jn 3:16-18` | verses 16 to 18 |
| `ps 23` | Psalm 23 |
| `1 cor 13:4-` | verse 4 to the end of the chapter |
| `jn 3:16,18` | verse 16, then verse 18 |
| `jn 3:16-18, 20-22` | verses 16 to 18, then 20 to 22 |
| `jn 3:36-4:2` | from 3:36 to 4:2 |
| `jn 3:16; 4:2` | 3:16, then 4:2 |

The usual short names of the books work, the Korean ones too: `요 3:16`, `고전 13:4`.

The line under the box names everything that will load and shows its first words, or says that the
translation has no such verse. ⌘K shows them too. In a list, each part starts a new slide and
*Next* goes straight from one to the next. Give the verses in Bible order. `3:16a` shows the whole
of verse 16.

A misspelled book (`Jhon 3:16`, `Phillipians 4:13`) loads nothing. The tab asks *Did you mean* and
names the passage. Press Enter once more or click it to load it. ⌘K shows it under the same words,
and there too the first Enter only asks for a second one.

Some translations join verses: there, asking for verse 18 shows the joined verse 17–18.

The whole chapter loads as slides, with the verse you asked for ready. A verse range shares
slides where it fits.

**Search the text.** Anything that isn't a reference searches the text. Every word matches the
start of a word, case and accents are ignored, and verses with the exact phrase come first. When no
verse has the words, a misspelled one (`the lord is my shephard`) is taken for the nearest word this
translation has, and *Closest matches for* names the words that were used. The list stops at 200 verses: add a
word to find fewer. ⌘K and the phone search the same way. In ⌘K, press Enter twice or click to load one.

**Read on.** *Previous chapter* and *Next chapter* above the slides load the chapter before or after the
passage. Nothing shows until you press *Next*.

**Go back to a passage.** The clock beside the search box lists the passages that were on screen
earlier. Pick one to load it as it was, ready to show.

**Show two translations.** With two or more translations installed, *Add a second Bible* under
the translation menu shows another one under each verse; *None* there takes it away. The reference names
both. It applies to what you look up next, and to the loaded passage from its next slide. A passage added to
the service keeps it.

### Service

Open the *Service* tab with ⌘3. Here you plan a service order ahead of time.

#### Create and manage services

The service's name is its title, and opens the menu with all your services. The *⋯* beside it has what
you do with the open one: *Rename…* (Enter keeps the name, Esc goes back) and the rest below. *Undo* in
the notice brings a deleted service back whole.

These two menus:

- list services by date: coming up first (nearest first), then past ones, then undated
- open another service
- start a new one (*New service*, named and dated today)
- make a new one from your order of service (*New service from a list…*, [below](#service-from-a-list))
- bring one in or save one as a file (*Import service…* and *Export service…*,
  [Service packages](#service-packages))
- copy this one, to reuse last week's order (*Duplicate service*: the copy is for the next same weekday,
  and a name that was only the date becomes the new date)
- set its date (*Set date…*) and start time (*Set start time…*, or click the planned times under the name)
- check it (*Check service…*, [below](#check-service))
- print it (*Print…*, [Print](#print))
- delete it (*Delete service*)

The open service is remembered. If its date has passed when you start the app and another
service is coming up, that one opens instead, and a notice says so.

#### Service from a list

Someone sends you the order of service? Choose *New service from a list…* in the menu on the
name (or in ⌘K), paste it, one item on each line, and press *Create*.

- Songs are found by their title and Bible passages by their reference ("Rom. 8:28-39"). Numbers,
  times and bullets in front don't matter.
- A line that only comes close, such as a misspelled title, gets the nearest song and a note with
  the line as you pasted it. Check those.
- Everything else ("Welcome", "Sermon", a song you don't have) becomes a heading, with the note
  "Not found in the library". Right-click it → *Replace with…* to put a song there.

Nothing is loaded or shown. Passages use the Bible chosen in the *Bible* tab.

#### Sermon notes to slides

Drop the preacher's Word file on the window and choose *Sermon*, or a PowerPoint `.pptx` file and choose
*Sermon text*. Its words open as a new custom slide, split so that no slide is too long to read. Change what you like, then *Save*.

- Bible passages in the notes are listed in a notice: *Add to service* puts them after the sermon.
- *Split into slides* above the text does the same to notes you pasted. ⌘Z undoes it.
- Only the words are read. To show a PowerPoint file's slides instead, choose
  [*Slides as they look*](#powerpoint-slides-as-they-look).

#### Add items

- **From Songs or Bible:** press *Add to service* at the end of a song's row, or right-click a song, a verse
  in the search results, or a chapter. The item goes after the selected item.
- **What is loaded now:** press *Add to service* in the slide header.
- **With *+* in the Service tab:** *Song…* and *Bible passage…* open a search: pick one and it is added.
  *Media…* does the same with your media files. Or add one of these:

| Item | What it is |
| --- | --- |
| Custom slide | A name (shown only in the service list), text where a blank line starts a slide, and a theme. Leave the text empty to show only the theme's image or video. With several slides, *Change slides* is *By hand*, or moves them on every 5 to 30 seconds, for notices before the service: they start when you show one and loop until you show something else. |
| Countdown | A text beside the clock, and either *For* a number of minutes or *Until* a time of day. It starts when you show it and stops at 0:00. A time that has already passed shows 0:00. |
| Heading | A divider such as "Worship" or "Word". It is never loaded, numbered or stepped onto. Double-click renames it. |

A notice says where the new item went.

Any item can carry a **note** for you (right-click → *Note…*, or in the custom slide and
countdown editor). A note icon in the list shows it on hover. While the item is loaded, its note
is under the slide header; when *Next* is about to load the next item, that item's note is beside
*Next*. Hover a long one to read the rest. Notes never reach the output or the stage display.

The band can have a note too: right-click → *Change for this service only…* → *Note for the band*
("Capo 2, bridge twice"); a custom slide and a countdown have it in their editor. The stage
display shows it on one line under the header while the item is on screen, or while it is loaded
before anything is shown. Anyone who opens the stage display can read it; the phone remote doesn't show it.

#### Options for one service

A song in the service can differ from the song in your library, for this service only. It can
play one of its named arrangements, in another theme, with other lines per slide, or without
its translation.

- Right-click it → *Change for this service only…* for all of them, with a preview.
- *Arrangement* is in that menu itself too.

Rest the pointer on its row to see what was changed. The song itself, and loading
it from *Songs*, stay as they were. If the song later loses that arrangement, the item plays the
default one and *Check service…* says so.

#### Run the service

- Click an item to select it. Double-click it or press Enter to load it with its first slide
  ready.
- `]` and `[` load the next and previous item, counted from the last one you loaded from the
  service, even if you loaded a song from *Songs* in between.
- *Next* on the last slide of an item loads the following item, so one more press shows it.
  Nothing goes live on its own. A song or slide you are editing stays open, with what you typed.
- *Previous* works the same way backwards: on the first slide of an item, or on a picture or video, it loads the item
  before with its last slide **READY**. Press *Previous* again to show it, or *Next* to return to what is on screen.
- Pressed *Next* once too often, or opened something else by mistake? *Previous* goes back to the
  item and slide on screen. The screen doesn't change.
- *R* goes back to what was on screen before this: item 3 after a verse that was asked for, say. It
  is loaded with the slide it was left at ready, and nothing shows until you press *Next*. Press *R*
  again to return. ⌘K lists the last twelve under *Recent*.
- A custom slide, passage, PDF or set of pictures loaded again opens at the slide it showed last,
  or from the start if that was its last one. A song always starts at the top. Hiding the output
  forgets this, so a rehearsal doesn't change where the service starts.
- If the app closes while the output is open, the next launch that day says where you were, for
  example "You were at Amazing Grace, slide 2." *Resume* there or in ⌘K opens that service and item with
  the slide ready. Nothing shows until you press *Next*. The offer goes once you show a slide.
- On an item's last slide, the *Next* preview already shows where the following item opens.
- A passage keeps its own translation; the Bible tab keeps yours.

What the list tells you:

- Items already done are dimmed. The slide header shows "Item 3 of 9".
- An item is marked *LIVE* while on screen, *OPEN* when loaded, and *UP NEXT* for what `]`
  loads when you have loaded something else.
- A deleted song or translation shows as unavailable. A restored song shows again.

Editing during a service is safe. Saving never changes what the next press shows while a slide
is on screen. Corrected words of the song or custom slide on screen go up as soon as you save
(with the output locked, when you unlock it), and the same slide stays up, even when you add or
remove others. A new item is only selected, and another song isn't loaded. A countdown keeps
running when you load it again; the timer button in the slide header restarts a *For* countdown.

#### Practice

*Practice* in the menu beside *Start projecting* (or in ⌘K) lets you try a service, or teach
someone, with nothing on the audience's screen. If the output is on, the app asks first, then
closes it.

- Everything works as in a service: the slides, the previews, the stage display and the phones.
  A bar across the top says *PRACTICE · The audience sees nothing* the whole time, and the stage display
  and the phones say it is practice too. The [words on people's phones](#words-on-peoples-phones)
  and for a video stream stay empty.
- Songs you show don't count in *Song usage*, and *Shown* dates stay as they were.
- *End practice* on the bar ends it and keeps the output hidden. *Start projecting* (⇧⌘O) ends it and
  opens the output, empty. What you practised never appears there.
- Ending it clears what you loaded and showed, messages, the corner logo, the lock, and timers
  you started. *Black*, countdowns, timers and *Transpose for the band* are as before. If you were
  in the middle of a service, *Resume* takes you back to your place.
- Changes you make to songs and to the service are real and stay.
- Background music you play can still be heard from this computer. Videos are silent.

#### Reorder, edit and remove

- Drag items to reorder them, or press ⌥↑/⌥↓.
- The right-click menu (or *⋯*) also has *Open*, *Edit*, *Move to top*, *Move up*, *Move down* and *Move to
  bottom*.
- *Edit* above the slides changes the loaded song, custom slide or countdown.
- Right-click → *Replace with…* puts another song or Bible passage in its place, with the same note
  and length (the band's note and the stage layout go with the old one). It works on headings too, such as a
  song that a pasted list didn't find. Nothing is loaded, and what is on screen stays.
- *Remove from service* (or Backspace) takes the item out. *Undo* is in the notice.
- ⌘Z puts back the item removed last, press again for the one before. It doesn't undo moves or
  edits. An item goes back to the service it came from, also when another one is open.

#### Timing

Give items a planned length (right-click → *Length…*) and give the service a start time. Then:

- Each row shows when it should start, and each heading when its first item does. What is on screen has its LIVE tag
  there instead, and a loaded item, or one with a problem, has the time beside that where its title leaves room. Rest
  the pointer on a row to see when it starts and how long it takes.
- The line under the title shows the planned start, end and total, with AM and PM where your computer writes them.
- Headings take as long as their items. An item without a length counts as taking none.
- Once the service has started (an item loaded at or after its start time, on its day), that
  line says whether you are on time, behind or ahead. It compares when you loaded the last item
  with when it was planned.

#### Check service

*Check service…* lists what would go wrong, before it does: first the screens and the computer, then the items.
Most lines have a button that leads there: the item or its editor, *Start projecting*, or the page in
Settings.

Screens and computer:

- an output without its projector or screen, or every output off
- a hidden output
- a stage display that isn't connected
- fonts that aren't on this computer (another font would show)
- no backup in the last 14 days

Problems in the service:

- deleted songs
- deleted translations (also a passage's second translation)
- arrangements with problems, such as a section that is left out
- arrangements a song no longer has
- missing background files
- media files deleted from *Media*, or missing, and missing backing tracks
- empty custom slides without an image or video
- *Until* countdowns already past on the service day

Warnings:

- songs without a CCLI number or copyright
- items without a length when others have one

### Media

The *Media* tab is the fifth tab. It holds pictures, videos, audio, PDFs and the slides of
PowerPoint files.

- **Add files** with *+* or by dropping them on the window. They are copied into the library. Pictures can be
  JPEG, PNG or GIF (on a Mac HEIC too), videos MP4, MOV or M4V, audio MP3, M4A, AAC, WAV or AIFF. A PDF
  locked with a password can't be added: remove the password first. For PowerPoint files, see
  [below](#powerpoint-slides-as-they-look).
- **Find files** by name. Each one shows a thumbnail and its length or page count.
- **Load** one with a click (first slide ready). ⌘-click several and *Open* or *Add to service*
  them as one slide show.
- **Right-click** for *Open*, *Add to service*, *Rename…* and *Delete…*. A file that a theme, song or service
  still uses is kept, and the notice says where.
- **Replace the file** of a PDF or of PowerPoint slides: right-click it and choose *Replace file…*, then a PDF or a
  PowerPoint file. Every service that holds it has the new slides. The old ones stay until the new ones are ready, and
  a slide on the screen stays until you show another. *Undo* brings the old ones back.
- **Play part of a video:** right-click it and choose *Start and end…* (below).

How each kind plays:

| File | On the output |
| --- | --- |
| Picture | One slide. |
| PDF | One slide per page. |
| Video | One slide that plays full screen. Its sound plays on the output only. *Black* silences it. Under the live preview, pause it, drag the bar to another place in it (the screen jumps there when you let go), set its volume, and mute it with the speaker button. |
| Audio | Nothing on screen. Showing it starts it in the background, with play/pause, stop, position and volume at the bottom of the library panel. It plays on until you stop it. |

The app remembers the volume of each video and audio file, so it plays the same next time. A video
used as a theme's background never makes a sound.

*Start and end…* plays only part of a video. Type times like `0:12` and `1:05`, or leave one empty
for the video's own beginning or end. The output never shows what is before the start or after the
end, the time left counts that part only, and the file's row says which part plays
(*0:12–1:05 of 3:20*). A video that is on the screen while you change its times plays on as it was:
the new ones count from the next time you show it. A theme's background plays the whole video.

The menu in the slide header sets:

- *Fit, with black bars* (the default) or *Fill the screen*
- how a slide show moves on: *By hand*, or by itself every 5 to 30 seconds, looping until you show something
  else (a video you pause holds it)
- *Play again at the end*, for video and audio

The time left, or the time to the next slide, shows under the live preview and on the stage display, which shows
the file's name instead of words.

#### Backing tracks

A song can start its own music: a click track, pads or a full recording.

1. Add the audio file in the *Media* tab.
2. Edit the song, open *Details* and pick the file under *Backing track*.

The track starts when you show the song's first slide, not when you load it. It plays on through
the other slides, *Black*, *Clear* and the next song, until it ends, you press stop in the audio
panel, or a song with another track goes on screen. Jumping to a verse or loading the same song
again doesn't start it over.

### Service packages

A service package is one `.wbservice` file with everything a service needs. Plan at home, send
the file, and the operator gets it all.

**Export:** *Export service…* in the *⋯* beside the service's name saves the open service, named after the
service and its date. The file holds its songs, themes, background pictures and videos, media
files, the songs' backing tracks, and the text of its Bible passages.

**Import:** double-click the file, choose *Import service…* (also in an empty Service tab), or
drop the file on the window. It is added as a new service with its date and opened. Nothing goes
on screen. A notice says what was added. Opening the same file again adds the service again.

- Songs already in the library (same title and lyrics) are reused. If one is there with other words,
  you are asked first, as when you [import songs](#import-songs). One without a backing track
  gets the one in the package.
- A theme that looks the same is reused. One with the same name but another look comes in as
  `<name> (imported)`.
- A passage whose translation isn't installed becomes a custom slide with its verses. Translations are
  matched by name, so give a Bible the same name on every computer.
- A file from a newer version imports what this version understands, and the notice says so.

### Inbox

The inbox watches a shared folder, so services, songs and Bibles sent to you show up in the app.

1. Choose a folder in *Settings → Library → Inbox folder*. Use one shared with iCloud Drive,
   Dropbox or Syncthing.
2. New service packages, song files and Bibles in it appear in the *Inbox* menu in the toolbar, with a
   count. Files in folders inside it are not looked at.
3. Choose *Import* or *Don't import* for each one. It is not offered again.

The folder is checked at launch, every 2 minutes, with *Check the Inbox folder* and with the link
[`worshipbadi://inbox`](#command-urls). Worship Badi never deletes, moves or changes anything in that
folder. If the folder is missing you get one warning and the app carries on.

#### Import new files automatically

Turn on *Settings → Library → Import new files automatically*, and songs and Bibles that arrive from then on
are added without a click. A short notice names them. It is safe during a service: no question opens, your
tab, search and typing stay as they are, and nothing on the screen changes.

| What arrives | What happens |
| --- | --- |
| A new song | It is added. |
| The file of a song the Inbox brought before, with corrected words, title or details | Yours is updated, as with [*Use the new words*](#import-songs): it stays in its services, and words on the screen wait for the next slide. While the song is open in the editor, the file waits until you close that. |
| Other words for a song you wrote or changed here, or an update that needs you to check its arrangement, translation or chords | It waits in the *Inbox* menu. |
| Another file with other words for the same song, such as a sync app's "conflicted copy" | It waits in the *Inbox* menu, unless Worship Badi, since it was started, saw the song's first file leave the folder. A folder that is missing, empty or still syncing doesn't count. |
| A correction that would make a song the same as another one you have | It waits in the *Inbox* menu. |
| A song you have with the same words, where only capitals or details such as the copyright differ | Nothing happens: yours stays as it is, and the file isn't offered. If the Inbox brought the song and you didn't change those here, it is updated. |
| A Bible with a new name | It is added. The translation you use stays, unless you had none. |
| A Bible with the name of one you have | It waits in the *Inbox* menu, because importing it replaces yours. If both are the same, nothing happens. |
| Service packages, Word and PowerPoint files | They always wait in the *Inbox* menu. |

A file is added about a second after Worship Badi first sees it, which without the link or *Check the Inbox folder* can take up to 2
minutes. Plain text, ChordPro and other files that don't show whether they are complete take 10 seconds, in case
the rest is still being written.

Files already waiting when you turn it on, or when you choose another folder, stay in the menu. A file that can't be
read is tried three times, then waits there too. A song or Bible you delete doesn't come back unless its file is sent
again.

A corrected title renames the song when the file keeps its name, or when the old file leaves the folder as the new one
arrives while Worship Badi is running. Otherwise the file is added as another song.

#### PowerPoint slides as they look

Drop a PowerPoint file on the window, or add it with *+* in the *Media* tab. PowerPoint on Windows or
a Mac, or LibreOffice on any system, makes a PDF of it on your computer, and that PDF is added to *Media*, a slide per
page.

- `.pptx`, `.ppsx`, `.ppt`, `.pps` and OpenDocument `.odp` files can be added. A `.pptx` dropped alone asks first:
  choose *Slides as they look*. Several at once, or a folder, are imported as songs; add them with *+* to get
  their slides.
- The slides are pictures: animations, video and sound don't play, and you can't change their words.
- In a `.pptx`, `.ppsx` or `.odp` file, a picture that is only linked to and not in the file itself is left out: insert it
  without a link.
- **You need PowerPoint on Windows or a Mac (2019 or later, or Microsoft 365), or
  [LibreOffice](https://www.libreoffice.org/download/) on any system**, which is free. `.odp` files need LibreOffice.
  Without either, save the slides as a PDF and drop the PDF.
- **On a Mac, macOS asks once** whether Worship Badi may control PowerPoint: choose *Allow*. To change it later, open
  *System Settings → Privacy & Security → Automation* and turn on *Microsoft PowerPoint* under *Worship Badi*.
- LibreOffice from the Mac App Store or as a Linux Snap can't be used, and Worship Badi then says it isn't found: get it
  from its website instead.
- Files are added one at a time, at the foot of the library panel, where *Cancel* stops the one being added. PowerPoint
  or LibreOffice is stopped if it isn't done after two minutes.
- PowerPoint may be open meanwhile: what you have open in it stays as it is. If it is waiting for an answer, such as
  *Save changes?*, or showing slides, finish that first, or Worship Badi gives up on PowerPoint after 15 seconds.
- **While you're live, PowerPoint isn't opened**, as it could cover your screen. LibreOffice still is.
- Save `.pptm`, `.ppsm`, `.potm` and Keynote `.key` files as a PDF, and drop the PDF.

### Drag and drop

Drop files from Finder, File Explorer or your file manager onto the window to import them.

| You drop | What happens |
| --- | --- |
| Song files, song folders, other apps' song libraries | The same import as *Settings → Library*. Songs already here are skipped, or you are asked when the words differ; unreadable files are listed. |
| One Word `.docx` file | Asks what it is: a [sermon](#sermon-notes-to-slides) or a song. Several at once, or a folder, are imported as songs. |
| One PowerPoint `.pptx` file | Asks how to add it: [slides as they look](#powerpoint-slides-as-they-look), [sermon text](#sermon-notes-to-slides) or a song. Several at once, or a folder, are imported as songs. |
| PowerPoint `.ppt`, `.pps` and `.ppsx`, OpenDocument `.odp` | Added to *Media* as [slides as they look](#powerpoint-slides-as-they-look). |
| PowerPoint `.pptm`, `.ppsm` and `.potm`, Keynote `.key` | Left alone. Save them as a PDF and drop the PDF. |
| A Bible file or an eBible.org zip | Imported like *Import Bible…* in the translation menu. |
| A `.wbservice` file | Imported like *Import service…*. |
| Pictures, videos, audio, PDFs | Added to *Media*. |
| Anything else | Left alone, with a notice naming it. |

### Search everything

Press ⌘K (it works while typing too) for one search over everything:

- songs
- Bible passages
- the open service's items
- actions, each with its key: Black, clear text, logo, text instead of the slide, output lock, test pattern,
  a number on each screen, output, practice, stage display, sermon timer, pause or play the video, Sermon Listener, captions,
  next/previous service item, edit this slide, resume where you stopped, new song, new service from a list,
  print, Settings, the tabs, connect a phone or screen, message over the slide, hide audience message, corner
  logo, clear background, clear all, keyboard shortcuts

Before you type, it starts with *Recent*: what was on screen earlier, newest first.

Type a title, a reference (`jn 3:16`) or words from a verse. ↑/↓ and Enter load it with its
first slide ready (a song found by its lyrics: the slide with the matching line), so nothing reaches
the screen until you press *Next*. Esc clears what you typed, then closes the search. On the
*Service* and *Listen* tabs, ⌘F opens it too, and so does *Search* at the foot of the *Service* tab.

### Print

Press ⌘P, or choose *Print…* in the *⋯* beside the service's name. You can print:

- ***Order of service***: the open service's name and date, its items with their numbers, planned times and
  lengths, headings as dividers, each song's writers, key, tempo and arrangement, the passage, countdown or
  custom slide, and your notes in italics.
- ***Lyric sheets for this service***: every song in it.
- ***This song***: the song loaded or being edited. Lyrics follow the song's arrangement, with its
  copyright and CCLI line.
- ***Song index***: every song in your library by title, with its author and key.
- ***One-page guide*** for a new volunteer: the keys that matter, and what to do when the screen
  is wrong.

Pick A4 or US Letter (the default follows your region), margins, text size (18 and 24 pt read well
from a music stand), one or two columns for lyrics and the index, and *Each song on a new page* for lyric
sheets. Your choices are remembered. The guide picks the largest text that fits its page.

For the band, tick *Chords above the words* with lyric sheets or this song. Each chord prints in bold
above the syllable it is played on, chord lines print too, and the key stands under the title. Chords
print in the song's own key: *Transpose for the band* moves them on the stage only.

*Open in Preview* (*Open in PDF viewer* on Windows and Linux) opens the PDF there, where you print
it. *Save PDF…* saves it.

### Slides and themes

**Slides.** The toggle in the slide header switches between a text list and thumbnails, each
slide drawn as it will look on the output. Click a slide to show it.

Text is as large as the theme allows and fits. A line too long for the screen breaks into rows of
similar length. A ⚠ on a slide means its text is small on the screen: split it with a blank line.

**Themes.** The theme menu in the slide header changes the look of what is loaded, the live
slide included. What it sets depends on what is loaded:

| Loaded | The menu sets |
| --- | --- |
| A song, custom slide or countdown | its own theme, or *Song default* for the one set for all songs |
| A Bible passage | the theme every passage uses |
| A song whose service item has its own theme | that item's theme |

*Edit themes…* opens the theme editor. *Settings → Themes* shows every theme: click one to change
it, and *‹ Themes* to go back. *New theme* there starts one from *Standard*, the default look, or from *Easy to
read*: large bold white text on dark blue, from the left, with no italics or shadow.

The buttons beside a theme's name rename, duplicate or delete it, and *Revert* undoes every change since you
opened it. The last theme can't be deleted. The editor has five tabs:

| Tab | Sets |
| --- | --- |
| *Text* | The font, bold, italic, ALL CAPS, colour, largest size, what long lines do and line spacing, and the size, colour and italics of a translation under the words. |
| *Layout* | Where the words sit on the screen, and the margins. |
| *Effects* | A shadow or an outline to lift the words off the background, and the [transition](#transitions). |
| *Bible* | Where a passage's reference sits, its alignment, colour and size. |
| *Background* | A colour, picture or video behind the words. |

*Song*, *Bible*, *Two languages* and *Long line* under the preview choose what it shows.

*Use for songs…* there gives the theme to *All songs*, to those *With a tag*, or to *Songs without a theme* of
their own, new ones too. A theme chosen for a song in a service stays. *Use for Bible* gives it to every
passage. While a slide with the theme is on the screen, a line there says so: changes show straight away.
Deleting a theme says which one takes its place, and *Undo* brings it back to everything that used it.

**Background.** In a theme's *Background* tab, choose a plain *Colour*, an *Image* or a *Video*. *Image* shows the eight
pictures that come with Worship Badi, and *Add…* for a picture of your own. The theme stays as it is until you pick one.
*Darken background* makes the picture or video darker behind the words. A picture can be JPEG, PNG or GIF (on a
Mac HEIC too), a video MP4, MOV or M4V.

**Text size.** *Largest size* (*Settings → Themes → Text*) is a limit: text shrinks below it when
a slide's lines are long or many. Each slide of a song is sized on its own, as large as it fits.
Turn on *One size per song* to keep the text from changing size between slides: they all take the
smallest size any of them needs. To make a slide's text larger, break its longest line in two.

*Long lines*, under *Largest size*, says what a line of a song too long for the screen does:

| Choice | A long line |
| --- | --- |
| *Keep on one row* | gets much smaller before it breaks into rows. |
| *Automatic* | gets a little smaller, then breaks into rows. |
| *Keep text big* | breaks into rows before its text gets smaller. |

Whatever you choose, all the words stay on the screen. Bible passages always break to keep their text big.

### Output

The output is what the audience sees.

#### Open it

Pick the display in the menu beside *Start projecting*, then press ⇧⌘O. A borderless window covers that display. On
your own screen it opens as a normal window. With more than one output
([More outputs](#more-outputs)), ⇧⌘O and *Start projecting* show or hide all of them together.

On some Linux desktops (GNOME, and any X11 session) the app can't put a window on a display
itself, and says so when you show the output. The output then opens as a window with a bar
across its top naming the display it is for: drag it there by the bar, then click *Fill screen*
(or double-click it, or press F11). Esc, F11 or a double-click in it makes it a window again.
Your keys keep driving the slides. Hiding and showing the output opens the windows afresh, so
during a service use *Black* or *Clear* instead. The stage display works the same way.

The right-hand pane shows what is live and what is next. Its heading says what the audience sees:
*On the screen* with a red dot, or *Not projecting*, *Words hidden*, *Black*, *Logo*, *Practice* and so on.
Beside it is where you are ("2 of 4"). The slide's row and its item in the service say *LIVE* only
while the audience really sees the words; otherwise they say why not, such as *WORDS HIDDEN* or *HIDDEN*.
Under the previews are *Previous* and *Next* buttons that work like the arrow keys. They stay in the
same place whatever is loaded.

#### Clear, Black, Logo and Lock

| Button | Key | What it does |
| --- | --- | --- |
| *Clear* | Esc | Hides the text and keeps the background. With nothing on screen it does nothing. |
| *Black* | `.` or ⇧⌘B | Fades everything to black. It stays black while you move between slides, until you press it again. |
| *Logo* | L | Shows your church's logo. Press L again, or show any slide, to hide it. Your place in the song and the slide that is ready are kept. |
| *Lock* | ⌘L | Locks the output. Until you unlock it, nothing but *Black* changes what the audience sees. You can still load, search and edit. *Next* then reads *Unlock*: press it to unlock. |

These four buttons keep their place. While one is on, it is filled. Press it again to turn it off.
In a narrow window more of the buttons at the top show only their icons; hover for their names.

To set the logo, pick a theme with the logo as its background in *Settings → Outputs → Logo
screen*.

#### Quick text

⌘T, or *Text instead of the slide…* in the menu beside *Clear*, opens *Quick text*. Type a line and press Enter
to show it at once in the default song theme (Esc cancels). It isn't saved, and the next slide or Esc takes it
away.

#### Message for the audience

⌘J, or *Message over the slide…* in the menu beside *Clear*, opens *Message for the audience*, for notices such
as "Parent of child 42 please come to the nursery".

1. Type a message or pick a saved one; two examples come with the app. A `{}` in it asks for the *Number or
   name* to fill in (the child's number).
2. *Show* puts it in a band across the bottom (or top) of the output, over whatever is on screen.
3. It stays up while you change slides or items, until you hide it (the *Message* pill in the
   toolbar, or ⌘J → *Hide message*), or after the minutes you set in *Hide after*.

In the same dialog you can save messages (saving under a name you already used updates that
one) and delete them. *How messages look* opens the position, text size, *Scrolling text* and *Hide after*
(minutes; 0 keeps the message up). With *Scrolling text* the message moves across, and *Scrolling speed* is
*Slow*, *Normal* or *Fast*; it stands still with Reduce Motion.

*Black* covers the message. The stage display tells the musicians *On screen: …*.

#### Hide one thing at a time

The menu beside *Clear* hides more than the words, and shows a [quick text](#quick-text), a
[message](#message-for-the-audience), the corner logo or, on a Mac, [captions](#captions):

| Item | Does |
| --- | --- |
| *Clear text* (Esc) | Hides the words. Esc again brings them back. |
| *Clear background* | Puts black behind the text. Press again to bring the background back. Showing the logo turns it off. |
| *Hide audience message* | Hides the message for the audience. |
| *Corner logo* | Shows or hides your corner image, chosen in *Settings → Outputs → Corner logo*. |
| *Clear all* (⇧Esc) | Text, background, message, corner logo and captions at once. *Black* stays as it is. Esc then brings the text back. |

The corner logo stays up while you change slides. It never shows on the stage display or in the
slide thumbnails. Its corner, size, margin and opacity are in *Settings → Outputs* too.

#### Set up the projector

The menu beside *Start projecting* helps you set up the screens:

- *Show a number on each screen*: each display shows its number, and the names of the outputs on it, for
  3 seconds. Where the app can't place windows (see [Open it](#open-it)) a notice says so
  instead, and the display menus name each display by its size.
- *Show test pattern*: a grid, circles, grey steps, colour bars and the safe-area edges, for
  lining up the projector. Esc or the next slide takes it away. It can't be picked while a slide is up.
- *Window (for OBS or recording)*: the output as an ordinary window ([Streaming and OBS](#streaming-and-obs)).
- *Practice*: try a service with nothing on the audience's screen ([Practice](#practice)).
- *Screen settings…*: opens *Settings → Outputs*.

#### Transitions

Each theme sets how its slides come in (*Settings → Themes → Effects → Transition*): Fade, Cut,
Slide, Zoom, or Rise, line by line. *Preview* plays it. *Transition time* sets how long it takes; at
its lowest it is a hard cut. With Reduce Motion on (in Windows, *Animation effects* off), every style crossfades.

#### If the projector disconnects

A loose cable or a power cycle is handled for you:

1. The output window closes at once, so it never lands on your own screen, and *Black* turns on.
2. The heading of the right-hand pane says *Projector disconnected*. Your place in the song or passage is kept.
3. When the same display comes back (or, if you never picked one, any display other than
   yours), the output reopens on it, still black.
4. Press `.` or *Black* when you want the audience to see it.

Where you place the output yourself ([Open it](#open-it)), it comes back as a window, still
black: drag it onto the projector and click *Fill screen* again. On X11 the app isn't told about
a projector unplugged, so none of this happens there.

Picking another display meanwhile opens the output there. A change of resolution, or waking the
computer, refits the output to its display. Any other output whose display disconnects closes and
comes back when that display does, without turning anything black. Until then the right-hand pane says
*Not connected* with its name, under the live slide.

### More outputs

Add an output for an overflow room, a lobby TV or a livestream in *Settings → Outputs*. Each
output has:

- a name
- an on/off switch
- where it shows: a display, *Any free display*, or *Window (for OBS or recording)* (an ordinary
  window whose picture stays 16:9 as you resize it)
- a *look*

The first output is the one the menu beside *Start projecting* sets, and the only one that turns black
when its projector disconnects. A video's sound plays from the first output that is on and on a
display; the others stay silent. A new output is off until you turn it on. *Remove* asks first if the output is
showing, and *Undo* brings it back.

#### Looks

Open *Looks for streaming and extra screens* at the end of *Settings → Outputs*. A look decides how
an output draws what is live:

- in the slide's own theme or another one
- with *The theme's own* background, black, a *Plain colour* for a chroma key (green, blue or magenta) or
  transparent (window outputs only)
- with or without the text, media, message, corner logo (*Overlay* there) and captions

| Built-in look | Shows |
| --- | --- |
| *Full* (the default) | Everything. |
| *Lower third on green* | The words in the *Lower third* theme on green, with captions. |
| *Text only* | The words on black. |

*New look* copies any look for you to change, rename or delete. It also sets:

- *Bible passages*: another theme for passages on that output
- *Most lines per slide*: at most 1, 2 or 3 lines of a song on that output, for a stream. A longer slide's lines are
  joined, "line one / line two", and shrink to fit. You press no extra keys, and passages stay as
  they are.

Black, Clear, Clear all, the logo, quick text, the test pattern and the lock act on every
output. On a plain-colour or transparent look, Black takes the words away and leaves the key
colour, so the camera picture stays clean.

### Streaming and OBS

There are two ways to put lyrics over your camera picture. The first needs no window and no chroma
key, and is ready for OBS, vMix or any mixer that can show a web page:

1. In *Settings → Phones and screens*, turn on *Let phones and screens connect*.
2. Beside *Words for a video stream*, click *Copy*.
3. In OBS, add a *Browser* source, paste the address, and set its size to your video's (for example
   1920 × 1080). Put it above your camera source. In vMix, add a *Web Browser* input.

The words come with nothing behind them, at the bottom of the picture, in the *Lower third* theme:
edit that theme in *Settings → Themes* to change their look. Black, Clear and the logo take them
away, and pictures, videos and messages for the audience never show there. If the connection breaks, the
words go away after a few seconds instead of staying up over the sermon. On another computer, use the
second address shown. If OBS was open before Worship Badi, use the source's *Refresh* button once.

The other way captures an output's window:

1. In *Settings → Outputs*, add an output with *Window (for OBS or recording)* and a look such as
   *Lower third on green*.
2. Turn on the outputs (⇧⌘O).
3. In OBS, add a *Window Capture* source (on a Mac, *macOS Screen Capture* works too) and pick the
   Worship Badi window with the output's name.
4. Add a *Chroma Key* filter to it, with the key colour type set to the look's colour (Green by
   default).
5. Put it above your camera source.

With a *Transparent* look you can skip the filter: the window's empty areas are see-through to
the capture. If OBS shows them black instead, use a look with a *Plain colour*.

Keep the window at the size you want to capture, and not fully covered (macOS pauses drawing a
window nobody can see). Worship Badi sends nothing over the network for this way: OBS reads the
window from your computer.

### Stage display

The stage display (⇧⌘M) is a plain black screen for the band and singers. Nothing it does
changes what the audience sees.

It shows:

- the slide on screen now, in large type, with its song and section (for example
  *Verse 2*)
- the slide coming next (what the *NEXT* preview shows), dimmed below it
- the next service item, with its planned length
- the time of day
- a running countdown's time left
- the loaded item's time left, when it has a planned length (amber in its last minute, red with
  the overtime past it)

When you clear the text or go black, the band still sees the words, marked *CLEARED* or
*BLACK*. Under the logo or the test pattern it keeps the words too, marked *LOGO* or *TEST PATTERN*. A message for the audience reads *On screen: …*.

#### Choose its display

- Pick its display with the *Stage* menu in the toolbar, or *Off*. The display that shows the
  output is listed but can't be picked.
- On another display the stage covers the whole screen. On your own screen it opens as a normal
  window, and closing that window turns it off.
- ⇧⌘M turns it off, or on. It turns on on a display that is neither yours nor the output's, or
  on yours if there is no such display.
- The choice is remembered: it comes back on its display at the next launch.
- If its display disconnects, the stage closes at once and reopens when the display comes back.
  It also steps aside, with a notice, if the output moves onto its display.

#### Layouts

*Stage → Layout*. The choice is remembered. Only *Chords* and *Whole song, chords* show chords.

| Layout | Shows |
| --- | --- |
| *Lyrics* | Everything listed above. |
| *Lyrics, large* | Only the slide on screen, as large as it fits. |
| *Next up* | The slide now and the next one at the same size, for singers. |
| *Timer* | A huge clock and the timers, for the pulpit. |
| *Chords* | The slide now and the next one, with each chord in blue above the syllable it is played on. Slides without chords look as in *Lyrics*. |
| *Whole song* | Every slide of the song in the order it is played, the one on screen bright. It moves along by itself, and stays on the song on screen while you load the next one. If a slide is too tall, the stage display sets the whole song smaller to show all of it; on a tablet, scroll or pick a smaller *Text size*. Countdowns, pictures and videos look as in *Lyrics*. |
| *Whole song, chords* | The same for the band: every slide with its chords as in *Chords*, and the lines of only chords too. Slides without chords look as in *Whole song*. |

An item can have a layout of its own, such as *Timer* for the sermon: right-click it in the service →
*Change for this service only…* → *Stage layout*, or open the editor of a custom slide or countdown. The stage
has it while that item is on screen, then goes back to the one chosen in the menu (*As chosen in the Stage
menu*). A tablet that chose its own layout ([This screen](#wireless-stage-display)) keeps that.

Three more choices change how these look, and are remembered. *Settings → Stage display* has them all, with a preview of
what the band sees. *Text size* and *Next slide* are in the *Stage* menu too, beside *Layout*.

- *Text size*: *Normal* keeps a long line on one row, smaller. *Large* breaks it instead, so the letters are larger. Bible
  passages break already, and *Whole song* and *Timer* have sizes of their own.
- *Next slide*: *Whole slide*, or only its *First line*, which leaves more room for the slide now. Of a long Bible verse it
  shows the first words. It works in *Lyrics* and *Chords*.
- *Colour of the words*: *White*, *Warm* or *Yellow*, for the slide now. Chords, timers and messages keep their own
  colours.

#### One language

For songs and passages in two languages, *Stage → Language* (also in *Settings → Stage display*) picks what the stage
shows: *Both*, *First language only* or *Second language only*. The audience still sees both. A slide without the language you
picked shows what it has, and in the layouts with chords a slide that has them is always in the original words.

#### Transpose for the band

*Stage → Transpose for the band*: *Down a semitone*, *Up a semitone* and *Reset* move the chords
on the stage only (*Chords* and *Whole song, chords*), for a capo or a singer's key. The header shows, for example, *Transpose +2*.
The song itself doesn't change, and the transpose starts at none at each launch.

#### Timers

The *Stage* menu has a *Service timer* and a *Sermon timer*. Both count up (12:34, then 1:02:03 past
an hour). Start, pause and reset them there.

- ⇧⌘T starts or pauses the sermon timer. So does clicking it at the bottom right of the window.
- Pick the *Sermon length* under *Stage → Sermon timer*, 10 to 60 minutes (30 unless you change it). The window
  shows the time and the length, *12:34 / 30:00*, in the same colours as the stage. On the stage the sermon
  timer turns amber in the last 5 minutes and red past the length, then shows the overtime (+3:12).
- Running timers show beside the stage's clock. The window has the time of day and the sermon timer at the
  bottom right, and the service timer between them while it runs.
- Timers start from zero at each launch.

#### Stage message

*Stage → Stage message…*: type a message, or click a preset (*Repeat chorus*, *One more time*,
*Wrap up*, *5 minutes*, *2 minutes*) to send it at once. It shows large in an amber banner on
the stage only, flashing for 3 seconds (steady with Reduce Motion), until you clear it there or with
*Stage → Clear stage message*. The audience never sees it.

### Wireless stage display

A TV, tablet or phone can show the stage display in its web browser, with no cable and nothing
to install. It shows the same layout, slides, timers and message as the stage display.

1. Open *Connect a phone or screen* from ⌘K (on a Mac, also the app menu) and click *Turn on*. Or turn on
   *Let phones and screens connect* in *Settings → Phones and screens*, then click *Show how to connect…*.
2. On the device, scan the code with its camera, or type the address shown (for example
   `192.168.1.20`) into its browser and choose *Stage display*. On a Mac, `name.local` works too and keeps
   working when the address changes.
3. The device must be on the same Wi-Fi as this computer. The dialog counts the screens connected.

- The first time, the computer may ask whether Worship Badi may accept incoming connections:
  allow it, or screens can't connect.
- On a tablet or phone used as a stage display, turn off auto-lock so its screen stays on. Where the
  browser can, the button with four corners fills the screen, and leaves it again.
- *This screen*, the button in its corner, changes that device only and is remembered there. Pick
  its own *Layout* (the guitarist reads *Chords* while the singers read *Lyrics*), its own *Text size*,
  *Next slide*, *Colour of the words* and *Language*, and *My chords*: steps up or down for that player alone, on top of *Transpose for the
  band*. Steps down also read as a capo: *−2 · Capo 2* means put the capo on fret 2 and play the
  chords shown. *Same as the computer* goes back. On a TV, use the remote's arrows, OK and Back.
- In *Whole song*, with or without chords, a player can scroll ahead; the next slide brings the page back. *This screen*
  then has *A−* and *A+* for its text size.
- If the computer goes to sleep or the app quits, the screen shows *Reconnecting…* and catches up
  by itself when the app is back.
- It is off until you turn it on, and nothing goes to the internet: the app only answers the
  devices on your network. While it is on, the port is under *Settings → Phones and screens → Advanced*; leave it empty
  unless another program needs the same one.

### Words on people's phones

People in the room can read the words on their own phone or tablet, in its web browser: useful for
someone who can't see the screen, or who reads better in larger type.

1. In *Settings → Phones and screens*, turn on *Let phones and screens connect*, then *Show the words on people's
   phones*. It is off until you turn it on.
2. *Show how to connect…* now has a third code, **People's phones**, and the address under it (for
   example `192.168.1.20/words`) to tell people. To show the code on the big screen like any picture, click
   *Add to Media* beside *QR code for people's phones*. Add it again if the computer's address changes.

- The page shows the live slide with its copyright line, the Bible reference, and messages for the
  audience. It never shows the next slide, stage messages, timers or notes. During a picture or video
  it only says that one is on the screen.
- **It follows the output:** while the output is hidden, black, cleared or in [*Practice*](#practice), the phones
  show nothing. A church without a projector turns on *Also while the output is hidden* under the switch.
- Each person picks the text size, the colours (*Dark*, *Light* or *Warm*, under the half-filled circle), and on a Mac
  whether to read the live captions too. The buttons fade after a few seconds, so the words have the whole screen: tap
  the words to bring them back, or to hide them.
- *Colours to start with*, under the switch, are the ones the page opens in. Whoever picks their own keeps them; *Reset*
  on the phone goes back to yours.
- Type your *Church name* there to show it on the page while there are no words. Leave it empty to show none.
- The last button fills the screen with the words, and leaves it again. An iPhone's browser can't do that, so it isn't
  there on an iPhone.
- Up to 400 phones can read along. There is no PIN: **anyone on your Wi-Fi can open the page.** They
  can only read; they can't change anything.
- **Check your licence first.** A licence to project songs may not cover showing them on people's
  phones: ask your licence provider.
- Many guest Wi-Fi networks keep phones from reaching other devices. If the page doesn't open, that is
  usually why.

### Phone remote

A phone can run the slides from anywhere in the room: a volunteer at the back, the worship leader
on stage. It uses the phone's web browser; there is nothing to install.

1. Open *Connect a phone or screen* from ⌘K and click *Turn on*.
2. Scan the **Phone remote** code with the phone's camera and open the link. That's all: the
   phone is signed in and remembers it, also after the computer restarts.
3. Without the code, open the address shown with `/remote` after it (for example
   `192.168.1.20/remote`) and type the six-digit PIN from *Settings → Phones and screens*.

- **Live** shows what is on screen and what comes next, with *Black*, *Clear* and
  *Logo*. Tap a slide to show it, or *First slide* and *Last slide* to jump. While the audience doesn't see it,
  its row says why as on the computer (*HIDDEN*, *BLACK*, *WORDS HIDDEN*…), and a bar says when the output is
  hidden. The big *Next* and *Previous* at the bottom work from every tab.
- **Service** lists the service, marked as on the computer: *LIVE* is on screen (or its row says why it isn't seen),
  *OPEN* is ready. Tap an item to load it, or use *Previous item* and *Next item* (nothing shows until *Next*).
  *Change order* gives arrows to move items and × to remove one; *Undo* brings it back. The computer shows what
  a phone changed.
- **Bible** finds a passage: type a reference such as `jn 3:16`, `ps 23` or `1 cor 13:4-` (no
  colon needed: `jn 3 16` works too; so do lists such as `jn 3:16,18`), or words such as `the lord
  is my shepherd`. Or tap *Books*, then a book, a chapter and a verse. Each result has three buttons: *Open*
  gets it ready on the computer (the next *Next* shows it), *Show* puts it on screen at once, and *Add* puts it
  at the end of the service. While a passage is up, *Add next verse* adds it to the screen and *All verses*
  opens its verses on the Live tab. The translation's name at the top switches the translation, on the computer
  too.
- Passages you used stay at the top of the Bible tab on that phone. Tap the star to pin one, so a
  preacher can line up the sermon's verses beforehand without changing anything on the computer.
- **Songs** searches the song library (an empty search lists the songs) and shows the matching lyric
  line, or the closest songs when none matches. Tap a song for *Open*,
  *Show* (its first slide on screen) and *Add* (to the end of the service); after *Open* or *Show*
  the Live tab opens, so you can tap straight to the chorus.
- **Tools** has the sermon and service timers (*Start*, *Pause*, and a small *Reset* under the
  time); they are the same timers as the computer's *Stage* menu, so the stage display follows.
  *Stage message* sends a short note only the band and preacher see: type it and tap
  *Send*, or tap a ready-made one such as *Wrap up*; *Clear* takes it down. *On the screen* turns
  the corner logo (*Overlay* there) and, on a Mac, captions on and off. *Themes* picks which theme the loaded service
  item uses (a song item, custom slide or countdown, only in this service), and the theme for
  songs and for Bible passages.
- The phone can choose among the themes you already have, but it can't change how a theme looks,
  edit songs (a song's own theme included) or change any other setting. When you lock the output
  (⌘L) everything the audience would see greys out and does nothing, the theme pickers too;
  timers and stage messages still work. If a song or slide has unsaved edits, loading something
  else makes the computer ask about them first, and the phone says so. *Next* never asks.
- The phone must be on the same Wi-Fi as the computer. If it says *Can't reach the computer*,
  check that first.
- *New PIN…* in *Settings → Phones and screens* signs every phone out; they then scan the new code or type the
  new PIN. Five wrong PINs make a phone wait a minute; a phone that was already signed in then
  reconnects by itself.
- The code's link holds the PIN. The phone takes it out of the address bar, but its browser's
  history may still keep the link: *New PIN…* makes an old link useless.
- To keep it on the home screen, use the browser's *Add to Home Screen*. On an iPhone, the home
  screen app asks for the PIN once more, the first time.

### Sermon Listener

The Sermon Listener hears the Bible references the preacher says and lists them for you. It needs a
Mac: on Windows and Linux the app hides it, and [Captions](#captions) too.

**Turn it on** with ⇧⌘L (it works while typing too), or *Start listening* in the *Listen* tab. While it
is on, a microphone shows in the toolbar, and its tooltip names the language. Press ⇧⌘L or click it to stop.
It is off at every launch and never starts by itself.

**What you see.** References such as "John three sixteen", "Romans 8:28" or "First Corinthians
thirteen four through seven" appear in the *Listen* tab, newest first, with the verse text from
the Bible tab's translation and the words heard around it.

**Load one** with Enter (the selected row, else the newest), a double click, or *Open*. The
passage loads with the verse ready; nothing reaches the screen until you press *Next*.

**Verses without the book.** After a reference, "verse 30", "verses 8 to 10", "chapter 5 verse 3"
and "the next verse" are listed in full, in the same book (in English). Before any reference is
heard, they go on from the passage you have loaded.

**Verses quoted without a reference.** When the preacher says about eight words of a verse ("for
God so loved the world, that he…"), the verse is listed too, marked *Matched by words*. It is found in the
Bibles you have imported, so it needs the translation the preacher quotes, or one close to it. A
passage read aloud stays one row. Now and then it can be the wrong verse: look before you load it.

The same reference heard again within two minutes stays one row. The list keeps the newest 100. *Empty list*,
the bin above it, empties it; *Undo* or ⌘Z brings the references back.

#### Microphone, language and privacy

- Speech is recognized on this Mac only. Audio never leaves it, and neither audio nor text is
  recorded.
- The first time, macOS asks to allow the microphone and speech recognition. If you said no,
  allow them in *System Settings → Privacy & Security*.
- Pick the language in *Settings → Listener and captions*. The list shows the dictation languages
  installed under *System Settings → Keyboard → Dictation* that work offline (English variants
  on most Macs).
- A language without an offline model is refused, never sent to a server.
- Pick the microphone there too: *System default*, or one that is connected, such as a USB mixer.
  It is used from the next start. If it isn't connected then, the app says so and uses the
  system's default.
- While listening, the bars at the top of the *Listen* tab show how loud the microphone is. If they
  stay flat while someone speaks, check the microphone.

### Captions

Captions (Mac only) show what the preacher says, as they say it. The last lines appear on the output and
in the *LIVE* preview, with older words scrolling off the top. Chinese and Japanese, which have no
spaces, break into lines between characters.

**Turn them on** with ⇧⌘C, the *Captions* switch in the *Listen* tab, ⌘K, or
`worshipbadi://captions` (the key works while typing too). They are off at every launch.

- Turning captions on starts listening if needed. Stopping listening takes them down.
- They stay up across slides.
- *Black* covers them, and the test pattern hides them.
- ⇧Esc (*Clear all*) takes them down; listening goes on.
- The output lock applies to turning them on and off.
- With a message for the audience on the same edge, they sit just above (or below) it.

Captions are made by the Mac's speech recognizer, so they can be wrong. Like the listener,
nothing is recorded.

*Settings → Listener and captions → Captions* sets the lines (1–3), top or bottom, text size and
background, and whether the stage display shows them too (off unless you turn it on).

### Settings

Open Settings with ⌘, or the gear. Changes show on the output straight away.

| Page | Holds |
| --- | --- |
| *General* | Light or dark appearance, [the window's background](#window-background), [text size](#text-size), the interface language, lines per song slide, CCLI licence number (another licence with its name: "OneLicense A-701234"). |
| *Themes* | The theme editor. |
| *Outputs* | Outputs and looks, the logo screen, the corner logo's image, corner, size, margin and opacity. |
| *Stage display* | [The stage display's](#stage-display) layout, text size, next slide, colour of the words, language and sermon length, with a preview. |
| *Library* | The library's files and backups, the song usage report. |
| *Phones and screens* | Letting phones and screens connect ([Wireless stage display](#wireless-stage-display), [Phone remote](#phone-remote)), the PIN for the phone remote, [the words for a video stream](#streaming-and-obs) and [on people's phones](#words-on-peoples-phones) with the colours they start in and the church name, and the port. |
| *Listener and captions* | The Sermon Listener's language and microphone, and how captions look (Mac only). |

The interface language can be System, English, Filipino, Español, Português (Brasil), 한국어 or
Bahasa Indonesia. The translations are machine-made, so wording may be rough.

#### Window background

*Settings → General* also sets what is behind Worship Badi's own windows. The audience never sees it.

- *Window background*: pick one of eight, or *Add…* for a picture of your own. Worship Badi keeps a small
  copy in your library, so it is in your backups and your file is not touched. The × on it removes it.
- *Tone*: *Soft*, *Muted* or *Neutral*, from the most colour to the least.
- *Blur*: how soft the picture is. The words stay readable at any setting.

While the system is set to a contrast theme (Windows), or to *Increase contrast* or *Reduce transparency* (Mac),
the panels are solid, with clear edges and no picture.

#### Text size

*Settings → General → Text size* sets how large the words, buttons and lists in Worship Badi's own
windows are, at once: *Small* is an eighth smaller than *Normal* and shows more at a time, *Large* is
a quarter larger. What the audience, the stage display and the phones show and what you print stay
the same. Until you choose one, a Windows or Linux computer set to larger text starts with *Large*, and one set
to smaller text with *Small*.

In a small window some buttons show only their icon, more of them with *Large*; point at one to read
what it does. A larger window brings the words back.

#### About

At the end of *Settings → General*: the version, *Licences…* for whose work is in the app and on what terms,
the list of [keys](#keys), and the folder with the [logs](#privacy-and-diagnostics).

### Library

Everything here is in *Settings → Library*.

#### Import songs

*Import…* adds songs from one or many files. To bring in a whole folder of songs, open it there, click one
of its files and select them all (⌘A, or Ctrl+A on Windows and Linux); on a Mac you can also pick the folder itself.
*Import songs…* in an empty song list does the same.

| Format | What comes in |
| --- | --- |
| Plain text | The first line is the title. Lines like `Verse 1`, `Chorus` or `Bridge:` start sections. Chord sheets with chords above the words get them inline. |
| CCLI SongSelect lyrics `.txt` | Song number, writers and copyright come from the footer. |
| CCLI SongSelect `.usr` | The same, plus key and themes (as tags). |
| OpenLyrics `.xml` | With its verse order and chords. Verses in a second language become the song's translation. |
| ChordPro (`.cho`, `.chordpro`, `.chopro`, `.pro`) | Chords are kept, tabs are dropped. `{transpose}` moves the chords and the key; `{capo}` goes in the notes. |
| OnSong `.onsong` | With its key, tempo, CCLI number and section labels. The capo goes in the notes. |

OpenSong song files are read too.

It also reads other presentation apps' songs, with their title, writers, copyright, CCLI number
and, where the app keeps one, the section order:

| App | What to pick |
| --- | --- |
| OpenLP | The library, `songs.sqlite`. Chords are kept. |
| EasyWorship 6 or 7 | `Songs.db`. `SongWords.db` must be in the same folder. Section labels are kept in any language. |
| ProPresenter 6 and 7 | `.pro6` and `.pro` presentations. |
| FreeShow | `.show` files. |
| VideoPsalm | Songbooks, `.json` or `.vpc`: every song in them, with its songbook and number. |
| FreeWorship | The song files in `%AppData%\FreeWorship\Data\Songs`, and its King James and American Standard Bibles. Its services and paid Bibles can't be imported. |
| PowerPoint `.pptx` | One song per file, a slide per slide. The file name is the title. |
| Word `.docx` | One song per file, read like a text file. |

Pictures and formatting in PowerPoint and Word files are left behind. To show a PowerPoint file's
slides as they look, add it to [Media](#powerpoint-slides-as-they-look).

A song whose title and lyrics are already in the library is skipped. Files that can't be read
are listed afterwards, each with the reason.

When a song with the same title is already there with other words, such as a corrected verse, you are
asked once for all of them. "(Live)" in the title makes it another song.

- *Use the new words* changes the words, and the details the file brings. The song stays in its
  services and keeps your theme, lines per slide, backing track, tags, notes and named arrangements. If the
  new words have no chords, the chords you added go with the old words. The question names those songs,
  and the ones whose arrangement or translation to check afterwards.
- *Keep mine* changes nothing. Esc does the same, but a file from the [Inbox](#inbox) then stays there, to ask
  again later.
- *Keep both* adds the new ones as songs of their own.

Words on the screen never change by themselves: the new ones show from the next slide you go to. The
old words wait in [Recently deleted](#recently-deleted) for 30 days. If you were editing the song,
saving your edits adds them as a second song.

#### Find duplicates

*Find duplicates → Find…* lists songs that are probably one song imported twice, most likely first.
Two songs match when they have:

- the same title or alternate title, ignoring case, accents, punctuation, a leading "The" and a
  bracketed "(Live)", or
- the same opening lines and mostly the same lyrics.

Each song is shown with its writers, key, first line, how often it was shown and the services
using it.

1. Pick the song to keep.
2. *Compare lyrics* shows them side by side.
3. *Merge…* shows what will happen before you confirm. The others' service items, song usage
   and named arrangements move to the kept song, its empty details are filled from them, and
   they go to [Recently deleted](#recently-deleted) for 30 days.

*Not duplicates* hides the group for good, until another song joins it.

#### Recently deleted

Songs you delete or merge stay here for 30 days. The list is there while it holds something. *Restore* puts one back as it was, in the services
it was in too. A merged song comes back on its own: its service items and usage stay with the song
you kept. Older ones are gone for good the next time the app starts.

A song an [import](#import-songs) gave new words is listed too, *as it was before* that day. *Restore*
puts the old words back, and the newer ones take their place in the list.

#### Export songs

*Export songs* saves every song in a folder you pick, for other software or as a readable copy.

- *OpenLyrics…* writes `.xml` files. Importing them brings back the title, alternate title,
  writers, copyright, CCLI number, key, tempo, song book, tags, notes, default arrangement, lyrics, chords and
  translation.
- *ChordPro…* writes `.cho` chord sheets for the band's apps: title, writers, key, tempo,
  copyright, CCLI number, sections and chords. It does not write the arrangement.

#### Back up and restore

- *Back up…* saves songs, Bibles, themes, settings and backgrounds in one `.zip` file.
- *Restore…* checks a backup, then replaces the library with it and restarts, which closes the
  output and loses unsaved edits: the question before it says so. The library it
  replaces is kept in a `before-restore-…` folder next to `library.db`. Backups from a newer
  version of Worship Badi are refused. If a backup looks damaged but can still be read, the question says so,
  and you decide. Theme backgrounds come back too, even on another computer. If the
  backup holds no media files, the ones you have now stay in place.
- *Automatic backups* (on until you turn it off) saves a backup once a day, when the app starts or
  while it stays open. Files are named `Worship Badi backup <date time>.zip`; *Show* opens their
  folder. *Backups to keep* (1 to 100, 10 by default) deletes older automatic backups there; nothing else in the
  folder is touched.
  - Until you choose a folder, backups stay on this computer, in the `backups` folder next to the
    library. They hold songs, Bibles, themes, services and settings, not backgrounds and media files.
    A notice reminds you of this once.
  - *Choose…* picks another folder. An external or cloud-synced one still has your backups if the
    computer fails. Backgrounds and media files are then backed up too: copied once into a
    `Worship Badi backup media` folder beside the backups, which they all share, so a big video is
    stored once, not once a day. Media files no backup there uses any more are deleted (one you
    renamed or copied to keep counts).
  - Restore an automatic backup from that folder, with the media folder beside it. If some media files
    are missing or damaged there, the restore names them before you confirm and brings back everything
    else.
  - If the folder is missing (say, an unplugged drive) you get one warning and the app carries on.
  - Before each automatic backup Worship Badi checks whether the library file is damaged. If it is, you get a
    warning (at most one until you quit the app), and no older automatic backup is deleted while the damage is there. The new
    backup is still made if the library can be copied, so it may hold the damage too. The check finds a broken
    file, not a wrong word in a song.
  - Automatic backups made by earlier versions hold their media themselves and still restore.

#### If your library doesn't open

If the library file is damaged, Worship Badi says at the start that it can't open your library:

1. Restart the computer and open Worship Badi again.
2. If it still doesn't open, choose *Restore from backup…* and pick a backup. The message names the folder of the
   automatic backups on this computer, if there are any, and on a Mac the file picker starts there. On Windows,
   paste that path into the picker's *File name* box.
3. Choose *Restore and restart*. The damaged library is kept in a `before-restore-…` folder next to
   `library.db`.

The same message comes when `library.db` is empty but there are backups beside it. If a restore can't be finished,
Worship Badi puts everything back as it was and says so.

The button isn't there when a backup wouldn't help: a newer version of Worship Badi saved the library, another
program is using it, the disk is full, or the app may not open the file.

#### Go back to an earlier version

Some new versions change how the library is stored, and an earlier version can't use the changed
library. Before such a change Worship Badi copies your library into the `backups` folder next to
`library.db` ([where that is](#privacy-and-diagnostics)), as `Worship Badi before update <date time>.zip`.
It keeps the newest 3. The copy holds songs, Bibles, themes, services and settings; pictures, videos
and sounds stay in the `media` folder, which an update doesn't change. If the copy can't be made (a full
disk, say), the reason goes to `errors.log` and the update goes on without it.

To go back:

1. Quit Worship Badi and install the earlier version, but don't open it yet.
2. Open the folder that holds `library.db`. On a Mac: in the Finder, *Go → Go to Folder…*, then
   `~/Library/Application Support/worship-badi`.
3. Make a folder named `newer` there and move `library.db` into it, so you can still return to it. Move
   `library.db-wal` and `library.db-shm` with it if they are there.
4. In `backups`, unzip the newest `Worship Badi before update` file and move the `library.db` inside it
   next to the `media` folder. Leave the `media` folder as it is.
5. Open Worship Badi.

Songs and services added since the update are only in the library in `newer`. Don't use *Restore…* in
version 0.2.1 or earlier for this copy: those versions would put your backgrounds aside.

#### Inbox folder

*Inbox folder* (off until you choose one) watches a shared folder for service packages, songs and
Bibles. *Turn off* stops it. *Import new files automatically* (off until you turn it on) adds the songs and
Bibles that arrive without asking.

### Song usage

Each song shown on the output is noted once per day. *Export…* beside *Settings → Library → Song
usage report* saves a CSV file for your CCLI report:

- Pick the days, from and to. It starts with this year; *Last year* is one click.
- *Export…* saves one row per song: title, author, CCLI song number, copyright, the number of days
  it was shown, and the first and last of them.
- *Only days that had a service* leaves out rehearsals. Date your services for it
  (*Set date…*). The dialog says how many days it leaves out.
- *Export day by day…* saves every song and day on record, whatever the dates.

## Keys

⌘/, *Show…* at the end of *Settings → General* or, on a Mac, *Help → Keyboard Shortcuts* lists every
key in the app, grouped, with a search field. On a Mac the menu bar has the live controls too, under
*Live*.

- PgUp and PgDn, which presentation clickers send, move the slides in every window of the app,
  whatever you are doing: typing lyrics, in a dialog or in Settings. They don't scroll a text box.
  A clicker button that sends another key, such as `.` or F5, can't do that.
- The arrows, Enter and Esc go where the focus is. In the service list or the slides, reached with
  Tab, ↑ and ↓ select a row and Enter opens or shows it. Esc closes a menu, dialog or search box
  first, and only then clears the screen.
- Keys with ⌘ work while you type in a field of the main window. All other keys are text while
  you type, and belong to the dialog while one is open.
- On Windows and Linux every ⌘ key is Ctrl and ⌥ is Alt (⇧⌘O is Ctrl+Shift+O), and the
  app shows keys that way. There is no Ctrl+Q: close the window or press Alt+F4. Keys for
  features that system lacks, such as the Sermon Listener, are absent.

| Key | Action |
| --- | --- |
| → ↓ Space · PgDn | next slide; on the last slide of a service item, load the next item |
| ← ↑ · PgUp | previous slide; on the first slide of a service item, load the item before with its last slide ready; before the loaded item has shown one, back to the item on screen |
| Home / End | first / last slide |
| Esc | clear the text, press again to bring it back; in a search box, first back to the slides |
| ⇧Esc | clear all: text, background, message, corner logo and captions (Black stays) |
| . · ⇧⌘B | fade to black, background included; press again to bring it back. ⇧⌘B also works while you type, in a dialog and in Settings |
| L | show the logo, press again to hide it |
| C B P T I E | next chorus, bridge, pre-chorus, tag, intro, ending |
| 1–9 | the verse with that number |
| + | add the next verse to the passage on screen |
| - | add the verse before to the passage on screen |
| R | back to what was on screen before, with its slide ready; again to return |
| ] / [ · ⌘→ / ⌘← | next / previous service item, with its first slide ready |
| ⌥↑ / ⌥↓ | move the selected service item up / down |
| Enter | Service tab: load the selected item, first slide ready |
| Enter | Listen tab: load the selected (else newest) reference, verse ready |
| Backspace / Delete | Service tab: remove the selected item (Undo in the notice) |
| ⌘Z | put back the service item or service removed last |
| ⇧⌘O | show or hide the output (every one that is on); in practice, end it and show the output empty |
| ⇧⌘M | show or hide the stage display |
| F11 · Esc | in an output or stage window you place yourself (some Linux desktops): fill its screen / back to a window |
| ⌘K | search everything: songs, Bible, service items and actions |
| ⇧⌘T | start or pause the sermon timer |
| ⇧⌘P | pause or play the video on the screen |
| ⌘T | quick text: show a line typed now |
| ⌘L | lock or unlock the output |
| ⌘J | message for the audience |
| ⌘P | print the order of service or lyric sheets, or save them as a PDF |
| ⇧⌘L | start or stop the Sermon Listener |
| ⇧⌘C | show or hide captions |
| ⌘F | jump to the tab's search box; on the Service and Listen tabs, search everything |
| ⌘1 ⌘2 ⌘3 ⌘4 ⌘5 | Songs, Bible, Service, Listen, Media (without the Sermon Listener, ⌘4 is Media) |
| ← → · Home / End | on the tabs: go to another tab |
| ↑ / ↓ | in the service list or the slides: select another |
| Enter | in the slides: show the selected one |
| ⇧F10 · Menu key | the menu of the selected row or the live slide (the first one while none is live), as a right click opens it |
| ⌘N / ⌘S | new song / save the song |
| Esc | in an editor: close it; asks first if something changed |
| ⌘, | Settings; ⌘W closes it |
| ⌘/ | keyboard shortcuts |
| ⌘M · ⌃⌘F | minimize the window · fill the screen with it (Mac) |
| ⌘H · ⌥⌘H | hide the app · hide the others (Mac); the output and the stage display stay on their screens |
| ⌘Q | quit (Mac); asks first while an output is open or an edit isn't saved |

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
| `worshipbadi://output`, `stage` | show or hide the output (ends practice) / the stage display |
| `worshipbadi://logo`, `lock` | show or hide the logo / lock or unlock the output, like L and ⌘L |
| `worshipbadi://message/hide` | hide the message for the audience |
| `worshipbadi://overlay` | show or hide the corner logo |
| `worshipbadi://clearall` | clear text, background, message, corner logo and captions, like ⇧Esc |
| `worshipbadi://captions` | show or hide captions, like ⇧⌘C |
| `worshipbadi://item/next`, `item/previous` | load the next / previous service item, ready to show |
| `worshipbadi://item/3` | load service item 3, ready to show |
| `worshipbadi://song/Amazing%20Grace` | load a song by title (or by its number in the library), ready to show |
| `worshipbadi://bible/John%203:16` | load a passage in the Bible tab's translation, ready to show |
| `worshipbadi://inbox` | check the [Inbox](#inbox) folder now. On a Mac, `open -g worshipbadi://inbox` does it without bringing a running Worship Badi to the front; if it isn't running, it opens in front. The link never brings the app forward by itself, but a browser that opens it may |

Case and a trailing `/` don't matter. Spaces are written `%20`. A link the app doesn't
understand is noted in `errors.log` and does nothing.

Your computer opens these links once Worship Badi is installed.

## Report a problem

Fill in the [problem form](https://github.com/rnldsalili/worship-badi/issues/new?template=problem.yml) on
GitHub (it needs a free account). Say:

1. **What happened:** what you did, what you expected, and what you saw instead. A screenshot or a photo of
   the screen helps.
2. **What you use:** your system (such as macOS 15, Windows 11 or Ubuntu 24.04) and the app's version, which
   is at the end of *Settings → General*. If the app doesn't start, the number is in the name of the file you
   downloaded.
3. **The logs,** if the app closed by itself or showed an error: drag `crash.log` and `errors.log` into the
   form. One of them may not exist.

*Open* beside *Problem reports*, at the end of *Settings → General*, opens the folder the logs are in. If the app doesn't
start, copy its path from [the table below](#privacy-and-diagnostics). On a Mac, choose *Go → Go to Folder…* in
Finder and paste it; on Windows, paste it into File Explorer's address bar; on Linux, press Ctrl+L in most file
managers and paste it.

Anyone can read a report. The logs can hold file and folder names, so look through them first, and never
attach `library.db` or a backup: they hold your whole library.

## Privacy and diagnostics

Worship Badi never connects to the internet. There is no telemetry and no update check. Its only network
use is optional: with *Let phones and screens connect* on (off until you turn it on), devices on
your own Wi-Fi can open the stage display and the words for a video stream, people's phones can read the
words if you turn that on too, and a phone with the PIN can run the slides; the app only answers them. The
Sermon Listener (Mac only) recognizes speech on the Mac itself and keeps no audio or text.

To add a PowerPoint file as slides, Worship Badi starts PowerPoint (on Windows or a Mac) or LibreOffice on your computer. Those
are separate programs with their own privacy settings, and may use the internet by themselves. *Get LibreOffice*, shown
when neither is there, opens LibreOffice's website in your browser, and only when you press it.

Your library, `library.db`, lives in:

| System | Folder |
| --- | --- |
| macOS | `~/Library/Application Support/worship-badi` |
| Windows | `%LOCALAPPDATA%\worship-badi` |
| Linux | `~/.local/share/worship-badi` |

Next to it are the `backups` folder and two logs: crashes are written to `crash.log` and errors to `errors.log`. Nothing sends them
anywhere; you can attach them when you [report a problem](#report-a-problem). A log over 1 MB is renamed to `.log.old` at the next launch.

## For developers

### Run from source

```sh
cargo run --release
```

- The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it on first build).
- Only an installed app (the `.app` from `scripts/bundle.sh`, the Windows installer or a Linux package)
  receives clicked [`worshipbadi://` links](#command-urls). `cargo run` takes one as an argument:
  `cargo run -- worshipbadi://next`.
- **macOS:** the Sermon Listener needs the built app (below), since macOS gives microphone and speech
  permission only to an app bundle.
- **Windows** needs the Visual Studio 2022 Build Tools with *Desktop development with C++*
  ([details](docs/development.md#building-on-windows)).
- **Linux** needs a C compiler, `pkg-config` and a few development packages; to run, a Vulkan driver,
  GStreamer for video and audio, and Poppler's tools for PDF slides
  ([package names](docs/development.md#building-on-linux)).
- Set `WORSHIP_BADI_DB=/path/to.db` to use another library file.

### Build a release

Pushing a `v<version>` tag builds the packages for all three systems on GitHub Actions. The version
comes from `Cargo.toml`. Details: [docs/release.md](docs/release.md).

#### macOS

```sh
scripts/bundle.sh                 # for this Mac
scripts/bundle.sh --arch arm64    # for Apple silicon
scripts/bundle.sh --arch x86_64   # for Intel
```

This writes `Worship Badi.app` and `Worship-Badi-<version>-macos-apple-silicon.dmg` (or `-intel.dmg`) to
`target/bundle/`, using only the Xcode command-line tools and rustup. Either kind of Mac can build both: the
script adds the Rust target if it is missing.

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

`scripts/linux/package.sh` builds the `.deb` and the `.tar.xz` for this machine's architecture in
`target/linux/` (needs `dpkg-dev`); the tag builds both architectures ([steps](docs/release.md#linux)).

#### Icon

The icon is `assets/icon/icon.svg`. After changing it, render `icon.png` (1024×1024)
and run `scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns`, `app.ico` and Linux icons.

## License

[GNU General Public License, version 3](LICENSE) only (`GPL-3.0-only`). Versions up to 0.2.1 were released under the MIT
License and stay under it. The font of the app's windows is under the SIL Open Font License: [NOTICES.md](NOTICES.md).
The libraries the app is built with keep their own licenses: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
