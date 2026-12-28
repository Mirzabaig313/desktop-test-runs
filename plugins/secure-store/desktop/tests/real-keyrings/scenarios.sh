#!/usr/bin/env bash
# The scenarios of `run.sh`, inside the container: each in a new empty home folder, on a bus of its
# own that ends with it. Those that need nobody at a window ran on 2026-12-28, with the versions of
# Debian 13. **Those marked `by hand` are written from the programs' sources and have not run.**
#
# Usage: scenarios.sh [--list] [scenario ...]    (`--one <bus> <scenario>` is the script's own)
# shellcheck disable=SC2329 # each scenario is called by its name, which is a variable
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
password=a-test-password
started=()

# --- The bus ------------------------------------------------------------------------------------

new_home() {
  HOME="$(mktemp -d)"
  export HOME XDG_DATA_HOME="$HOME/data" XDG_CONFIG_HOME="$HOME/config" XDG_CACHE_HOME="$HOME/cache"
  export XDG_RUNTIME_DIR="$HOME/run" DBUS_SESSION_BUS_ADDRESS="unix:path=$HOME/run/bus"
  mkdir -m 700 "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"
}

keep() { started+=("$!"); }

wait_for() { # a file or a socket
  for _ in $(seq 100); do
    if [ -e "$1" ]; then return; fi
    sleep 0.1
  done
  echo "not there in 10 s: $1" >&2
  return 1
}

start_bus() {
  case "$bus" in
    dbus-daemon) dbus-daemon --session --nofork --nopidfile --address="$DBUS_SESSION_BUS_ADDRESS" & ;;
    # It takes its socket from systemd. The script hands it one in the same way.
    dbus-broker) perl "$here/with-socket.pl" "$XDG_RUNTIME_DIR/bus" dbus-broker-launch --scope user & ;;
  esac
  keep
  wait_for "$XDG_RUNTIME_DIR/bus"
}

stop_all() {
  local pid
  for pid in "${started[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${started[@]}"; do wait "$pid" 2>/dev/null || true; done
  started=()
}

owner() {
  dbus-send --session --print-reply=literal --dest=org.freedesktop.DBus / \
    org.freedesktop.DBus.GetNameOwner string:org.freedesktop.secrets 2>/dev/null | tr -d ' '
}

wait_for_service() {
  for _ in $(seq 100); do
    if [ -n "$(owner || true)" ]; then return; fi
    sleep 0.1
  done
  echo "no keyring has the name in 10 s" >&2
  return 1
}

# --- The keyrings -------------------------------------------------------------------------------

start_gnome() {
  printf '%s' "$password" \
    | gnome-keyring-daemon --foreground --unlock --components=secrets >/dev/null &
  keep
  wait_for_service
}

# Without a password: the login keyring stays locked, or is not there.
start_gnome_locked() {
  gnome-keyring-daemon --foreground --components=secrets >/dev/null &
  keep
  wait_for_service
}

# Opens the wallet the way the sign-in does.
start_kwallet() {
  PAM_KWALLET5_LOGIN=1 perl "$here/kwallet-login.pl" "$XDG_RUNTIME_DIR/kwallet" kwalletd6 &
  keep
  wait_for_service
}

# The databases and the settings: `keepassxc_settings <ask before access> <ask before a deletion>`.
keepassxc_settings() {
  printf '[FdoSecrets]\nEnabled=true\nConfirmAccessItem=%s\nConfirmDeleteItem=%s\n' "$1" "$2" \
    >"$HOME/keepassxc.ini"
}

make_database() { # name, recycle bin on or off
  sed "s/RECYCLE_BIN/$2/" "$here/database.xml" >"$HOME/$1.xml"
  printf '%s\n%s\n' "$password" "$password" \
    | keepassxc-cli import --set-password "$HOME/$1.xml" "$HOME/$1.kdbx" >/dev/null
}

start_keepassxc() { # databases; the first one is opened with the password
  local name open=1
  keepassxc --config "$HOME/keepassxc.ini" --localconfig "$HOME/local.ini" &
  keep
  # Not with `--pw-stdin`: with it KeePassXC 2.7.10 crashes as it shows its window, also with a
  # database of its own making (2026-12-28).
  for _ in $(seq 100); do
    if keepassxc_window open 2>/dev/null; then open=0; break; fi
    sleep 0.1
  done
  if [ "$open" != 0 ]; then echo "KeePassXC does not answer in 10 s" >&2; return 1; fi
  keepassxc_window openDatabase string:"$HOME/$1.kdbx" string:"$password"
  shift
  for name in "$@"; do keepassxc_window openDatabase string:"$HOME/$name.kdbx"; done
  wait_for_service
}

# A call of KeePassXC's own D-Bus interface.
keepassxc_window() { # method, arguments; `open` asks whether it is there
  local method=$1 path=/keepassxc interface=org.keepassxc.KeePassXC.MainWindow
  shift
  if [ "$method" = open ]; then method=Introspect interface=org.freedesktop.DBus.Introspectable; fi
  dbus-send --session --reply-timeout=20000 --print-reply --dest=org.keepassxc.KeePassXC.MainWindow \
    "$path" "$interface.$method" "$@" >/dev/null
}

# KeePassXC has the name before it has opened the database, and says "locked" until then.
start_keepassxc_opened() {
  local locked
  start_keepassxc "$@"
  for _ in $(seq 200); do
    if ! kill -0 "${started[-1]}" 2>/dev/null; then echo "KeePassXC ended by itself" >&2; return 1; fi
    locked="$(dbus-send --session --reply-timeout=1000 --print-reply=literal \
      --dest=org.freedesktop.secrets /org/freedesktop/secrets/aliases/default \
      org.freedesktop.DBus.Properties.Get string:org.freedesktop.Secret.Collection string:Locked \
      2>/dev/null)" || locked=
    if [[ "$locked" = *'boolean false'* ]]; then return; fi
    sleep 0.1
  done
  echo "the database is not open after 20 s" >&2
  return 1
}

# --- The half -----------------------------------------------------------------------------------

half() { # steps
  local log
  log="$(mktemp -p "$XDG_RUNTIME_DIR")"
  echo "  $1"
  FRAMEBIND_REAL_KEYRING="$1" /half --exact --ignored \
    service::tests::real::a_real_keyring_does_as_told >"$log" 2>&1 \
    || { cat "$log"; return 1; }
  grep -q '1 passed' "$log"
}

basics='put a every ok; get a every found; put a two ok; get a two found; count 1'
gone='delete a true; get a two none; delete a false'
# A text that is a reference to another entry for KeePassXC, and a text like any other for the rest.
takes_a_reference='put a reference ok; get a reference found; put a two ok; put a reference ok
        ; get a reference found; delete a true'

two_programs() { # both put one new name at once
  local round
  for round in $(seq 10); do
    half "put new-$round one ok" &
    local other=$!
    half "put new-$round two ok"
    wait "$other"
    half "count $round"
  done
  half 'clear ok; count 0'
}

restart() { stop_all; rm -f "$XDG_RUNTIME_DIR/bus" "$XDG_RUNTIME_DIR/kwallet"; start_bus; }

# --- The scenarios ------------------------------------------------------------------------------

gnome_basics() {
  start_gnome
  half "$basics"
  local collections
  collections="$(dbus-send --session --print-reply --dest=org.freedesktop.secrets \
    /org/freedesktop/secrets org.freedesktop.DBus.Properties.Get \
    string:org.freedesktop.Secret.Service string:Collections)"
  [[ "$collections" == */collection/session* ]]
  restart; start_gnome
  half "get a two found; $gone"
  half "$takes_a_reference"
}
gnome_two_programs() { start_gnome; two_programs; }
gnome_lock_in_a_loop() {
  start_gnome
  half 'put a every ok'
  half 'loop a every 5 found|Locked' &
  local reading=$!
  sleep 2
  dbus-send --session --print-reply --dest=org.freedesktop.secrets /org/freedesktop/secrets \
    org.freedesktop.Secret.Service.Lock array:objpath:/org/freedesktop/secrets/collection/login
  wait "$reading"
  half 'get a every Locked; put a two Locked; delete a Locked; clear Locked'
}
gnome_damaged_file() {
  start_gnome
  half 'put a every ok'
  stop_all; rm -f "$XDG_RUNTIME_DIR/bus"
  printf 'not a keyring' >"$XDG_DATA_HOME/keyrings/login.keyring"
  start_bus; start_gnome_locked
  half 'get a every Locked; delete a Locked; clear Locked'
}
gnome_missing_file() {
  start_gnome
  half 'put a every ok'
  stop_all; rm -f "$XDG_RUNTIME_DIR/bus" "$XDG_DATA_HOME/keyrings/login.keyring"
  start_bus; start_gnome_locked
  half 'get a every Locked; put a two Locked'
}
gnome_first_start() { # by hand: choose a password for the new keyring
  start_gnome_locked
  half 'get a every Locked; put a every Locked; unlock ok; get a every none; put a every ok'
}
gnome_dismissed() { # by hand: close the first window, then give the password in the second one
  start_gnome
  half 'put a every ok'
  restart; start_gnome_locked
  half 'unlock Refused; unlock ok; get a every found'
}

kwallet_basics() {
  start_kwallet
  # Opened at the sign-in, and still locked for the app until its first `unlock`, which shows nothing.
  half "get a every Locked; unlock ok; $basics"
  sleep 6
  restart; start_kwallet
  half "unlock ok; get a two found; $gone"
  half "unlock ok; $takes_a_reference"
  cat "$XDG_DATA_HOME"/kwalletd/*_attributes.json
}
kwallet_two_programs() { start_kwallet; half 'unlock ok'; two_programs; }
kwallet_closes() {
  start_kwallet
  half 'unlock ok; put a every ok; put b every ok'
  half 'loop a every 5 found|Locked|Unavailable' &
  local reading=$!
  sleep 1
  close_wallet
  wait "$reading"
  # A write and a delete beside wallets that close: no answer may be a wrong success.
  # KWallet starts again each time: a closed wallet opens only with a password at a window.
  for _ in $(seq 20); do
    restart; start_kwallet
    half 'unlock ok; put b every ok'
    half 'put a every ok|Unavailable|Locked; delete b true|Unavailable|Locked' &
    local writing=$!
    close_wallet
    wait "$writing"
  done
}
close_wallet() {
  dbus-send --session --print-reply --dest=org.kde.kwalletd6 /modules/kwalletd6 \
    org.kde.KWallet.closeAllWallets >/dev/null
}
kwallet_killed_after_a_put() {
  start_kwallet
  half 'unlock ok; put a one ok'
  sleep 6
  half 'unlock ok; put a two ok'
  kill -KILL "${started[-1]}"
  restart; start_kwallet
  # Records which one it is: the docs say that the put of the last 5 s can be lost.
  half 'unlock ok; get a two found' || half 'unlock ok; get a one found'
}

keepassxc_basics() {
  make_database first True; keepassxc_settings false false
  start_keepassxc_opened first
  half "$basics; $gone; put a two ok"
  keepassxc_references
  sleep 2
  restart; start_keepassxc_opened first
  # The refused put of a new name left an item without a secret.
  half 'get a two found; get b reference none; count 2; put b one ok; get b one found; clear ok'
}
# It refuses a secret with a reference in it, for a new name and for `a`, whose secret stays. What
# only looks like one, and its other placeholders, come back as they were put.
keepassxc_references() {
  local secret
  for secret in reference 'x{REF:T@T:y}z' '{ref:p@i:x}' '{REF:P@O:x}' '255:{REF:P@I:1}'; do
    half "put b $secret Refused; get b $secret none; put a $secret Refused; get a two found
        ; delete b true"
  done
  for secret in '{TITLE}' '{T-CONV:/{TITLE}/UPPER/}' '{REF:X@I:1}' '{REF:P@I:}' '0:{REF:P@I:1}'; do
    half "put b $secret ok; get b $secret found; put a $secret ok; get a $secret found
        ; put a two ok; delete b true"
  done
  half 'put b reference Refused'
}
keepassxc_two_programs() {
  make_database first True; keepassxc_settings false false
  start_keepassxc_opened first
  two_programs
}
keepassxc_two_locked() { # by hand: two windows, one after the other, each with the password
  make_database first True; make_database second True; keepassxc_settings false false
  start_keepassxc first second
  half 'get a every Locked; unlock ok; get a every none; put a every ok'
}
keepassxc_closed_tab() { # by hand: close the tab of the database within 20 s
  make_database first True; keepassxc_settings false false
  start_keepassxc first
  half 'put a every ok; loop a every 20 found|Locked|Unavailable; get a every Locked|none'
}
keepassxc_as_installed() { # by hand: "allow once" in the first window, "deny" in the second
  make_database first True; keepassxc_settings true true
  start_keepassxc first
  half 'put a every ok; get a every found'
  half 'get a every Locked; unlock ok; get a every found; get a every Locked; unlock any
        ; get a every Locked'
}
keepassxc_late_yes() { # by hand: say yes to the deletion after `put a two`, within 30 s
  make_database first False; keepassxc_settings false true
  start_keepassxc first
  half 'put a every ok; delete a Locked; put a two ok; get a two found; pause 30; get a two found'
}
keepassxc_slow_save() {
  make_database first True; keepassxc_settings false false
  start_keepassxc_opened first
  chmod 500 "$HOME"
  half 'put a every ok|Unavailable|Refused|Locked|TimedOut'
  chmod 700 "$HOME"
  half 'put a two ok; get a two found'
}

both_gnome_first() {
  make_database first True; keepassxc_settings false false
  start_gnome
  half 'put a every ok'
  start_keepassxc_beside
  half 'get a every found'
}
both_keepassxc_first() {
  make_database first True; keepassxc_settings false false
  start_keepassxc_opened first
  half 'put a every ok'
  start_gnome
  # Which one has the name decides; "none" is what the docs warn of.
  half 'get a every found|none|Locked'
}
start_keepassxc_beside() { start_keepassxc first; sleep 2; }

unattended=(gnome_basics gnome_two_programs gnome_lock_in_a_loop gnome_damaged_file
  gnome_missing_file kwallet_basics kwallet_two_programs kwallet_closes kwallet_killed_after_a_put
  keepassxc_basics keepassxc_two_programs keepassxc_slow_save both_gnome_first both_keepassxc_first)
by_hand=(gnome_first_start gnome_dismissed keepassxc_two_locked keepassxc_closed_tab
  keepassxc_as_installed keepassxc_late_yes)

if [ "${1:-}" = --list ]; then
  printf '%s\n' "${unattended[@]}"
  printf '%s (by hand)\n' "${by_hand[@]}"
  exit 0
fi

if [ "${1:-}" = --one ]; then
  bus="$2"
  new_home
  trap stop_all EXIT
  start_bus
  "$3"
  exit 0
fi

# A screen in memory, for KeePassXC's window.
export QT_QPA_PLATFORM=xcb DISPLAY=:7
Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
screen=$!
wait_for /tmp/.X11-unix/X7
if [ -n "${BY_HAND:-}" ]; then
  openbox >/dev/null 2>&1 &
  x11vnc -display :7 -forever -shared -nopw >/dev/null 2>&1 &
fi

journal=/run/systemd/journal/socket
perl "$here/journal.pl" "$journal" &
reader=$!
trap 'kill "$reader" "$screen" 2>/dev/null || true' EXIT
wait_for "$journal"

chosen=("$@")
if [ ${#chosen[@]} = 0 ]; then chosen=("${unattended[@]}"); fi
failed=0
read -r -a buses <<<"${BUSES:-dbus-daemon dbus-broker}"
for bus in "${buses[@]}"; do
  for scenario in "${chosen[@]}"; do
    echo "== $scenario over $bus"
    # A process of its own: `set -e` does not hold inside a condition.
    if bash "${BASH_SOURCE[0]}" --one "$bus" "$scenario"; then
      echo "   passed"
    else
      echo "   FAILED"
      failed=1
    fi
  done
done
exit "$failed"
