# Probe 7: sets debug.framebind.frame_stats to $FS_VALUE (1 makes the gallery log a `frames=` line
# a second; empty clears it) and reads it back. The caller sets FS_VALUE and FS_FILE (a file name
# in the output folder). The gallery reads the property when it starts, so this runs before the arms.
setprop debug.framebind.frame_stats "$FS_VALUE" > "$D/$FS_FILE" 2>&1
code=$?
getprop debug.framebind.frame_stats > "$D/$FS_FILE.read" 2>&1
echo "frame_stats_set_exit=$code frame_stats_read_bytes=$(bytes "$D/$FS_FILE.read")"
echo "frame_stats_is_1=$(grep -c -x '1' "$D/$FS_FILE.read" || true)"
