#!/usr/bin/env bash
# Packs the finished gallery into the folder $1 and starts it from there with --check. From framebind/.
set -euo pipefail
out="$1"
program=target/x86_64-pc-windows-msvc/release/framebind-gallery-desktop.exe
mkdir -p "$out/assets"
cp "$program" "$out/"
cp -R android/gallery/src/main/assets/. "$out/assets/"
cp -R crates/framebind-gallery-desktop/assets/. "$out/assets/"
cp ../tools/windows-gallery/README.txt ../tools/windows-gallery/start-with-log.cmd "$out/"

# A PC without Microsoft's C++ runtime cannot start a program that names it.
if grep -a -i -o -E 'vcruntime[0-9_]*\.dll|msvcp[0-9]*\.dll' "$program" | sort -u | grep .; then
  echo "::error::the program needs Microsoft's C++ runtime" && exit 1
fi

log="$RUNNER_TEMP/check.log"
code=0
(cd "$out" && timeout 60 ./framebind-gallery-desktop.exe --check </dev/null) >"$log" 2>&1 || code=$?
tr -d '\r' <"$log"
if [ "$code" != 0 ]; then echo "::error::the check run ended with $code" && exit 1; fi
grep -qE 'presented=[1-9]' "$log" || { echo "::error::no frame was presented"; exit 1; }
if grep -E 'limit=folders|warning=AppId' "$log"; then echo "::error::the app has no folders or no id" && exit 1; fi

sum="$(sha256sum "$out/framebind-gallery-desktop.exe" | cut -d' ' -f1)"
echo "::notice title=$(basename "$out")::$(stat -c %s "$out/framebind-gallery-desktop.exe") bytes, sha256 $sum, $(find "$out/assets" -type f | wc -l) pictures; $(grep -E -o 'render_backend=[A-Za-z0-9]+' "$log" | head -1)"
