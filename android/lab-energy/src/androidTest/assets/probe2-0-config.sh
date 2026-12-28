# The config asks for the `android.power` rail measurements, for $RAILS_DURATION_MS.
TRACE_DIR="${FRAMEBIND_TRACE_DIR:-/data/misc/perfetto-traces}"
CONFIG_DIR="${FRAMEBIND_CONFIG_DIR:-/data/local/tmp}"

rails_config() {
  cat <<CONFIG
buffers {
  size_kb: 4096
  fill_policy: DISCARD
}
data_sources {
  config {
    name: "android.power"
    android_power_config {
      battery_poll_ms: 1000
      collect_power_rails: true
    }
  }
}
duration_ms: ${RAILS_DURATION_MS:-10000}
CONFIG
}
