# Runs after the steps, also when one threw.
am force-stop "$GALLERY"
setprop "$LAB_PROPERTY" ''
echo "cleanup_done=1"
