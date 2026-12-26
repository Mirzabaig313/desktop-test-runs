# Runs after the steps, also after a step threw: stops the gallery and clears the lab property.
am force-stop "$GALLERY"
setprop "$LAB_PROPERTY" ''
echo "cleanup_done=1"
