# The framework's powerstats service, not the HAL.
file="$D/02-dumpsys-powerstats.txt"
dumpsys powerstats > "$file" 2>&1
code=$?
stats "$file" "$code"
echo "g3d_rows=$(matches 'G3D' "$file")"
echo "gpu_rows=$(matches 'gpu' "$file")"
echo "refused_words=$(matches 'denial|denied|not allowed|find service|FAILED_TRANSACTION' "$file")"
