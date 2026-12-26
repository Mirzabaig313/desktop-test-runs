# Step 4, second half: the gallery started plainly, its List page opened with Tab and Enter (as
# scripts/measure.sh does, no UI dump), five flings of the List between two snapshots. Input is
# sent only while the gallery is the focused window.
setprop "$LAB_PROPERTY" ''
am force-stop "$GALLERY"
start_gallery 04f-list-am-start.txt
sleep 3
note_focus 04g-list-focus.txt
if gallery_has_focus 04g-list-focus.txt; then
  input keyevent KEYCODE_TAB KEYCODE_ENTER
  echo "list_opened=1"
else
  echo "list_opened=0"
fi
sleep 1
snapshot 04h-list-before-flings.txt 1
if gallery_has_focus 04g-list-focus.txt; then
  i=0
  while [ "$i" -lt 5 ]; do
    fling
    sleep 3
    i=$((i + 1))
  done
  echo "flings_sent=5"
else
  echo "flings_sent=0"
fi
snapshot 04i-list-after-flings.txt 2
am force-stop "$GALLERY"
setprop "$LAB_PROPERTY" ''
