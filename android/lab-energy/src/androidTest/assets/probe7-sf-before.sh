# Probe 7, one arm, just before the window: SurfaceFlinger's per-layer statistics are turned on and
# cleared, so the dump after the window counts the frames the compositor presented in the window.
# The caller sets PREFIX. Whether the shell may do that on a user build is what the exit codes show.
dumpsys SurfaceFlinger --timestats -enable > "$D/$PREFIX-sf-timestats-enable.txt" 2>&1
code=$?
echo "sf_timestats_enable_exit=$code sf_timestats_enable_bytes=$(bytes "$D/$PREFIX-sf-timestats-enable.txt")"
dumpsys SurfaceFlinger --timestats -clear > "$D/$PREFIX-sf-timestats-clear.txt" 2>&1
code=$?
echo "sf_timestats_clear_exit=$code"
