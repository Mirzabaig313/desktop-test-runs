#!/usr/bin/env bash
# Runs the secure store's Linux half over the real keyrings, in a container of its own.
#
# Usage: run.sh <test program> [scenario ...]
#   <test program>  the path that `cargo test --no-run --lib -p framebind-plugin-secure-store-desktop`
#                   prints. It has to run on Debian 13.
#   scenario        one of `scenarios.sh --list`; without one all that need nobody at a window. Those
#                   marked `by hand` wait up to 180 s for a person at each window.
#
# BY_HAND=1 shows the container's screen on 127.0.0.1:5900 (VNC), for the steps by hand.
# BUSES="dbus-daemon" runs over the named buses only (default: dbus-daemon and dbus-broker).
# Nothing of the machine's own keyring, bus or home folder is reachable from the container.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
[ $# -ge 1 ] || { sed -n '/^# Usage/,/^# BUSES/p' "${BASH_SOURCE[0]}" >&2; exit 2; }
program="$(realpath "$1")"
shift

image=framebind-real-keyrings
podman build --tag "$image" --file "$here/Containerfile" "$here"
screen=(--network none)
if [ -n "${BY_HAND:-}" ]; then
  screen=(--publish 127.0.0.1:5900:5900 --env BY_HAND=1)
fi
exec podman run --rm --init "${screen[@]}" --env BUSES \
  --volume "$here:/scenarios:ro" --volume "$program:/half:ro" \
  "$image" bash /scenarios/scenarios.sh "$@"
