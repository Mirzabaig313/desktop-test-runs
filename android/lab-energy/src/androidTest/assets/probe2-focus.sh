# Probe 2: records the focused window in $FOCUS_FILE (set by the caller) and prints whether it is
# the gallery's or the lab app's.
note_focus "$FOCUS_FILE"
echo "lab_focused=$(matches 'dev\.framebind\.lab\.energy' "$D/$FOCUS_FILE")"
