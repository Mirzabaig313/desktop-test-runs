# Step 1: the list of services, and whether a power-stats service is in it.
file="$D/01-dumpsys-list.txt"
dumpsys -l > "$file" 2>&1
code=$?
stats "$file" "$code"
echo "powerstats_listed=$(matches 'power\.stats' "$file")"
