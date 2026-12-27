#!/usr/bin/env bash
# Trial only. sign.sh plain|refuse|signed
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck disable=SC2016 # the backticks are the table's own
names="$(sed -n 's/^| `dev\.framebind:\([a-z-]*\)` |.*/\1/p' PACKAGES.md)"
tasks=(:build-logic:publishAllPublicationsToStagingRepository)
for name in $names; do tasks+=(":$name:publishReleasePublicationToStagingRepository"); done
echo "tasks: ${tasks[*]}"
gradle() { (cd android && ./gradlew --console=plain "$@"); }
staging() { find android plugins -type d -name staging-repo -path '*build*' | sort; }
files() { staging | while read -r folder; do find "$folder" -type f ! -name 'maven-metadata.xml*' ! -name '*.md5' ! -name '*.sha1' ! -name '*.sha256' ! -name '*.sha512'; done; }
case "$1" in
  plain)
    gradle "${tasks[@]}"
    files | sed "s#$root/##"
    [ "$(files | grep -c '\.pom$')" = "$((${#tasks[@]} + 1))" ] || { echo "error: a POM is missing"; exit 1; }
    if grep -q '\.asc$' <<<"$(files)"; then echo "error: signed without the switch"; exit 1; fi
    ;;
  refuse)
    if gradle -Pframebind.sign=true "${tasks[@]}" >"$RUNNER_TEMP/refuse.log" 2>&1; then echo "error: it went on without a key"; exit 1; fi
    grep -m1 'neither signingKey nor signing.gnupg.keyName' "$RUNNER_TEMP/refuse.log" || { tail -n 30 "$RUNNER_TEMP/refuse.log"; echo "error: another reason"; exit 1; }
    ;;
  signed)
    export GNUPGHOME="$RUNNER_TEMP/gnupg"
    mkdir -m 0700 "$GNUPGHOME"
    gpg --batch --quiet --passphrase '' --quick-generate-key 'A Rehearsal <rehearsal@example.invalid>' rsa4096 sign 2d
    key="$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
    mkdir -p ~/.gradle
    echo "signing.gnupg.keyName=$key" >>~/.gradle/gradle.properties
    gradle -Pframebind.sign=true "${tasks[@]}"
    count=0
    while read -r file; do
      case "$file" in *.asc) continue ;; esac
      [ -f "$file.asc" ] || { echo "error: unsigned: ${file#"$root/"}"; exit 1; }
      status="$(gpg --batch --status-fd 1 --verify "$file.asc" "$file" 2>/dev/null)" || true
      grep -q "^\[GNUPG:\] VALIDSIG $key" <<<"$status" || { echo "error: a bad signature: $file"; exit 1; }
      count=$((count + 1))
    done < <(files)
    echo "signed and checked: $count files in $(staging | wc -l) folders"
    [ "$count" -gt 10 ]
    echo "::notice title=Signed::$count files, $(files | grep -v '\.asc$' | sed 's#.*/staging-repo/##' | sort | tr '\n' ' ')"
    ;;
esac
