# Probe 2, step 1, second route: the same config written to a file, for `perfetto -c <file>`
# run without a shell and without stdin.
rails_config > "$CONFIG_DIR/fb-rails.cfg" 2> "$D/01f-config-file-output.txt"
code=$?
echo "config_file_exit=$code config_file_bytes=$(bytes "$CONFIG_DIR/fb-rails.cfg")"
