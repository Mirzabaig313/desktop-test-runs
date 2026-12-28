# The gallery's `frames=` lines with epoch times. The buffer is not cleared; the reader cuts by
# time.
logcat -d -v epoch -s Framebind:I > "$D/$PREFIX-framebind-log.txt" 2>&1
code=$?
echo "logcat_exit=$code logcat_bytes=$(bytes "$D/$PREFIX-framebind-log.txt")"
echo "logcat_frames_lines=$(matches 'frames=' "$D/$PREFIX-framebind-log.txt")"
