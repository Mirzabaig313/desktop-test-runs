# Probe 2, step 1, second route: copies the trace the plain command wrote, then removes it and
# the config file.
trace="$TRACE_DIR/fb-rails-plain.perfetto-trace"
cp "$trace" "$D/01e-rails-plain.perfetto-trace" 2> "$D/01g-plain-cp-output.txt"
code=$?
echo "plain_cp_exit=$code plain_trace_bytes=$(bytes "$D/01e-rails-plain.perfetto-trace")"
rm -f "$trace" "$CONFIG_DIR/fb-rails.cfg"
