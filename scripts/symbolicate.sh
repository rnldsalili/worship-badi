#!/usr/bin/env bash
# Names the frames of the last panic in a crash.log, from the debug files of the build that crashed
# (docs/release.md#crash-logs):
#
#   scripts/symbolicate.sh crash.log Worship-Badi-<version>-<target>.dSYM   macOS: atos (Xcode's command-line tools)
#   scripts/symbolicate.sh crash.log Worship-Badi-<version>-<arch>.debug    Linux: nm and addr2line (binutils)
#
# The release workflow keeps those files as artifacts; a local build leaves them beside its binary. The entry's
# `build` line names the commit, so pick the files of that build: others give wrong names without an error.
set -euo pipefail
[[ $# == 2 ]] || { sed -n '2,10p' "$0" >&2; exit 2; }
log=$1
debug=$2

# The last entry: from its "=== " line to the end of the file.
entry=$(awk '/^=== /{text=""} {text=text $0 "\n"} END{printf "%s", text}' "$log")
anchor=$(sed -n 's/^build .* · anchor \(0x[0-9a-f]*\)$/\1/p' <<<"$entry")
arch=$(sed -n 's/^build .* · \([a-z0-9_]*\) · anchor .*/\1/p' <<<"$entry")
[[ -n $anchor ]] || { echo "the last entry in $log has no anchor line: written by a version that kept symbol names?" >&2; exit 1; }
addrs=$(grep -Eo '^ *[0-9]+: +0x[0-9a-f]+' <<<"$entry" | awk '{print $2}')

# The anchor is diag::init's address in the running app; its address in the debug file gives the slide.
if [[ -d $debug ]]; then
  dwarf=$(find "$debug/Contents/Resources/DWARF" -type f | head -n1)
  [[ $arch == aarch64 ]] && arch=arm64
  static=$(nm -arch "$arch" "$dwarf" | awk '/4diag4init$/ && !s {s = $1} END {print s}')
  # atos takes the load address: a 64-bit Mac executable's image starts at 0x100000000 before the slide.
  load=$(printf '0x%x' $((anchor - 0x$static + 0x100000000)))
  paste <(echo "$addrs") <(atos -o "$dwarf" -arch "$arch" -l "$load" $addrs)
else
  static=$(nm "$debug" | awk '/4diag4init$/ && !s {s = $1} END {print s}')
  slide=$((anchor - 0x$static))
  for a in $addrs; do
    printf '%s\t' "$a"
    addr2line -f -C -i -p -e "$debug" "$(printf '0x%x' $((a - slide)))"
  done
fi
