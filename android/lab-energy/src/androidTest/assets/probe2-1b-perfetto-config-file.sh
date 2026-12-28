# The same config through a file, for `perfetto -c` without a shell.
rails_config > "$CONFIG_DIR/fb-rails.cfg" 2> "$D/01f-config-file-output.txt"
code=$?
echo "config_file_exit=$code config_file_bytes=$(bytes "$CONFIG_DIR/fb-rails.cfg")"
