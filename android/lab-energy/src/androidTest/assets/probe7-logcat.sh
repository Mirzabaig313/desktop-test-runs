# Probe 7, one arm, after the window: the gallery's `frames=` lines (tag Framebind, one a second
# while it draws, with debug.framebind.frame_stats=1), with epoch timestamps, so the reader can cut
# them to the window without the device's time zone. The caller sets PREFIX. The buffer is not
# cleared: the lines of earlier arms stay and are cut away by their times.
logcat -d -v epoch -s Framebind:I > "$D/$PREFIX-framebind-log.txt" 2>&1
code=$?
echo "logcat_exit=$code logcat_bytes=$(bytes "$D/$PREFIX-framebind-log.txt")"
echo "logcat_frames_lines=$(matches 'frames=' "$D/$PREFIX-framebind-log.txt")"
