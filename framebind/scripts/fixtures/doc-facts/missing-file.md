# Architecture (fixture)

## 13. Other section

| Name | Value | File |
| --- | --- | --- |
| `NOT_A_LIMIT` | 99 | `nowhere.rs` |

## 14. Limits and invariants

A sentence before the tables.

| Enum | Crate | File |
| --- | --- | --- |
| `Nothing` | `x` | `y.rs` |

| Name | Value | File | When exceeded |
| --- | --- | --- | --- |
| `MAX_LAYOUT_ROUNDS` | 3 | `framebind-core/src/gone.rs` | painted from the last layout |
| `MIN_SCALE`..`MAX_SCALE` | 0.25..16 | `framebind-core/src/app.rs` | clamped |
| `SPARE_FLOOR`, `SPARE_SLACK` | 1,024, ×4 | `framebind-core/src/app.rs` | dropped |
| `MAX_DP` | 8,388,608 dp | `framebind-core/src/app.rs` | capped |
| `MAX_DEPTH` | 256 levels | `framebind-core/src/app.rs` | zero-sized |
| `MAX_PENDING_CALLS` | 4,096 calls sent and not answered, per bridge | same | `Busy` |
| `MAX_DEPTH` | 64 | `framebind-text/src/colr/` | fallback |
| `MAX_STALE_REDRAWS` | 6 × 16 ms | `framebind-core/src/app.rs` | stop |
| `MAX_SAMPLE_FLOATS` | 32 floats (8 reports of 4) | `framebind-core/src/app.rs` | not read |
| Grey atlas, `GREY_ATLAS_INITIAL_PX` → `MAX_GREY_ATLAS_PX` | 1,024 → 2,048 px | `framebind-core/src/app.rs` | evict |
| `MAX_JNI_UNITS` | 512 Ki UTF-16 units; the twin of Kotlin | `framebind-android/src/ime.rs` | rejected |
| `MAX_PASTE_UNITS` | 512 Ki UTF-16 units | `Clipboard.kt` | refused |

### Public enums

| Enum | Crate | File | `#[non_exhaustive]` |
| --- | --- | --- | --- |
| `Easing` | `framebind-core` | `animation.rs` | yes |

## 15. Where to change what

| Name | Value | File |
| --- | --- | --- |
| `AFTER_THE_SECTION` | 1 | `nowhere.rs` |
