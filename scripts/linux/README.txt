Worship Badi for Linux
======================

Song lyrics and Bible passages on your church's screen. https://worship.tellbadi.com

On Debian, Ubuntu or Linux Mint, use the .deb instead: it installs everything below for you.


Install (for you only, no root, nothing downloaded)
-------

    ./install.sh

It puts the app in ~/.local/bin and its menu entry and icon in ~/.local/share, makes worshipbadi:// links
and .wbservice files open it, and lists anything below this system still lacks. Then open Worship Badi from your app menu.
To update, unpack the new version and run its install.sh.

Uninstall

    worship-badi-uninstall      (or ./uninstall.sh from this folder)

It removes only what install.sh added. Your library, media, backups and logs stay in
~/.local/share/worship-badi/ until you delete that folder yourself.


What it needs
-------------

A 64-bit PC (x86_64) or ARM computer (arm64), matching this file's name, with glibc 2.35 or later
(Debian 12, Ubuntu 22.04, Fedora 36 or later, and current rolling distributions), a Wayland or X11
desktop, and:

Needed to start
  - The xcb, xkbcommon and xkbcommon-x11 libraries (every desktop has them)
  - A Vulkan driver and the Vulkan loader: Mesa's (mesa-vulkan-drivers; Arch: vulkan-radeon,
    vulkan-intel...) or your graphics card's. Without one the windows stay black.
  - A file chooser portal: xdg-desktop-portal with its GTK, GNOME or KDE backend. Without it nothing
    can be opened, imported or saved.

Needed for videos and audio (the app runs without them, and refuses those files)
  - GStreamer 1.20 or later with its base and good plugins
      Debian/Ubuntu: gstreamer1.0-plugins-base gstreamer1.0-plugins-good
      Fedora: gstreamer1-plugins-base gstreamer1-plugins-good   Arch: gst-plugins-base gst-plugins-good
  - Its libav plugin, for H.264, HEVC and ProRes video and AAC sound (most .mp4, .mov, .m4a).
    Without it only MP3 and WAV play.
      Debian/Ubuntu: gstreamer1.0-libav   Fedora: gstreamer1-plugin-libav   Arch: gst-libav
  - A sound output for GStreamer: gstreamer1.0-pulseaudio or gstreamer1.0-pipewire (Arch:
    gst-plugin-pipewire). Without one, videos play silently.
  - For .aif/.aiff only: its bad plugins (gstreamer1.0-plugins-bad; Arch: gst-plugins-bad).

Needed for PDF slides
  - Poppler's command-line tools: poppler-utils (Arch: poppler). Without them the app refuses PDFs
    and says what to install.

Recommended
  - Noto Sans (fonts-noto-core; Arch: noto-fonts), the font printed hand-outs use.
  - A Korean font (fonts-noto-cjk; Arch: noto-fonts-cjk), for the Korean language.
  - xdg-utils, so a printed PDF opens in your PDF viewer.
  - curl or wget, to download the King James Version from inside the app.

Package names differ between distributions; your package manager's search finds them.


Where things are
----------------

Library, media and backups  ~/.local/share/worship-badi/  (or $XDG_DATA_HOME/worship-badi/)
Logs                        crash.log and errors.log in the same folder

Worship Badi works without the internet: no telemetry, no update checks, and it never updates itself in
the middle of a service. It connects only when you press Download for the King James Version, only to
fetch that one file, and sends nothing about you. The Sermon Listener and live captions need a Mac.
