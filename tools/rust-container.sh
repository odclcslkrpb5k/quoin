#!/usr/bin/env bash
# Runs a command in the Rust image (Dockerfile.rust). Invoked through ./build on the host.
{
set -euo pipefail
cd /src
# Building runs other people's code. compose.yaml mounts everything read-only but .cache, except to
# format; checked here, so that a changed mount can't quietly give it .git and the host's scripts.
if [[ "$*" != "bash -c cargo fmt --all && cargo fmt --manifest-path fuzz/Cargo.toml" ]]; then
  for place in . .git tools crates; do
    if [[ -w $place ]]; then
      printf 'rust-container: /src/%s is writable; only .cache may be (compose.yaml)\n' "$place" >&2
      exit 1
    fi
  done
fi
exec "$@"
exit
}
