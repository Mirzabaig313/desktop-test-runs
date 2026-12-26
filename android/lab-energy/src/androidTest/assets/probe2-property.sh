# Probe 2: sets the lab property to $VALUE (empty clears it) and reads it back. The caller sets
# VALUE, SET_FILE and READ_FILE (names of files in the output folder).
setprop "$LAB_PROPERTY" "$VALUE" > "$D/$SET_FILE" 2>&1
code=$?
getprop "$LAB_PROPERTY" > "$D/$READ_FILE" 2>&1
echo "property_set_exit=$code property_read_bytes=$(bytes "$D/$READ_FILE")"
echo "property_is_open_s6=$(grep -c -x 'open=s6' "$D/$READ_FILE" || true)"
