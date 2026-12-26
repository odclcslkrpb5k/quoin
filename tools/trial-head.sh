#!/usr/bin/env bash
# quoin-next, build @BUILD@: Quoin in Rust, to try beside the installed Quoin. After this script comes an
# archive of its three programs, which only work together. The first start unpacks them into a folder of this
# build alone, so no other build's are ever used, and a window that is open keeps its own.
# Made by tools/trial-bundle.
{
set -euo pipefail
build=@BUILD@ size=@SIZE@ sum=@SUM@
die() { printf 'quoin-next: %s\n' "$*" >&2; exit 1; }

unpack() {
  local part name said
  mkdir -p "$all"
  part=$(mktemp -d "$all/.part.XXXXXX")
  # shellcheck disable=SC2064 # now, on purpose: the variable is local
  trap "rm -rf '$part'" EXIT
  tail -c "$size" "${BASH_SOURCE[0]}" > "$part/archive"
  [[ $(sha256sum < "$part/archive") == "$sum  -" ]] \
    || die "this file is damaged, or was replaced just now. Start it again, or fetch it again."
  tar -xzf "$part/archive" -C "$part"
  rm "$part/archive"
  for name in quoin-next quoin-serve quoin-appimage; do
    said=$("$part/$name" --version) || die "$name does not run on this machine"
    [[ $said == *" $build"* ]] || die "$name is of another build: $said"
  done
  sync "$part"/*
  # Whole or not at all. Another start may have been faster.
  mv -T "$part" "$here" 2>/dev/null || [[ -x $here/quoin-next ]] || die "cannot write $here"
  trap - EXIT
  rm -rf "$part"
}

# Builds that no program runs from, and that were last started over a day ago.
tidy() {
  local old running
  # Not readlink: Ubuntu's stops at the first process that isn't ours.
  running=$(find /proc -mindepth 2 -maxdepth 2 -path '/proc/[0-9]*/exe' -printf '%l\n' 2>/dev/null || true)
  while IFS= read -r old; do
    if [[ $old != "$here" && $running != *"$old/"* ]]; then rm -rf "$old"; fi
  done < <(find "$all" -mindepth 1 -maxdepth 1 -type d -mtime +0 -regextype egrep \
    -regex '.*/([0-9a-f]{12}|\.part\.[A-Za-z0-9]{6})')
}

all=${XDG_DATA_HOME:-$HOME/.local/share}/quoin-next
here=$all/$build
# In /proc and in the trap above, a name stands as it is.
[[ $all == /* && $all != *[\'$'\n']* ]] || die "cannot keep its programs in $all"
if [[ ! -x $here/quoin-next ]]; then
  unpack
  tidy
fi
touch "$here"
exec "$here/quoin-next" "$@"
exit
}
