# Step 4, first half: the gallery on its S6 resting frame (property open=s6). Power-stats
# snapshots 5 s and 25 s after the start show whether the meters move over 20 s of rest; five
# flings of S6 (a static screen) and a third snapshot follow.
echo "screen_w=$W screen_h=$H"
setprop "$LAB_PROPERTY" open=s6
am force-stop "$GALLERY"
start_gallery 04a-s6-am-start.txt
sleep 5
note_focus 04b-s6-focus.txt
snapshot 04c-s6-rest-t05.txt 1
sleep 20
snapshot 04d-s6-rest-t25.txt 2
if gallery_has_focus 04b-s6-focus.txt; then
  i=0
  while [ "$i" -lt 5 ]; do
    fling
    sleep 1
    i=$((i + 1))
  done
  echo "flings_sent=5"
else
  echo "flings_sent=0"
fi
sleep 3
snapshot 04e-s6-after-flings.txt 3
am force-stop "$GALLERY"
setprop "$LAB_PROPERTY" ''
