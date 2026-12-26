# Probe 2: the process ids of the gallery, written to $PIDS_FILE (set by the caller), and how
# many there are: 0 when its process is gone.
pidof "$GALLERY" > "$D/$PIDS_FILE" 2>&1
code=$?
n="$(wc -w < "$D/$PIDS_FILE" | tr -d ' ')"
echo "pidof_exit=$code gallery_pids=${n:-0}"
