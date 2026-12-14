#!/bin/sh
# Runs CI's Linux job (.github/workflows/ci.yml) on a Mac or any machine with Docker, in an Ubuntu 24.04
# container of the machine's own architecture (docs/agents/development.md#linux-check-in-docker):
#
#   scripts/linux/check.sh                         cargo clippy --all-targets -- -D warnings, then cargo test --no-run
#   scripts/linux/check.sh cargo test --bin worship-badi    any other command, run in the repo
#
# The image (CI's apt packages, rustup, lld) is built once; the toolchain rust-toolchain.toml names, the crates
# and the build go to named Docker volumes (worship-badi-linux-*), never to this repo's target/, which stays the
# Mac's. Downloads are the build machine's (image, packages, toolchain, crates); nothing about the project is sent.
# The repo is mounted read-only and commands run as you, not root (tests that expect "permission denied" need
# that). No display and no sound device: tests that open a window can't run here.
set -eu
cd "$(dirname "$0")/../.."

image=worship-badi-linux-check
docker build -q -t "$image" - >/dev/null <<'EOF'
FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates build-essential pkg-config rustup lld \
      libasound2-dev libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
      libx11-xcb-dev libxcb1-dev fonts-noto-core fonts-noto-cjk \
      ffmpeg gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav poppler-utils \
    && rm -rf /var/lib/apt/lists/* && mkdir -m 1777 /target /cargo /rustup
EOF

[ $# -gt 0 ] || set -- sh -c 'cargo clippy --all-targets -- -D warnings && cargo test --no-run'
# lld and no debug info: GNU ld linking the test binaries side by side ran out of Docker Desktop's default 4 GB.
exec docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/src:ro" -w /src \
  -v worship-badi-linux-target:/target -v worship-badi-linux-cargo:/cargo -v worship-badi-linux-rustup:/rustup \
  -e CARGO_TARGET_DIR=/target -e CARGO_HOME=/cargo -e RUSTUP_HOME=/rustup -e CARGO_PROFILE_DEV_DEBUG=0 \
  -e RUSTFLAGS="-C link-arg=-fuse-ld=lld" -e CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-auto}" \
  "$image" "$@"
