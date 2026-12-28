# Sets the lab property and reads it back. A value of 1 byte is an empty property.
getprop "$LAB_PROPERTY" > "$D/03a-property-before.txt" 2>&1
code=$?
echo "before_exit=$code before_bytes=$(bytes "$D/03a-property-before.txt")"

setprop "$LAB_PROPERTY" open=s6 > "$D/03b-property-set.txt" 2>&1
code=$?
echo "set_exit=$code set_output_bytes=$(bytes "$D/03b-property-set.txt")"

getprop "$LAB_PROPERTY" > "$D/03c-property-after-set.txt" 2>&1
echo "after_set_is_open_s6=$(grep -c -x 'open=s6' "$D/03c-property-after-set.txt" || true)"

setprop "$LAB_PROPERTY" '' > "$D/03d-property-clear.txt" 2>&1
code=$?
echo "clear_exit=$code clear_output_bytes=$(bytes "$D/03d-property-clear.txt")"

getprop "$LAB_PROPERTY" > "$D/03e-property-after-clear.txt" 2>&1
echo "after_clear_bytes=$(bytes "$D/03e-property-after-clear.txt")"
