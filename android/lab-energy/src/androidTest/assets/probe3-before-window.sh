# Before the window: thermal status, uid, batterystats reset and a rails trace in the background.
# Perfetto may not read /data/local/tmp or write /sdcard, so the config goes on stdin.
thermal_status() { grep -m 1 'Thermal Status' "$1" 2>/dev/null | tr -dc '0-9'; }

dumpsys thermalservice 2>&1 | head -n 40 > "$D/$PREFIX-thermal-before.txt"
status="$(thermal_status "$D/$PREFIX-thermal-before.txt")"
echo "thermal_before_found=$([ -n "$status" ] && echo 1 || echo 0)"
[ -z "$status" ] || echo "thermal_before=$status"

# `sharedUserId=` does not match, its U is upper case. Android 16 prints appId=.
uid="$(echo "$APP_UID" | tr -dc '0-9')"
echo "uid_from_caller=$([ -n "$uid" ] && echo 1 || echo 0)"
if [ -z "$uid" ]; then
  uid="$(dumpsys package "$PKG" 2>/dev/null | grep -m 1 -E 'userId=|appId=' | tr -dc '0-9')"
fi
echo "$uid" > "$D/$PREFIX-uid.txt"
echo "uid_found=$([ -n "$uid" ] && echo 1 || echo 0)"

dumpsys batterystats --reset > "$D/$PREFIX-bstats-reset.txt" 2>&1
code=$?
echo "bstats_reset_exit=$code bstats_reset_bytes=$(bytes "$D/$PREFIX-bstats-reset.txt")"
echo "bstats_reset_refused=$(matches 'denial|denied|not allowed|permission' "$D/$PREFIX-bstats-reset.txt")"

# SELinux refuses perfetto's writes to this file, which loses only its messages. The shell may not
# create files in the trace folder.
trace="$TRACE_DIR/fb-rails-$PREFIX.perfetto-trace"
rm -f "$trace"
RAILS_DURATION_MS="$TRACE_MS"
rails_config | perfetto --background --txt -c - -o "$trace" > "$D/$PREFIX-perfetto-start.txt" 2>&1
code=$?
echo "perfetto_start_exit=$code start_output_bytes=$(bytes "$D/$PREFIX-perfetto-start.txt")"
sleep "$SETTLE_S"
