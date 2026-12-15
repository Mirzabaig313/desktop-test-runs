//! Fixture source: limits as the real crates write them. Not compiled.

const MAX_LAYOUT_ROUNDS: usize = 3;
const MIN_SCALE: f32 = 0.25;
const MAX_SCALE: f32 = 16.0;
const SPARE_FLOOR: usize = 1024;
const SPARE_SLACK: usize = 4;
pub const MAX_DP: f32 = 8_388_608.0;
pub const MAX_ELEMENTS: usize = 8_388_608;
pub const MAX_DEPTH: usize = 256;
const LONG_PRESS_MS: f32 = 500.0; // a float in ms
const MAX_STEP_NS: i64 = 64_000_000;
const TIME_JUMP_NS: i64 = 10_000_000_000;
const MAX_IDLE_NS: i64 = 86_400_000_000_000;
const SENSITIVE_CLIP_MS: f32 = 60_000.0;
const KEEP_STAGING_BYTES: u64 = 64 << 10;
const RING_BYTES: u64 = 4 << 20;
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_STALE_REDRAWS: u32 = 6;
const MAX_HOST_FLINGS: usize = 8;
const SAMPLE_FLOATS: usize = 4;
const MAX_SAMPLE_FLOATS: usize = SAMPLE_FLOATS * MAX_HOST_FLINGS;
const _: () = assert!(MAX_HOST_FLINGS == 1 << 3);
const GREY_ATLAS_INITIAL_PX: u32 = 1024;
const MAX_GREY_ATLAS_PX: u32 = 2048;
pub const MAX_PENDING_CALLS: usize =
    4096;
pub const MAX_COMMENTED: usize = 2 * // a comment; with a semicolon
    8;
