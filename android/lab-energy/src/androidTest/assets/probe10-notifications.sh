# Probe 10, one arm: what the notification service holds for the app, as the positive control of
# the trace (an empty count means no live update was posted, so a missing source says nothing).
# The caller sets PREFIX, PKG and STAGE (a word: `start`, `advance` or `cleanup`). PKG is one
# package, or several joined by `|` (the cleanup counts both apps in one line). Keeps only the
# service's record lines for the package in `$PREFIX-notifications-$STAGE.txt` and prints their
# count. The record's `pkg=` is not redacted, so the dump needs no flag that shows redacted text.
file="$D/$PREFIX-notifications-$STAGE.txt"
dumpsys notification 2> /dev/null | grep -E "NotificationRecord\(.*pkg=($PKG) " > "$file"
echo "notification_records_$STAGE=$(lines "$file")"
