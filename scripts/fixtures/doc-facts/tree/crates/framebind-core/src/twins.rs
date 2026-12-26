#[cfg(target_os = "android")]
const MAX_TWIN: usize = 4;
#[cfg(not(target_os = "android"))]
const MAX_TWIN: usize = 8;

const MAX_SAME_TWIN: usize = 3;
#[cfg(test)]
const MAX_SAME_TWIN: usize = 3;

const MAX_HALF: f32 = 1 as f32 / 2 as f32;
const MAX_QUARTER: f64 = 2 as f64 / 8 as f64;
const MAX_OCTAL_LOOKING: usize = 010;
const MAX_EXACT: u64 = 9_007_199_254_740_993;
const MAX_OVERFLOW: i64 = (1 << 62) * 4;

const MAX_PREFIXED_BYTES: usize = 100;
const MAX_PREFIXED: usize = 7;

type Seconds = f32;
const MAX_ALIASED: Seconds = 1 as f32 / 2 as f32;
const FLOAT_ONE: f32 = 1.0;
const FLOAT_TWO: f32 = 2.0;
const MAX_FLOAT_RATIO: f32 = FLOAT_ONE / FLOAT_TWO;
const MAX_EQ_NEXT_LINE: usize
    = 12;
const MAX_THREE_LINES: usize = 2 *
    3 *
    4;

const GLOB: &str = "src/*.rs";
const MAX_AFTER_STRING: usize = 31;
const SLASHES: &str = "a \" // not a comment /* nor this";
const MAX_AFTER_ESCAPED_QUOTE: usize = 32;
const MAX_HEX_FULL: u64 = 0xFFFF_FFFF_FFFF_FFFF;
const MAX_HEX_TOP_BIT: u64 = 0x8000_0000_0000_0000;
const MAX_HEX_SEVENTEEN: u64 = 0x1_0000_0000_0000_0000;
const MAX_HEX_I64: u64 = 0x7FFF_FFFF_FFFF_FFFF;
const MAX_HEX_32: u32 = 0xFFFF_FFFF;
const ESCAPED_BLOCK: &str = "\"/*";
const MAX_AFTER_ESCAPED_BLOCK: usize = 33;
const LIFETIME_STR: &'static str = "x"; // const MAX_LIFETIME_COMMENT: usize = 9;
const MAX_LIFETIME_COMMENT: usize = 4;
const AFTER_STRING_COMMENT: &str = "x"; // const MAX_STRING_END_COMMENT: usize = 9;
const MAX_STRING_END_COMMENT: usize = 5;
const MAX_HEX_PADDED: u64 = 0x0_0000_0000_0000_0001;
