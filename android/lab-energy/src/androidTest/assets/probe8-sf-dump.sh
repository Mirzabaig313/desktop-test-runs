# Probe 8, one arm, just after the window and probe7-sf-after.sh: the whole `dumpsys SurfaceFlinger`,
# kept in `arm-NN-sf-dump.txt` so the composition type of each layer (DEVICE or CLIENT in the HWC layer
# table) and the properties of the arm app's layer can be read afterwards. The caller sets PREFIX. The
# stdout line holds sizes and counts only.
dumpsys SurfaceFlinger > "$D/$PREFIX-sf-dump.txt" 2>&1
code=$?
echo "sf_dump_exit=$code sf_dump_bytes=$(bytes "$D/$PREFIX-sf-dump.txt") sf_dump_lines=$(lines "$D/$PREFIX-sf-dump.txt")"
echo "sf_dump_comp_type_headers=$(matches 'Comp Type' "$D/$PREFIX-sf-dump.txt")"
echo "sf_dump_device_rows=$(matches '[|] +DEVICE +[|]' "$D/$PREFIX-sf-dump.txt") sf_dump_client_rows=$(matches '[|] +CLIENT +[|]' "$D/$PREFIX-sf-dump.txt")"
