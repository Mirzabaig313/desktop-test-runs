# The gallery logs a `frames=` line a second when the property is 1. It reads it at start.
setprop debug.framebind.frame_stats "$FS_VALUE" > "$D/$FS_FILE" 2>&1
code=$?
getprop debug.framebind.frame_stats > "$D/$FS_FILE.read" 2>&1
echo "frame_stats_set_exit=$code frame_stats_read_bytes=$(bytes "$D/$FS_FILE.read")"
echo "frame_stats_is_1=$(grep -c -x '1' "$D/$FS_FILE.read" || true)"
