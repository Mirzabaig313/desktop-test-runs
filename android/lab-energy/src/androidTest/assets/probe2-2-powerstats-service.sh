# Probe 2, step 2: the framework's powerstats service (not the HAL): its output may hold
# energy meter readings or a refusal.
file="$D/02-dumpsys-powerstats.txt"
dumpsys powerstats > "$file" 2>&1
code=$?
stats "$file" "$code"
echo "g3d_rows=$(matches 'G3D' "$file")"
echo "gpu_rows=$(matches 'gpu' "$file")"
echo "refused_words=$(matches 'denial|denied|not allowed|find service|FAILED_TRANSACTION' "$file")"
