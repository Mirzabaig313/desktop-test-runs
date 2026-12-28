# The gallery's process ids, 0 when it is gone.
pidof "$GALLERY" > "$D/$PIDS_FILE" 2>&1
code=$?
n="$(wc -w < "$D/$PIDS_FILE" | tr -d ' ')"
echo "pidof_exit=$code gallery_pids=${n:-0}"
