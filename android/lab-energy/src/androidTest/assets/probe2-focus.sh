# Is the focused window the gallery's or the lab app's?
note_focus "$FOCUS_FILE"
echo "lab_focused=$(matches 'dev\.framebind\.lab\.energy' "$D/$FOCUS_FILE")"
