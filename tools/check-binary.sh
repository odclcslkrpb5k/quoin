#!/usr/bin/env bash
# Proves the hardening reached the binary: a flag misspelled or dropped by a build change
# fails here instead of shipping quietly without its protection.
#
#   tools/check-binary.sh <elf> [needed]
#
# `needed`, if given, is an extended regex every NEEDED library must match: the libraries
# the binary may load, and no others (none that only a desktop has).
#
# `none` for it: a static program, which loads nothing.
set -uo pipefail
bin=${1:?usage: check-binary.sh <elf> [needed]}
allowed=${2:-}
fail=0
check() {  # check <what> <command...>: the command must succeed
  local what=$1; shift
  if "$@" >/dev/null 2>&1; then
    printf '  ok    %s\n' "$what"
  else
    printf '  FAIL  %s\n' "$what"
    fail=1
  fi
}

header=$(readelf -hW "$bin") || exit 1
dynamic=$(readelf -dW "$bin")
segments=$(readelf -lW "$bin")

echo "binary checks: $bin"
check "position independent (-pie)" \
  grep -qE 'Type: +DYN' <<<"$header"
check "PIE flag (-pie)" \
  grep -qE 'FLAGS_1.*\bPIE\b' <<<"$dynamic"
check "immediate binding (-z now)" \
  grep -qE '\(FLAGS\).*\bBIND_NOW\b|FLAGS_1.*\bNOW\b' <<<"$dynamic"
check "read-only relocations (-z relro)" \
  grep -qE '^ *GNU_RELRO ' <<<"$segments"
check "stack not executable (-z noexecstack)" \
  grep -qE '^ *GNU_STACK .* RW +(0x|0$)' <<<"$segments"
if [[ $allowed == none ]]; then
  # shellcheck disable=SC2016 # for the inner bash to expand
  check "loads no libraries, and no loader" \
    bash -c '! grep -q "(NEEDED)" <<<"$1" && ! grep -qE "^ *INTERP " <<<"$2"' _ "$dynamic" "$segments"
elif [[ -n $allowed ]]; then
  needed=$(sed -n 's/.*(NEEDED) *Shared library: \[\(.*\)\]/\1/p' <<<"$dynamic")
  # shellcheck disable=SC2016 # for the inner bash to expand
  check "loads only $allowed ($(wc -w <<<"$needed") libraries)" \
    bash -c '[[ -n $1 ]] && ! grep -vqE "$2" <<<"$1"' _ "$needed" "$allowed"
fi
# shellcheck disable=SC2016 # for the inner bash to expand
check "no text relocations" \
  bash -c '! grep -q TEXTREL <<<"$1"' _ "$dynamic"
exit $fail
