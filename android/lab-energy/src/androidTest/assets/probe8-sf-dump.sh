# The whole SurfaceFlinger dump, for each layer's composition type (DEVICE or CLIENT).
dumpsys SurfaceFlinger > "$D/$PREFIX-sf-dump.txt" 2>&1
code=$?
echo "sf_dump_exit=$code sf_dump_bytes=$(bytes "$D/$PREFIX-sf-dump.txt") sf_dump_lines=$(lines "$D/$PREFIX-sf-dump.txt")"
echo "sf_dump_comp_type_headers=$(matches 'Comp Type' "$D/$PREFIX-sf-dump.txt")"
echo "sf_dump_device_rows=$(matches '[|] +DEVICE +[|]' "$D/$PREFIX-sf-dump.txt") sf_dump_client_rows=$(matches '[|] +CLIENT +[|]' "$D/$PREFIX-sf-dump.txt")"
