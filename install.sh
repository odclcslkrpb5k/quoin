#!/usr/bin/env bash
# Install Quoin into ~/.local (no root needed):
#
#   curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/quoin/main/install.sh | bash
#
# Environment (all optional):
#   QUOIN_VERSION=<hash>   install that release instead of the latest
#   QUOIN_PREFIX=<dir>     install under <dir> instead of ~/.local
#   QUOIN_FROM=<dir>       install files from <dir> instead of downloading (./build install)
#   QUOIN_ANY_OS=1         skip the Ubuntu 26.04 check
#
# Replaces an install from before the rename (gbk-file) under the same prefix.
#
# Everything is inside main(), called on the last line: if the download of this script is
# cut short, bash has nothing complete to run.
set -euo pipefail

main() {
  local repo=odclcslkrpb5k/quoin
  local prefix=${QUOIN_PREFIX:-$HOME/.local}
  local version=${QUOIN_VERSION:-}

  say() { printf '%s\n' "$*" >&2; }
  die() { say "quoin install: $*"; exit 1; }

  # The prefix goes verbatim into the .desktop Exec line and a sed replacement: allow only
  # characters that need no quoting in either.
  [[ $prefix == /* && ! $prefix =~ [^A-Za-z0-9/._+-] ]] \
    || die "install location must be an absolute path of [A-Za-z0-9/._+-]: $prefix"
  [[ -z $version || $version =~ ^[0-9a-f]{12}$ ]] \
    || die "QUOIN_VERSION must be a 12-character build hash, got: $version"

  local icon=io.github.odclcslkrpb5k.Quoin.svg
  local src
  if [[ -n ${QUOIN_FROM:-} ]]; then
    src=$QUOIN_FROM
  else
    # Release binaries are built on Ubuntu 26.04 (x86_64) against its GTK and GLib.
    [[ $(uname -m) == x86_64 ]] || die "release binaries are x86_64 only (this is $(uname -m))"
    if [[ -z ${QUOIN_ANY_OS:-} ]]; then
      local id="" ver=""
      if [[ -r /etc/os-release ]]; then
        # shellcheck disable=SC1091 # each system has its own
        id=$(. /etc/os-release && printf '%s' "${ID:-}")
        # shellcheck disable=SC1091 # the same file
        ver=$(. /etc/os-release && printf '%s' "${VERSION_ID:-}")
      fi
      [[ $id == ubuntu && $ver == 26.04 ]] || die "release binaries are built for Ubuntu 26.04;
this is ${id:-unknown} ${ver:-}. They may not start here. To try anyway: QUOIN_ANY_OS=1.
Or build from source: see https://github.com/$repo#building"
    fi
    command -v curl >/dev/null || die "curl is required"
    command -v sha256sum >/dev/null || die "sha256sum is required"

    local base
    if [[ -n $version ]]; then
      base=https://github.com/$repo/releases/download/$version
    else
      base=https://github.com/$repo/releases/latest/download
    fi
    src=$(mktemp -d)
    # Expanded now: `src` is local and gone by the time the EXIT trap runs.
    # shellcheck disable=SC2064 # now, on purpose: the variable is local, and gone by then
    trap "rm -rf '$src'" EXIT
    fetch() {
      curl -fsSL --proto '=https' --tlsv1.2 -o "$src/$1" "$base/$1" || die "download failed: $base/$1"
    }
    fetch SHA256SUMS
  fi

  # Each release says itself what it consists of: they differ, and any of them can be installed over
  # any other. Only files this script knows, so that a list can't name a place of its own choice.
  [[ -f $src/SHA256SUMS ]] || die "missing files in $src"
  local line name helpers=() files=()
  while IFS= read -r line; do
    [[ $line =~ ^[0-9a-f]{64}\ [\ *]([A-Za-z0-9._-]+)$ ]] || die "the release's list is damaged"
    name=${BASH_REMATCH[1]}
    [[ " ${files[*]} " != *" $name "* ]] || die "the release lists $name twice"
    case $name in
      quoin-serve | quoin-appimage | quoin-inspect) helpers+=("$name") ;;
      quoin | quoin.desktop.in | "$icon" | third-party-licences.txt) ;;
      *) die "this installer doesn't know what to do with $name" ;;
    esac
    files+=("$name")
  done < "$src/SHA256SUMS"
  for name in quoin quoin.desktop.in; do
    [[ " ${files[*]} " == *" $name "* ]] || die "the release has no $name"
  done
  if [[ -n ${base:-} ]]; then
    for name in "${files[@]}"; do fetch "$name"; done
  fi
  # Catches corrupted or truncated downloads. (The sums come from the same release, so
  # this is not a defence against a compromised GitHub account.)
  (cd "$src" && sha256sum --quiet --strict -c SHA256SUMS) || die "checksum mismatch"

  local got said
  chmod 755 "$src/quoin"
  got=$("$src/quoin" --version) || die "the binary doesn't run here (missing libraries?)"
  for name in "${helpers[@]}"; do
    chmod 755 "$src/$name"
    said=$("$src/$name" --version) || die "$name doesn't run here"
    # They only work together: Quoin would refuse another build's.
    [[ $said == "$name ${got#quoin }"* ]] || die "$name is of another build: $said"
  done

  local bindir=$prefix/bin appdir=$prefix/share/applications
  local icondir=$prefix/share/icons/hicolor/scalable/apps
  mkdir -p "$bindir" "$appdir" "$icondir"
  # All of it is written beside its place first, and only then renamed: a full disk leaves what was
  # there, and running instances keep the old files. Quoin itself comes last: until then, the old one
  # says that it has to be started again.
  # shellcheck disable=SC2064 # now, on purpose, as above
  trap "rm -rf ${base:+'$src'} '$bindir'/.quoin*.new '$appdir'/.quoin*.new '$icondir/.$icon.new'" EXIT
  for name in "${helpers[@]}" quoin; do
    cp "$src/$name" "$bindir/.$name.new"
    chmod 755 "$bindir/.$name.new"
  done
  sed "s|@BIN@|$bindir/quoin|g" "$src/quoin.desktop.in" > "$appdir/.quoin.desktop.new"
  local has_icon=false
  if [[ " ${files[*]} " == *" $icon "* ]]; then
    has_icon=true
    cp "$src/$icon" "$icondir/.$icon.new"
  fi
  for name in "${helpers[@]}"; do mv -f "$bindir/.$name.new" "$bindir/$name"; done
  mv -f "$appdir/.quoin.desktop.new" "$appdir/quoin.desktop"
  if $has_icon; then
    mv -f "$icondir/.$icon.new" "$icondir/$icon"
    touch "$prefix/share/icons/hicolor"     # tells icon caches to look again
  fi
  mv -f "$bindir/.quoin.new" "$bindir/quoin"
  say "installed $got"
  for name in quoin "${helpers[@]}"; do say "  $bindir/$name"; done
  say "  $appdir/quoin.desktop"
  if $has_icon; then say "  $icondir/$icon"; fi

  # The same program under its old name, installed by this script before the rename.
  local old_default=false
  if [[ $prefix == "$HOME/.local" ]] && command -v xdg-mime >/dev/null \
     && [[ $(xdg-mime query default inode/directory 2>/dev/null) == gbk-file.desktop ]]; then
    old_default=true
  fi
  if [[ -e $bindir/gbk-file || -e $appdir/gbk-file.desktop ]]; then
    rm -f "$bindir/gbk-file" "$appdir/gbk-file.desktop"
    say "removed the old gbk-file install (renamed to Quoin)"
  fi
  if $old_default; then
    xdg-mime default quoin.desktop inode/directory
    say "folders now open with Quoin (they opened with gbk-file)"
  elif [[ $(xdg-mime query default inode/directory 2>/dev/null) != quoin.desktop ]]; then
    say "To make it the default for folders:"
    say "  xdg-mime default quoin.desktop inode/directory"
  fi
}

main "$@"
