# Step 2: the whole power-stats dump, and whether the shell was refused.
file="$D/02-power-stats-dump.txt"
dumpsys "$POWER_STATS" > "$file" 2>&1
code=$?
stats "$file" "$code"
echo "meter_rows=$(matches 'mWs' "$file")"
echo "g3d_rows=$(matches 'G3D' "$file")"
echo "refused_words=$(matches 'denial|denied|not allowed|find service' "$file")"
