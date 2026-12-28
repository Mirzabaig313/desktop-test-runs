# SurfaceFlinger's frame counts and latencies for the app's layer. A SurfaceView's buffer layer is
# preferred, since Flutter draws there.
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
