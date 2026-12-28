# Is there a power-stats service?
file="$D/01-dumpsys-list.txt"
dumpsys -l > "$file" 2>&1
code=$?
stats "$file" "$code"
echo "powerstats_listed=$(matches 'power\.stats' "$file")"
