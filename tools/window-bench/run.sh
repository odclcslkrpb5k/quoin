#!/bin/bash
# The window in C and in Rust, side by side, on a display of their own: ./build shell <<< \
# 'bash tools/window-bench/run.sh'. Wants release builds of both and the data of ./build bench.
# With ICONS naming a folder that has icon themes, and THEME one of them, both use that theme.
set -euo pipefail

root=/src
work=$(mktemp -d)
trap 'kill $server 2>/dev/null || true; rm -rf "$work"' EXIT
c=$root/out/release/src/quoin
rust=$root/out/rust/target/release/quoin-next
data=$root/out/bench

cc -O2 -o "$work/probe" "$root/tools/window-bench/probe.c" -lX11 -lXtst -lXdamage -lXRes
Xvfb :98 -screen 0 1280x800x24 -nolisten tcp >"$work/x.log" 2>&1 &
server=$!
mkdir -p "$work"/{home,cache,config/gtk-3.0,share}
printf '[Settings]\ngtk-icon-theme-name=%s\n' "${THEME:-hicolor}" >"$work/config/gtk-3.0/settings.ini"
[[ -z ${ICONS:-} ]] || ln -s "$ICONS" "$work/share/icons"
export DISPLAY=:98 HOME=$work/home XDG_CONFIG_HOME=$work/config XDG_DATA_HOME=$work/share
export XDG_CACHE_HOME=$work/cache GIO_USE_VFS=local GIO_USE_VOLUME_MONITOR=unix NO_AT_BRIDGE=1
for _ in $(seq 50); do
  [[ -S /tmp/.X11-unix/X98 ]] && break
  sleep 0.1
done

# one MODE PROGRAM ENTRIES: each line of the answer begins with what was measured and with how many.
one() {
  local program=$c
  [[ $2 == c ]] || program=$rust
  "$work/probe" "$1" "$2" -- "$program" "$data/$3" 2>/dev/null | sed "s/^\([a-z]*\) /\1-$3 /"
}

# Interleaved, so that whatever else the machine does meets both.
for _ in $(seq "${RUNS:-6}"); do
  for program in c rust; do one start $program 1000; done
done
for what in "mem 1000" "mem 100000" "scroll 100000"; do
  read -r mode entries <<<"$what"
  for program in c rust; do one "$mode" $program "$entries"; done
done
