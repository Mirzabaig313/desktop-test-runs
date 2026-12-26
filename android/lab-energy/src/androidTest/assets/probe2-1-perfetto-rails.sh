# Probe 2, step 1: a 10 s Perfetto trace of the power rails, started from the test's shell with
# the text config on perfetto's stdin. perfetto's own output and exit status go to a file, the
# trace is copied next to it, and the trace file is removed from the trace folder.
trace="$TRACE_DIR/fb-rails.perfetto-trace"
rm -f "$trace" "$D/01b-rails.perfetto-trace"
rails_config | perfetto --txt -c - -o "$trace" > "$D/01a-perfetto-output.txt" 2>&1
code=$?
echo "perfetto_exit=$code output_bytes=$(bytes "$D/01a-perfetto-output.txt")"
cp "$trace" "$D/01b-rails.perfetto-trace" 2> "$D/01c-cp-output.txt"
code=$?
echo "cp_exit=$code"
echo "trace_copied_bytes=$(bytes "$D/01b-rails.perfetto-trace")"
# A hint only: the rail names are plain text in the trace. The pulled file is the evidence.
n="$(grep -c -a 'G3D' "$D/01b-rails.perfetto-trace" 2>/dev/null)"
code=$?
echo "trace_grep_exit=$code g3d_lines=${n:-0}"
rm -f "$trace"
