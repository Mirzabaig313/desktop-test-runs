#!/usr/bin/env bash
# Tests build-desktop.sh and desktop/run-container.sh without Cargo, readelf, Podman, a display or
# a Linux machine. The scripts are copied into a temporary tree laid out as the repository is, so their
# log folders are the tree's own. cargo, readelf, podman and the gallery are stubs that log their
# arguments; the readelf output and the gallery's check lines come from the hand-written files in
# scripts/fixtures/build-desktop/ (no Linux run has recorded them).
# Usage: scripts/build-desktop-test.sh (exits non-zero when a case fails; about 15 s)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/build-desktop"
work="$(mktemp -d "${TMPDIR:-/tmp}/build-desktop-test.XXXXXX")"
work="$(cd "$work" && pwd)"
trap 'rm -rf "$work"' EXIT

fb="$work/framebind"
mkdir -p "$fb/scripts/desktop" "$work/bin"
cp "$here/build-desktop.sh" "$fb/scripts/build-desktop.sh"
cp "$here/desktop/run-container.sh" "$fb/scripts/desktop/run-container.sh"
: >"$fb/scripts/desktop/Containerfile"
cp "$here/../rust-toolchain.toml" "$fb/rust-toolchain.toml"
# The gallery's own source and icon, so its title and app id are read as they are written there.
gallery_source="$fb/crates/framebind-gallery-desktop/src/main.rs"
mkdir -p "${gallery_source%/*}"
cp "$here/../crates/framebind-gallery-desktop/src/main.rs" "$gallery_source"
icon="$fb/crates/framebind-gallery-desktop/icon.svg"
cp "$here/../crates/framebind-gallery-desktop/icon.svg" "$icon"
# forge-pin.sh's functions are the real ones; run as a command it logs its arguments and exits
# with FORGE_PIN_EXIT. forge-units.sh is a stub. The pins are the repository's, with codegen=llvm
# until the forge section below, so the cases above it build as they did before forge.
mkdir -p "$fb/scripts/forge"
# shellcheck disable=SC2016 # the copy's own variables
sed 's/^  forge_pin_main "\$@"$/  echo "$*" >>"$STUB_LOG\/forge-pin"; exit "${FORGE_PIN_EXIT:-0}"/' \
  "$here/forge-pin.sh" >"$fb/scripts/forge-pin.sh"
cat >"$fb/scripts/forge-units.sh" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/forge-units"
echo "forge-units: stub line"
exit "${FORGE_UNITS_EXIT:-0}"
STUB
chmod +x "$fb/scripts/forge-pin.sh" "$fb/scripts/forge-units.sh"
cp "$here/forge/"pin*.txt "$fb/scripts/forge/"
write_codegen() {
  local file
  for file in pin.txt pin-linux-aarch64.txt pin-linux-x86_64.txt; do
    sed "s/^codegen=.*/codegen=$1/" "$here/forge/$file" >"$fb/scripts/forge/$file"
  done
}
write_codegen llvm

# The stubs, written from quoted here-documents: their variables expand when a stub runs. The stub
# cargo logs its folder, CLIPPY_CONF_DIR and arguments; `cargo build` writes the stub gallery where
# Cargo would put the binary (CARGO_TARGET_DIR, the triple, the profile) unless NO_BINARY is set;
# CARGO_EXIT and CLIPPY_EXIT set the status of a build and of a clippy run.
cat >"$work/bin/cargo" <<'STUB'
#!/usr/bin/env bash
printf "%s | %s | %s\n" "$PWD" "${CLIPPY_CONF_DIR:-}" "$*" >>"$STUB_LOG/cargo"
# The variables that decide the codegen, as this call sees them.
for name in RUSTC_WRAPPER FRAMEBIND_FORGE_PLUGIN CARGO_PROFILE_RELEASE_LTO CARGO_TARGET_DIR RUSTFLAGS \
  CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS \
  RUSTC_WORKSPACE_WRAPPER FORGE_OPT FORGE_HOME __FORGE_LLVM_CODEGEN; do
  echo "$name=${!name-<unset>}"
done >"$STUB_LOG/cargo-env"
# The shaders route's two updates, one line a call: UPDATE_D3D_SHADERS, then UPDATE_D3D_BYTECODE.
echo "${UPDATE_D3D_SHADERS:--} ${UPDATE_D3D_BYTECODE:--}" >>"$STUB_LOG/cargo-update"
if [ "$1" = clippy ]; then exit "${CLIPPY_EXIT:-0}"; fi
triple=""
profile=debug
while [ $# -gt 0 ]; do
  case "$1" in
    --target) triple="$2/"; shift ;;
    --release) profile=release ;;
  esac
  shift
done
if [ -z "${NO_BINARY:-}" ]; then
  mkdir -p "$CARGO_TARGET_DIR/$triple$profile"
  cp "$STUB_GALLERY" "$CARGO_TARGET_DIR/$triple$profile/framebind-gallery-desktop"
fi
exit "${CARGO_EXIT:-0}"
STUB
cat >"$work/bin/readelf" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/readelf"
command cat "$READELF_OUT"
exit "${READELF_EXIT:-0}"
STUB
# The gallery prints the file CHECK_OUT, then sleeps until the script stops it (GALLERY_STAYS=1; with
# GALLERY_STAYS=deaf it ignores the first signal, as a hung close would) or exits with GALLERY_EXIT. It records its process id, so a case can see it was stopped.
cat >"$work/gallery" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/gallery"
echo "$$" >"$STUB_LOG/gallery-pid"
if [ "${GALLERY_STAYS:-0}" = deaf ]; then trap "" TERM; fi
command cat "$CHECK_OUT"
if [ "${GALLERY_STAYS:-0}" != 0 ]; then exec sleep 30; fi
exit "${GALLERY_EXIT:-0}"
STUB
cat >"$work/bin/podman" <<'STUB'
#!/usr/bin/env bash
n=$(($(ls "$STUB_LOG" | grep -c '^podman-') + 1))
printf "%s\n" "$@" >"$STUB_LOG/podman-$n"
exit "${PODMAN_EXIT:-0}"
STUB
cat >"$work/bin/uname" <<'STUB'
#!/usr/bin/env bash
machine="${STUB_UNAME:-Linux aarch64}"
if [ "$1" = -m ]; then echo "${machine#* }"; else echo "$machine"; fi
STUB
chmod +x "$work/bin/cargo" "$work/bin/readelf" "$work/gallery" "$work/bin/podman" "$work/bin/uname"
export STUB_LOG="$work/log" STUB_GALLERY="$work/gallery" CARGO_TARGET_DIR="$work/target"
export READELF="$work/bin/readelf" READELF_OUT="$fixtures/readelf-pass.txt" CHECK_OUT="$fixtures/check-pass.txt"
mkdir -p "$STUB_LOG"

failures=0
fail() {
  echo "FAIL: $1" >&2
  failures=$((failures + 1))
}

# Runs build-desktop.sh with the arguments; sets out, err and status.
run() {
  rm -rf "${STUB_LOG:?}"/* "$CARGO_TARGET_DIR"
  status=0
  (cd "$work" && PATH="$work/bin:$PATH" bash "$fb/scripts/build-desktop.sh" "$@") \
    >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
}

# Runs run-container.sh with the arguments; sets out, err and status.
run_container() {
  rm -rf "${STUB_LOG:?}"/*
  status=0
  (cd "$work" && PATH="$work/bin:$PATH" bash "$fb/scripts/desktop/run-container.sh" "$@") \
    >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
}

expect_status() {
  if [ "$status" != "$2" ]; then fail "$1: exit $status, expected $2 (stderr: $err)"; fi
}

expect_err() {
  if [[ "$err" != *"$2"* ]]; then fail "$1: stderr lacks '$2' (stderr: $err)"; fi
}

expect_out() {
  if [[ "$out" != *"$2"* ]]; then fail "$1: stdout lacks '$2' (stdout: $out)"; fi
}

expect_no_cargo() {
  if [ -e "$STUB_LOG/cargo" ]; then fail "$1: reached cargo"; fi
}

log_of() { command cat "$STUB_LOG/$1" 2>/dev/null || true; }

# The gallery the run started is gone when the script returns.
expect_gallery_stopped() {
  local pid
  pid="$(log_of gallery-pid)"
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    fail "$1: the gallery ($pid) still runs"
    kill "$pid" 2>/dev/null || true
  fi
}

# --- bad arguments exit 64: none reaches cargo ---------------------------------------------------
for args in "" "mac" "linux --frobnicate" "linux debug release" "linux --target" \
  "linux --target x86_64-pc-windows-msvc" "windows --target aarch64-unknown-linux-gnu" \
  "windows --check" "linux --check --check" "linux --allow-screenshots --allow-screenshots" \
  "linux --target aarch64-unknown-linux-gnu --target x86_64-unknown-linux-gnu" "linux fast" \
  "linux --exec" "linux --exec /a --exec /b" "windows --exec /a" "linux --codegen" "linux --codegen gcc" "linux --codegen llvm --codegen llvm" "windows --codegen llvm"; do
  # shellcheck disable=SC2086 # each case is a list of words
  run $args
  expect_status "bad arguments exit 64 ($args)" 64
  expect_err "bad arguments exit 64 ($args)" "usage: "
  expect_no_cargo "bad arguments exit 64 ($args)"
done
BUILD_DESKTOP_TIMEOUT_S=soon run linux --check
expect_status "bad arguments exit 64 (timeout)" 64
expect_no_cargo "bad arguments exit 64 (timeout)"
BUILD_DESKTOP_EXIT_TIMEOUT_S=0 run linux --check
expect_status "bad arguments exit 64 (exit timeout)" 64
expect_no_cargo "bad arguments exit 64 (exit timeout)"

# --- release refuses allow-screenshots ------------------------------------------------------------
for route in linux windows; do
  run "$route" release --allow-screenshots
  expect_status "release refuses allow-screenshots ($route)" 64
  expect_err "release refuses allow-screenshots ($route)" "a release build refuses --allow-screenshots"
  expect_no_cargo "release refuses allow-screenshots ($route)"
done
run linux --allow-screenshots
expect_status "a debug build takes allow-screenshots" 0
expect_out "a debug build takes allow-screenshots" "screenshots: nothing to set on Linux"

# --- the Linux route: build and libraries ---------------------------------------------------------
run linux
expect_status "the linux route passes" 0
expect_out "the linux route passes" "needs: libgcc_s.so.1 libc.so.6 ld-linux-aarch64.so.1"
expect_out "the linux route passes" "ok readelf"
if [[ "$(log_of cargo)" != "$fb |  | build --locked -p framebind-gallery-desktop" ]]; then
  fail "the linux route builds the gallery: cargo was '$(log_of cargo)'"
fi
if [ "$(log_of readelf)" != "-d $CARGO_TARGET_DIR/debug/framebind-gallery-desktop" ]; then
  fail "the linux route reads the debug binary: readelf was '$(log_of readelf)'"
fi
if [ -e "$STUB_LOG/gallery" ]; then fail "the linux route without --check ran the gallery"; fi

run linux release --target aarch64-unknown-linux-gnu
expect_status "a release build for a target" 0
if [[ "$(log_of cargo)" != *"build --locked -p framebind-gallery-desktop --release --target aarch64-unknown-linux-gnu" ]]; then
  fail "a release build for a target: cargo was '$(log_of cargo)'"
fi
if [ "$(log_of readelf)" != "-d $CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/framebind-gallery-desktop" ]; then
  fail "a release build for a target: readelf was '$(log_of readelf)'"
fi

READELF_OUT="$fixtures/readelf-wayland.txt" run linux
expect_status "a library outside the list fails" 1
expect_err "a library outside the list fails" "check failed: the binary needs libwayland-client.so.0, which is not on the allowed list"

READELF_OUT="$fixtures/readelf-no-libc.txt" run linux
expect_status "a library list without libc fails" 1
expect_err "a library list without libc fails" "check failed: readelf's NEEDED list (2 entries) lacks libc.so.6"

READELF_OUT="$fixtures/readelf-no-needed.txt" run linux
expect_status "an empty library list fails" 1
expect_err "an empty library list fails" "check failed: readelf's NEEDED list (0 entries) lacks libc.so.6"

READELF_OUT="$fixtures/readelf-static.txt" run linux
expect_status "no dynamic section is a tool failure" 2
expect_err "no dynamic section is a tool failure" "readelf printed no dynamic section"

READELF_EXIT=1 run linux
expect_status "a failing readelf is a tool failure" 2
expect_err "a failing readelf is a tool failure" "error: readelf failed (see target/desktop/linux/readelf.log)"

READELF="$work/no-readelf" run linux
expect_status "no readelf stops before cargo" 2
expect_err "no readelf stops before cargo" "readelf not found"
expect_no_cargo "no readelf stops before cargo"

CARGO_EXIT=101 run linux
expect_status "a failing build is a tool failure" 2
expect_err "a failing build is a tool failure" "error: cargo failed (see target/desktop/linux/cargo.log)"

NO_BINARY=1 run linux
expect_status "a build with no binary fails" 1
expect_err "a build with no binary fails" "cargo made no binary"

# --- the Linux route: the share folder ------------------------------------------------------------
# The folder as the last run left it: its files, and its entry's lines.
share="$CARGO_TARGET_DIR/debug/share"
entry="$share/applications/dev.framebind.gallery.desktop"
exec_line() { sed -n 's/^Exec=//p' "$1" 2>/dev/null || true; }

mkdir -p "$work/tools"
cat >"$work/tools/desktop-file-validate" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/validate"
exit "${VALIDATE_EXIT:-0}"
STUB
chmod +x "$work/tools/desktop-file-validate"

old_umask="$(umask)"
umask 077
run linux
umask "$old_umask"
expect_status "the share folder is written" 0
expect_out "the share folder is written" "ok share"
expect_out "the share folder is written" "share: $share"
want_files="$(printf '%s\n' ./applications/dev.framebind.gallery.desktop ./dbus-1/services/dev.framebind.gallery.service ./icons/hicolor/scalable/apps/dev.framebind.gallery.svg)"
if [ "$(cd "$share" && find . -type f | sort)" != "$want_files" ]; then
  fail "the share folder holds the entry, the bus's file and the icon: $(cd "$share" && find . -type f)"
fi
if [ -n "$(find "$share" -type d ! -perm 755 -o -type f ! -perm 644)" ]; then
  fail "every user can read the share folder"
fi
want_entry="[Desktop Entry]
Type=Application
Name=Framebind Gallery
Exec=$CARGO_TARGET_DIR/debug/framebind-gallery-desktop
Icon=dev.framebind.gallery
StartupWMClass=dev.framebind.gallery
Terminal=false
Categories=Development;"
if [ "$(command cat "$entry")" != "$want_entry" ]; then fail "the entry: $(command cat "$entry")"; fi
service="$share/dbus-1/services/dev.framebind.gallery.service"
want_service="[D-BUS Service]
Name=dev.framebind.gallery
Exec=$CARGO_TARGET_DIR/debug/framebind-gallery-desktop"
if [ "$(command cat "$service")" != "$want_service" ]; then fail "the bus's file: $(command cat "$service")"; fi
# The bus would start an app without the half for nothing.
if ! grep -q 'platform_half(NotificationsHalf::new())' "$gallery_source"; then
  fail "the gallery has the notifications plugin's half, which its bus's file needs"
fi
if ! cmp -s "$icon" \
  "$share/icons/hicolor/scalable/apps/dev.framebind.gallery.svg"; then
  fail "the icon is the gallery's"
fi

CARGO_TARGET_DIR="$work/target/my apps" run linux
if [ "$(exec_line "$work/target/my apps/debug/share/applications/dev.framebind.gallery.desktop")" != \
  "\"$work/target/my apps/debug/framebind-gallery-desktop\"" ]; then
  fail "a path with a space is quoted"
fi

# cargo runs in the repository's root, so a relative target folder is below it.
(cd "$work" && CARGO_TARGET_DIR=rel run linux)
if [ "$(exec_line "$fb/rel/debug/share/applications/dev.framebind.gallery.desktop")" != \
  "$fb/rel/debug/framebind-gallery-desktop" ]; then
  fail "a relative target folder gives an absolute path"
fi
rm -rf "$fb/rel"

run linux --exec /usr/bin/framebind-gallery
expect_status "--exec names the installed program" 0
if [ "$(exec_line "$entry")" != /usr/bin/framebind-gallery ]; then
  fail "--exec names the installed program: $(exec_line "$entry")"
fi
# The quoting rule and then the string rule of the desktop entry specification: \\$ for a dollar
# sign, four backslashes for one.
# shellcheck disable=SC2016 # the characters themselves
run linux --exec '/opt/a$b`c"d\e;f/run'
# shellcheck disable=SC2016
if [ "$(exec_line "$entry")" != '"/opt/a\\$b\\`c\\"d\\\\e;f/run"' ]; then
  fail "--exec escapes what the specification reserves: $(exec_line "$entry")"
fi
# A path that needs an escape has no form that dbus-daemon and dbus-broker both read.
if [ -e "$service" ]; then fail "the bus's file of a path with an escape: $(exec_line "$service")"; fi
run linux --exec "/opt/it's my app/run"
if [ "$(exec_line "$service")" != "\"/opt/it's my app/run\"" ]; then
  fail "a path with a space for the bus: $(exec_line "$service")"
fi
for bad in bin/run "" / /opt/run/ /opt/a=b /opt/a%b $'/opt/a\nHidden=true' $'/opt/a\tb' $'/opt/a\n' /opt/caf$'\303\251'; do
  run linux --exec "$bad"
  expect_status "--exec refuses '$bad'" 64
  expect_err "--exec refuses '$bad'" "error: the program's path is no absolute path"
  expect_no_cargo "--exec refuses '$bad'"
done
CARGO_TARGET_DIR="$work/target/a=b" run linux
expect_status "a built path that no entry can hold" 1
expect_err "a built path that no entry can hold" "check failed: the built program's path has a character that Exec cannot hold (--exec names another)"

PATH="$work/tools:$PATH" run linux
expect_out "desktop-file-validate reads the entry" "ok desktop-file-validate"
if [ "$(log_of validate)" != "$entry" ]; then fail "desktop-file-validate reads the entry: '$(log_of validate)'"; fi
PATH="$work/tools:$PATH" VALIDATE_EXIT=1 run linux
expect_status "an entry that desktop-file-validate refuses" 1
expect_err "an entry that desktop-file-validate refuses" "check failed: desktop-file-validate refuses the entry (see target/desktop/linux/desktop-file-validate.log)"

# Runs the linux route on a gallery source with the title $1 and the app id $2.
run_identity() {
  printf 'const TITLE: &str = "%s";\nconst APP_ID: &str = "%s";\n' "$1" "$2" >"$gallery_source"
  run linux
}
long_id="a.$(printf '%0245d' 0 | tr 0 b)"
run_identity "A" "$long_id"
expect_status "an app id of 247 bytes" 0
for bad in "" gallery dev. .dev dev..gallery dev.2gallery dev.my-gallery dev/x.gallery ../x.y "${long_id}b" 'dev.a b'; do
  run_identity "Gallery" "$bad"
  expect_status "an app id that is none ('$bad')" 1
  expect_err "an app id that is none ('$bad')" "check failed: APP_ID in crates/framebind-gallery-desktop/src/main.rs"
  expect_no_cargo "an app id that is none ('$bad')"
done
for bad in "" " a" "a " @a "?a" "a&b" 'a\nb' "$(printf '%051d' 0)" $'caf\303\251'; do
  run_identity "$bad" dev.framebind.gallery
  expect_status "a title that is none ('$bad')" 1
  expect_err "a title that is none ('$bad')" "check failed: TITLE in crates/framebind-gallery-desktop/src/main.rs"
  expect_no_cargo "a title that is none ('$bad')"
done
printf 'const TITLE: &str = "A";\nconst APP_ID: &str = "a.b";\nconst APP_ID: &str = "a.c";\n' >"$gallery_source"
run linux
expect_status "two app ids" 1
cp "$here/../crates/framebind-gallery-desktop/src/main.rs" "$gallery_source"

mv "$icon" "$work/icon.aside"
run linux
expect_status "no icon is a tool failure" 2
expect_err "no icon is a tool failure" "error: cannot write"
mv "$work/icon.aside" "$icon"

# --- the Linux route: the check run ---------------------------------------------------------------
run linux --check
expect_status "check passes on a presented frame and zero at rest" 0
expect_out "check passes on a presented frame and zero at rest" "presented=1"
expect_out "check passes on a presented frame and zero at rest" "ok check"
if [ "$(log_of gallery)" != "--check" ]; then fail "the check run passes --check: '$(log_of gallery)'"; fi

GALLERY_EXIT=139 run linux --check
expect_status "a pass, then a crash in the close fails" 1
expect_err "a pass, then a crash in the close fails" "check failed: the run passed, then exited 139 instead of 0 (see target/desktop/linux/check.log)"
if [[ "$out" == *"ok check"* ]]; then fail "a pass, then a crash in the close fails: printed ok check"; fi

GALLERY_STAYS=1 BUILD_DESKTOP_EXIT_TIMEOUT_S=1 run linux --check
expect_status "a pass, then a run that stays fails" 1
expect_err "a pass, then a run that stays fails" "check failed: the run passed, then did not end in 1 s (see target/desktop/linux/check.log)"
expect_gallery_stopped "a pass, then a run that stays fails"

GALLERY_STAYS=deaf BUILD_DESKTOP_EXIT_TIMEOUT_S=1 run linux --check
expect_status "a run that ignores the stop is killed" 1
expect_err "a run that ignores the stop is killed" "did not end in 1 s"
expect_gallery_stopped "a run that ignores the stop is killed"

CHECK_OUT="$fixtures/check-frame-at-rest.txt" GALLERY_STAYS=1 run linux --check
expect_status "check fails on a frame at rest" 1
expect_err "check fails on a frame at rest" "check failed: 1 frames at rest"
expect_gallery_stopped "check fails on a frame at rest"

CHECK_OUT="$fixtures/check-cpu-at-rest.txt" GALLERY_STAYS=1 run linux --check
expect_status "check fails on cpu at rest" 1
expect_err "check fails on cpu at rest" "check failed: 3 cpu ticks at rest"

# The gallery has an app id, so it gets its folders and gives its id away: a line that says otherwise
# is a fault of the host's.
for line in check-no-folders:limit=folders check-no-app-id:warning=AppId; do
  CHECK_OUT="$fixtures/${line%%:*}.txt" run linux --check
  expect_status "check fails on ${line#*:}" 1
  expect_err "check fails on ${line#*:}" "check failed: the host logged ${line#*:}"
done

CHECK_OUT="$fixtures/check-no-frame.txt" GALLERY_STAYS=1 run linux --check
expect_status "a rest line before a frame fails" 1
expect_err "a rest line before a frame fails" "check failed: a rest line before any presented frame"

CHECK_OUT="$fixtures/check-malformed-rest.txt" GALLERY_STAYS=1 run linux --check
expect_status "a malformed rest line fails" 1
expect_err "a malformed rest line fails" "check failed: a malformed rest line"

CHECK_OUT="$fixtures/check-no-rest.txt" run linux --check
expect_status "a run that ends with no rest line fails" 1
expect_err "a run that ends with no rest line fails" "check failed: the run exited 0 with no verdict (see target/desktop/linux/check.log)"

CHECK_OUT="$fixtures/check-no-rest.txt" GALLERY_STAYS=1 BUILD_DESKTOP_TIMEOUT_S=1 run linux --check
expect_status "a run with no rest line times out" 1
expect_err "a run with no rest line times out" "check failed: no verdict in 1 s"
expect_gallery_stopped "a run with no rest line times out"

GALLERY_EXIT=3 CHECK_OUT="$fixtures/check-no-rest.txt" run linux --check
expect_status "a run that fails to start fails" 1
expect_err "a run that fails to start fails" "the run exited 3"

# --- the Linux route on forge ---------------------------------------------------------------------
# What a shell can export that changes the code forge writes with no error: no forge call sees it.
flags_in_shell=(RUSTFLAGS=-Cx CARGO_ENCODED_RUSTFLAGS=-Cx CARGO_BUILD_RUSTFLAGS=-Cx
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS=-Cx RUSTC_WORKSPACE_WRAPPER=/x FORGE_OPT=0
  __FORGE_LLVM_CODEGEN=1)
forge_home="$work/forge-home"
# What the stub cargo of a forge call sees: the wrapper, the pin's plugin, LTO off, the forge folder
# $1 and none of flags_in_shell.
forge_call_env() {
  printf '%s\n' "RUSTC_WRAPPER=$fb/scripts/forge-rustc.sh" \
    "FRAMEBIND_FORGE_PLUGIN=$forge_home/backend/librustc_codegen_forge.so" CARGO_PROFILE_RELEASE_LTO=false \
    "CARGO_TARGET_DIR=$1" "RUSTFLAGS=<unset>" "CARGO_ENCODED_RUSTFLAGS=<unset>" "CARGO_BUILD_RUSTFLAGS=<unset>" \
    "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS=<unset>" "RUSTC_WORKSPACE_WRAPPER=<unset>" \
    "FORGE_OPT=<unset>" "FORGE_HOME=<unset>" "__FORGE_LLVM_CODEGEN=<unset>"
}
# Runs build-desktop.sh with flags_in_shell exported; sets out, err and status, as run does.
run_forge() {
  (
    export FORGE_HOME="$forge_home" "${flags_in_shell[@]}"
    run "$@"
    echo "$status" >"$work/status"
  )
  status="$(command cat "$work/status")"
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
}

write_codegen forge
gnu=aarch64-unknown-linux-gnu
run_forge linux
expect_status "a forge build" 0
expect_out "a forge build" "ok forge-pin"
expect_out "a forge build" "forge-units: stub line"
expect_out "a forge build" "binary: $CARGO_TARGET_DIR/forge/$gnu/debug/framebind-gallery-desktop"
# The wrapper picks forge by --target, so the build names the machine's own triple.
if [ "$(log_of cargo)" != "$fb |  | build --locked -p framebind-gallery-desktop --target $gnu" ]; then
  fail "a forge build names its target: cargo was '$(log_of cargo)'"
fi
if [ "$(log_of cargo-env)" != "$(forge_call_env "$CARGO_TARGET_DIR/forge")" ]; then
  fail "a forge build's environment: '$(log_of cargo-env)'"
fi
if [ "$(log_of forge-pin)" != check ]; then fail "a forge build checks the pin once: '$(log_of forge-pin)'"; fi
if [ "$(log_of forge-units)" != "check $CARGO_TARGET_DIR/forge/framebind-forge-units.log $gnu framebind-gallery-desktop debug" ]; then
  fail "a forge build checks its units: '$(log_of forge-units)'"
fi

run_forge linux release --target x86_64-unknown-linux-gnu
expect_status "a forge release build for a target" 0
if [[ "$(log_of forge-units)" != *" x86_64-unknown-linux-gnu framebind-gallery-desktop release" ]]; then
  fail "a forge release build checks its own units: '$(log_of forge-units)'"
fi

# cargo runs rustc in each crate's folder, so a relative CARGO_TARGET_DIR is made absolute.
# In a subshell in the test's own folder, since run deletes that folder first.
(cd "$work" && CARGO_TARGET_DIR=target/rel run_forge linux)
if [ "$(log_of cargo-env | sed -n 's/^CARGO_TARGET_DIR=//p')" != "$fb/target/rel/forge" ]; then
  fail "a relative CARGO_TARGET_DIR: '$(log_of cargo-env)'"
fi

FORGE_PIN_EXIT=2 run_forge linux
expect_status "a failing pin check stops the build" 2
expect_err "a failing pin check stops the build" "error: forge failed (see target/desktop/linux/forge-pin.log)"
expect_no_cargo "a failing pin check stops the build"

FORGE_UNITS_EXIT=1 run_forge linux
expect_status "a crate not on forge fails the build" 1
expect_err "a crate not on forge fails the build" "check failed: a crate of the binary was not compiled by forge (see target/desktop/linux/forge-units.log)"
FORGE_UNITS_EXIT=2 run_forge linux
expect_status "a units check that cannot run is a tool failure" 2
CARGO_EXIT=101 run_forge linux
expect_status "a failing forge build is a tool failure" 2
expect_err "a failing forge build is a tool failure" "error: cargo failed (see target/desktop/linux/cargo.log)"
if [ -e "$STUB_LOG/forge-units" ]; then fail "a failing forge build: the units were checked"; fi

STUB_UNAME="Linux riscv64" run_forge linux
expect_status "a machine without a pin builds on LLVM" 0
STUB_UNAME="Linux riscv64" run_forge linux --codegen forge
expect_status "a machine forge has no plugin for" 2
expect_err "a machine forge has no plugin for" "error: no forge build for riscv64-unknown-linux-gnu (--codegen llvm builds without forge)"
expect_no_cargo "a machine forge has no plugin for"

# --codegen llvm builds once without forge: the call and its environment are those of before.
run_forge linux --codegen llvm
expect_status "--codegen llvm" 0
if [ "$(log_of cargo)" != "$fb |  | build --locked -p framebind-gallery-desktop" ] || [ -e "$STUB_LOG/forge-pin" ] ||
  [ -e "$STUB_LOG/forge-units" ]; then
  fail "--codegen llvm builds as before forge: cargo was '$(log_of cargo)'"
fi
llvm_env="$(log_of cargo-env)"
for want in "RUSTC_WRAPPER=<unset>" "FRAMEBIND_FORGE_PLUGIN=<unset>" "CARGO_PROFILE_RELEASE_LTO=<unset>" \
  "CARGO_TARGET_DIR=$CARGO_TARGET_DIR" RUSTFLAGS=-Cx; do
  if ! grep -qxF -- "$want" <<<"$llvm_env"; then fail "--codegen llvm keeps '$want': $llvm_env"; fi
done

write_codegen llvm
run_forge linux --codegen forge
expect_status "--codegen forge over an llvm pin" 0
expect_out "--codegen forge over an llvm pin" "ok forge-pin"
write_codegen gcc
run linux
expect_status "a pin with an unknown codegen" 2
expect_err "a pin with an unknown codegen" "error: scripts/forge/pin.txt: codegen is neither forge nor llvm"
expect_no_cargo "a pin with an unknown codegen"
write_codegen llvm

# --- the Windows route: type checks only ----------------------------------------------------------
run windows
expect_status "the windows route checks both targets" 0
cargo_log="$(log_of cargo)"
windows_halves="-p framebind-plugin-https-desktop -p framebind-plugin-connectivity-desktop -p framebind-plugin-file-picker-desktop -p framebind-plugin-demo-desktop -p framebind-plugin-live-update-desktop -p framebind-plugin-notifications-desktop -p framebind-plugin-secure-store-desktop"
for t in x86_64-pc-windows-msvc aarch64-pc-windows-msvc; do
  if [[ "$cargo_log" != *"|  | clippy --target $t -p framebind-render -p framebind-text -p framebind-core -p framebind-layout -p framebind-widgets -p framebind-host -p framebind-desktop -p framebind-windows -p framebind-gallery-desktop $windows_halves --all-targets -- -D warnings"* ]]; then
    fail "the windows route lints $t: cargo was '$cargo_log'"
  fi
  if [[ "$cargo_log" != *"| lints | clippy --target $t --no-deps -p framebind-render"*"-p framebind-gallery-desktop $windows_halves -- -D clippy::too_many_lines -D clippy::excessive_nesting -D clippy::cognitive_complexity"* ]]; then
    fail "the windows route checks the function limits on $t: cargo was '$cargo_log'"
  fi
  if [[ "$cargo_log" != *"|  | clippy --target $t -p framebind-desktop -- -D warnings"* ]]; then
    fail "the windows route checks what an app gets on $t: cargo was '$cargo_log'"
  fi
done
if [[ "$cargo_log" == *" build "* ]]; then fail "the windows route built: '$cargo_log'"; fi

run windows release --target x86_64-pc-windows-msvc
expect_status "the windows route checks one target" 0
if [ "$(log_of cargo | wc -l | tr -d ' ')" != 3 ] || [[ "$(log_of cargo)" == *aarch64* ]] ||
  [[ "$(log_of cargo)" != *"clippy --target x86_64-pc-windows-msvc --release -p"* ]]; then
  fail "the windows route checks one target: cargo was '$(log_of cargo)'"
fi

CLIPPY_EXIT=101 run windows
expect_status "a clippy finding fails the windows route" 1
expect_err "a clippy finding fails the windows route" "check failed: clippy on x86_64-pc-windows-msvc (see target/desktop/windows/clippy-x86_64-pc-windows-msvc.log)"

# --- the shaders route: naga, FXC and the manifest, on Windows only --------------------------------
# A stub FXC logs its folder and arguments and writes the file after -Fo, or exits with FXC_EXIT.
cat >"$work/bin/fxc.exe" <<'STUB'
#!/usr/bin/env bash
printf "%s | %s\n" "${PWD##*/}" "$*" >>"$STUB_LOG/fxc"
if [ -n "${FXC_EXIT:-}" ]; then exit "$FXC_EXIT"; fi
while [ $# -gt 0 ]; do
  if [ "$1" = -Fo ]; then echo DXBC >"$2"; fi
  shift
done
STUB
chmod +x "$work/bin/fxc.exe"
shaders="$fb/crates/framebind-render/shaders/d3d"
mkdir -p "$shaders"
windows_uname="MINGW64_NT-10.0-26100 x86_64"

for args in "shaders debug" "shaders --check" "shaders --target x86_64-pc-windows-msvc"; do
  # shellcheck disable=SC2086 # each case is a list of words
  run $args
  expect_status "the shaders route takes no argument ($args)" 64
  expect_no_cargo "the shaders route takes no argument ($args)"
done

FXC="$work/bin/fxc.exe" run shaders
expect_status "the shaders route refuses a machine that is not Windows" 2
expect_err "the shaders route refuses a machine that is not Windows" "error: the shaders route runs on Windows"
expect_no_cargo "the shaders route refuses a machine that is not Windows"

STUB_UNAME="$windows_uname" WINDOWS_KITS_BIN="$work/no-kits" run shaders
expect_status "the shaders route needs FXC" 2
expect_err "the shaders route needs FXC" "error: fxc.exe not found"
expect_no_cargo "the shaders route needs FXC"

# The SDK's newest version folder for the machine's processor.
kits="$work/kits"
mkdir -p "$kits/10.0.19041.0/x64" "$kits/10.0.26100.0/x64" "$kits/10.0.26100.0/arm64"
for dir in 10.0.19041.0/x64 10.0.26100.0/arm64; do printf 'exit 9\n' >"$kits/$dir/fxc.exe"; done
cp "$work/bin/fxc.exe" "$kits/10.0.26100.0/x64/fxc.exe"
: >"$shaders/line.hlsl"
: >"$shaders/quad_position.hlsl"
echo old >"$shaders/stale.vs.cso"
STUB_UNAME="$windows_uname" WINDOWS_KITS_BIN="$kits" run shaders
expect_status "the shaders route passes" 0
expect_out "the shaders route passes" "ok fxc line"
expect_out "the shaders route passes" "ok fxc quad_position"
expect_out "the shaders route passes" "ok manifest"
if [ -e "$shaders/stale.vs.cso" ]; then fail "the shaders route deletes the old bytecode"; fi
for file in line.vs.cso line.ps.cso quad_position.vs.cso quad_position.ps.cso; do
  if [ ! -f "$shaders/$file" ]; then fail "the shaders route writes $file"; fi
done
fxc_log="$(log_of fxc)"
flags="-nologo -O3 -Ges -Qstrip_debug -Qstrip_priv -Qstrip_reflect"
for expected in \
  "d3d | $flags -T vs_4_0 -E vs_main -Fo line.vs.cso line.hlsl" \
  "d3d | $flags -T ps_4_0 -E fs_main -Fo line.ps.cso line.hlsl" \
  "d3d | $flags -T vs_4_0 -E vs_main -Fo quad_position.vs.cso quad_position.hlsl" \
  "d3d | $flags -T ps_4_0 -E fs_main -Fo quad_position.ps.cso quad_position.hlsl"; do
  if [[ "$fxc_log" != *"$expected"* ]]; then fail "the shaders route runs FXC as '$expected': fxc was '$fxc_log'"; fi
done
test_call="test --locked -p framebind-render --test d3d_shaders -- --exact every_hlsl_source_matches_its_manifest_hash"
if [ "$(grep -c -- "$test_call" "$STUB_LOG/cargo")" != 3 ]; then
  fail "the shaders route runs the manifest test three times: cargo was '$(log_of cargo)'"
fi
if [ "$(log_of cargo-update)" != "$(printf '1 -\n- 1\n- -')" ]; then
  fail "the shaders route writes the HLSL, then lists the bytecode, then checks: '$(log_of cargo-update)'"
fi

STUB_UNAME="$windows_uname" FXC="$work/bin/fxc.exe" CARGO_EXIT=101 run shaders
expect_status "a failing naga step fails the shaders route" 2
expect_err "a failing naga step fails the shaders route" "error: naga failed (see target/desktop/shaders/naga.log)"
if [ -e "$STUB_LOG/fxc" ]; then fail "a failing naga step reaches FXC"; fi

STUB_UNAME="$windows_uname" FXC="$work/bin/fxc.exe" FXC_EXIT=1 run shaders
expect_status "a failing FXC fails the shaders route" 2
expect_err "a failing FXC fails the shaders route" "error: fxc failed (see target/desktop/shaders/fxc-line-vs.log)"

# --- run-container.sh -----------------------------------------------------------------------------
run_container
expect_status "run-container needs a command" 64
expect_err "run-container needs a command" "usage: "

run_container scripts/build-desktop.sh linux --check
expect_status "run-container builds and runs" 0
build_args="$(log_of podman-1)"
run_args="$(log_of podman-2)"
channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$fb/rust-toolchain.toml")"
for want in build "RUST_TOOLCHAIN=$channel" "RUST_COMPONENTS=clippy rustfmt" \
  "RUST_TARGETS=aarch64-linux-android x86_64-linux-android aarch64-apple-ios aarch64-apple-ios-macabi aarch64-apple-ios-sim x86_64-apple-ios x86_64-pc-windows-msvc aarch64-pc-windows-msvc x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu" \
  "FORGE_VERSION=$(sed -n 's/^version=//p' "$here/forge/pin.txt")" \
  "FORGE_SHA256_AARCH64=$(sed -n 's/^asset_sha256=//p' "$here/forge/pin-linux-aarch64.txt")" \
  "FORGE_SHA256_X86_64=$(sed -n 's/^asset_sha256=//p' "$here/forge/pin-linux-x86_64.txt")" \
  "$fb/scripts/desktop/Containerfile" "framebind-desktop:$channel"; do
  if ! grep -qxF -- "$want" <<<"$build_args"; then fail "run-container builds with '$want': $build_args"; fi
done
for want in run --rm "$fb:/work:ro" "$fb/target:/work/target:rw" \
  "CARGO_TARGET_DIR=/work/target/container" "TMPDIR=/work/target/container/tmp" "framebind-desktop:$channel" \
  scripts/build-desktop.sh linux --check; do
  if ! grep -qxF -- "$want" <<<"$run_args"; then fail "run-container runs with '$want': $run_args"; fi
done
writable="$(grep -E '^/.*:rw$' <<<"$run_args" || true)"
if [ "$writable" != "$fb/target:/work/target:rw" ]; then
  fail "run-container mounts only the target folder writable: $writable"
fi
if [ ! -d "$fb/target" ]; then fail "run-container makes the target folder it mounts"; fi
if [ "$(tail -n 3 <<<"$run_args")" != $'scripts/build-desktop.sh\nlinux\n--check' ]; then
  fail "run-container passes the command last and whole: $run_args"
fi

mv "$fb/scripts/forge/pin-linux-x86_64.txt" "$work/pin.aside"
run_container true
expect_status "run-container without a machine's forge pin" 2
expect_err "run-container without a machine's forge pin" "error: scripts/forge/ has no version or Linux asset_sha256"
if [ -e "$STUB_LOG/podman-1" ]; then fail "run-container without a machine's forge pin: reached podman"; fi
mv "$work/pin.aside" "$fb/scripts/forge/pin-linux-x86_64.txt"

PODMAN="$work/no-podman" run_container true
expect_status "run-container without podman" 2
expect_err "run-container without podman" "podman not found"

PODMAN_EXIT=125 run_container true
expect_status "a failing image build" 2
expect_err "a failing image build" "error: podman build failed"

if [ "$failures" != 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "build-desktop-test: all cases passed"
