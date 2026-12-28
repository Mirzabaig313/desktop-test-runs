# Turns on and clears SurfaceFlinger's per-layer statistics before the window.
dumpsys SurfaceFlinger --timestats -enable > "$D/$PREFIX-sf-timestats-enable.txt" 2>&1
code=$?
echo "sf_timestats_enable_exit=$code sf_timestats_enable_bytes=$(bytes "$D/$PREFIX-sf-timestats-enable.txt")"
dumpsys SurfaceFlinger --timestats -clear > "$D/$PREFIX-sf-timestats-clear.txt" 2>&1
code=$?
echo "sf_timestats_clear_exit=$code"
