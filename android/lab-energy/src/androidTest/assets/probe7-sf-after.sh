# Probes 7 and 8, one arm, just after the window: the compositor's view of the arm app's layer. The
# caller sets PREFIX and PKG. Two readings, and the exit codes and sizes show which the shell may take:
#   --timestats -dump   per-layer totalFrames and droppedFrames since probe7-sf-before.sh cleared them
#   --latency <layer>   the timestamps of the layer's last 127 frames (CLOCK_MONOTONIC, ns)
# The layer is chosen from `dumpsys SurfaceFlinger --list` (on Android 16 the lines are
# `RequestedLayerState{<name> parentId=<n>}`; a name may start with a hex token and a space). A
# SurfaceView's buffer layer `SurfaceView[<package>/<activity>]@0(BLAST)#<n>` comes first, because a
# Flutter app's frames go there; otherwise the first name that starts with "<package>/" (a window's
# frame layer may carry the prefix "VRI-") and ends in "#<number>". The names go to files only.
dumpsys SurfaceFlinger --timestats -dump > "$D/$PREFIX-sf-timestats.txt" 2>&1
code=$?
echo "sf_timestats_exit=$code sf_timestats_bytes=$(bytes "$D/$PREFIX-sf-timestats.txt")"
echo "sf_timestats_layer_records=$(matches "^layerName = ([0-9a-f]+ )?(VRI-|SurfaceView\\[)?$PKG/" "$D/$PREFIX-sf-timestats.txt")"

dumpsys SurfaceFlinger --list > "$D/$PREFIX-sf-list.txt" 2>&1
code=$?
names="$(tr -d '\r' < "$D/$PREFIX-sf-list.txt" | sed -e 's/^[[:space:]]*//' -e 's/^RequestedLayerState{//' \
  -e 's/ parentId=.*$//' -e 's/}$//')"
surface_views="$(echo "$names" | grep -E "^([0-9a-f]+ )?SurfaceView\\[$PKG/.*\\]@[0-9]+\\(BLAST\\)#[0-9]+$")"
windows="$(echo "$names" | grep -E "^(VRI-)?$PKG/.*#[0-9]+$")"
candidates="$surface_views"
[ -z "$candidates" ] || [ -z "$windows" ] || candidates="$candidates
$windows"
[ -n "$candidates" ] || candidates="$windows"
layer="$(echo "$candidates" | head -n 1)"
: > "$D/$PREFIX-sf-layer.txt"
[ -z "$candidates" ] || echo "$candidates" > "$D/$PREFIX-sf-layer.txt"
echo "sf_list_exit=$code sf_layer_found=$([ -n "$layer" ] && echo 1 || echo 0) sf_layer_candidates=$(lines "$D/$PREFIX-sf-layer.txt")"
echo "sf_layer_is_surfaceview=$(echo "$layer" | grep -c 'SurfaceView\[')"
if [ -n "$layer" ]; then
  dumpsys SurfaceFlinger --latency "$layer" > "$D/$PREFIX-sf-latency.txt" 2>&1
  code=$?
  echo "sf_latency_exit=$code sf_latency_rows=$(lines "$D/$PREFIX-sf-latency.txt")"
fi
