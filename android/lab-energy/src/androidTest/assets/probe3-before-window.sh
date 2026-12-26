# Probe 3, one arm, before the measured window. The caller sets PREFIX (the arm's file name
# prefix), PKG (the arm's app), APP_UID (the app's uid from PackageManager, empty when unknown),
# TRACE_MS and SETTLE_S. In order: thermal status, the app's uid, `dumpsys batterystats --reset`,
# then a Perfetto rails trace started in the background. The perfetto process (its own SELinux
# domain) may read neither /data/local/tmp nor write to /sdcard, so the config goes to it on
# stdin and its output to a file in the trace folder, which this shell copies to $D afterwards.
# The last line waits SETTLE_S so the trace is sampling before the window starts.
thermal_status() { grep -m 1 'Thermal Status' "$1" 2>/dev/null | tr -dc '0-9'; }

dumpsys thermalservice 2>&1 | head -n 40 > "$D/$PREFIX-thermal-before.txt"
status="$(thermal_status "$D/$PREFIX-thermal-before.txt")"
echo "thermal_before_found=$([ -n "$status" ] && echo 1 || echo 0)"
[ -z "$status" ] || echo "thermal_before=$status"

# The uid: the caller's, else the first `userId=` or `appId=` line of `dumpsys package`
# (Android 16 prints appId=; `sharedUserId=` does not match, its U is upper case).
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

# As probe 2, which made a trace on a Test Lab Pixel 8: the config goes on stdin (perfetto may
# not read /data/local/tmp) and its output to a file the shell opens on /sdcard. SELinux refuses
# perfetto's own writes to that file, which loses its messages and nothing else; the shell may
# not create files in the trace folder, so the output is not sent there.
trace="$TRACE_DIR/fb-rails-$PREFIX.perfetto-trace"
rm -f "$trace"
RAILS_DURATION_MS="$TRACE_MS"
rails_config | perfetto --background --txt -c - -o "$trace" > "$D/$PREFIX-perfetto-start.txt" 2>&1
code=$?
echo "perfetto_start_exit=$code start_output_bytes=$(bytes "$D/$PREFIX-perfetto-start.txt")"
sleep "$SETTLE_S"
