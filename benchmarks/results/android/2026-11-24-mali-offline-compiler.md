# Mali Offline Compiler: static counts of the fragment shaders (2026-11-24)

Arm's Mali Offline Compiler run on Framebind's five fragment shaders, and (2026-11-25) on the four fragment stages of stage 0b's position variants and on the fragment and vertex stages of stage 1's four clamped variants and its clamped line, for Mali-G78 and Mali-G720 (plan task 19, design §9.1). This is a static analysis of the compiled shaders. No phone was used.

## Result

The tool accepted the SPIR-V for Vulkan on every run. All ten runs exited with status 0 and wrote nothing to stderr. The tool reports `Stack use: false` for all ten shaders.

Cycles are per fragment, taken from the tool's "Total instruction cycles" row.

### Mali-G78

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Stack use |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad` | 0.81 | 0.81 | 0.56 | 0.38 | 1.00 | 2.62 | 0.00 | V | 31 (96%) | false |
| `shadow` | 1.75 | 1.75 | 0.88 | 1.12 | 1.00 | 1.75 | 0.00 | A, FMA, V | 30 (93%) | false |
| `line` | 0.72 | 0.72 | 0.38 | 0.50 | 1.00 | 1.62 | 0.00 | V | 20 (62%) | false |
| `glyph` | 0.34 | 0.25 | 0.34 | 0.12 | 1.00 | 1.25 | 0.25 | V | 19 (59%) | false |
| `color_glyph` | 0.34 | 0.34 | 0.34 | 0.12 | 1.00 | 0.88 | 0.25 | LS | 15 (46%) | false |

### Mali-G720

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Stack use |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad` | 0.38 | 0.20 | 0.31 | 0.12 | 1.00 | 0.66 | 0.00 | LS | 31 (96%) | false |
| `shadow` | 1.72 | 1.23 | 0.64 | 1.44 | 1.00 | 0.44 | 0.00 | A | 32 (100%) | false |
| `line` | 0.31 | 0.18 | 0.22 | 0.19 | 1.00 | 0.41 | 0.00 | LS | 20 (62%) | false |
| `glyph` | 0.20 | 0.06 | 0.20 | 0.00 | 1.00 | 0.31 | 0.12 | LS | 19 (59%) | false |
| `color_glyph` | 0.19 | 0.09 | 0.19 | 0.00 | 1.00 | 0.22 | 0.12 | LS | 15 (46%) | false |

A is arithmetic, FMA, CVT and SFU are its arithmetic sub-units, LS is load/store, V is varying and T is texture, as the tool labels them.

Notes:

- "Bound" is the tool's own column for the total row. A tie lists each unit that ties.
- Work registers show the tool's percentage of the register file at 100% occupancy.
- The shortest-path row is the same for all five shaders on each GPU: Mali-G78 `0.16 0.03 0.16 0.12 1.00 0.50 0.00` (LS bound); Mali-G720 `0.09 0.01 0.09 0.00 1.00 0.12 0.00` (LS bound).
- LS is 1.00 in every row of both GPUs, in the total row and in the shortest-path row. The reports give no reason for it, and this file gives none. On Mali-G720, LS is the bound of four shaders because it is the largest value in their total rows. The `shadow` arithmetic is larger.
- A is reported as its own value. It is not the largest of FMA, CVT and SFU in every row (Mali-G720 `shadow`: A 1.72, SFU 1.44).
- The Mali-G78 `shadow` report prints `N/A` for its longest-path row and gives no reason. In every other report the longest-path row equals the total row.

## Tool and inputs

| | |
| --- | --- |
| Tool | Mali Offline Compiler v2026.5.0 (Build 922df8), from `malioc --version` |
| Cores | `Mali-G78` (report: hardware r1p1, driver r51p0-00rel0) and `Mali-G720` (hardware r0p0, driver r56p1-00rel0). Both names are in `malioc --list`. The design names the Pixel 6's GPU as a G78 (§9.2). The Poco X8 Pro's GPU is not confirmed on the device (same section), so the G720 rows are for the core the tool names |
| Input | the `<stage>.frag.spv` file of each shader, written by `crates/framebind-render/build.rs` (naga, SPIR-V 1.3 for Vulkan 1.1, entry point `fs_main`) |
| Build set | `target/aarch64-linux-android/debug/build/framebind-render/2328cc398cdda5dc/out/`, the newest set (built 2026-11-24). All ten sets built on 2026-11-24 hold the same ten files, byte for byte (md5 checked). The build script's output directory is `build/framebind-render/<hash>/`, with no `-<hash>` suffix |
| Shaders | the five fragment stages in `build.rs`: `quad`, `shadow`, `line`, `glyph`, `color_glyph`. Each `.spv` holds a vertex and a fragment entry point; the runs take the fragment one (`--fragment`) |

## Commands

```
malioc --version
malioc --list
malioc --fragment --vulkan --spirv -c Mali-G78 -n fs_main -d --format text <stage>.frag.spv
malioc --fragment --vulkan --spirv -c Mali-G720 -n fs_main -d --format text <stage>.frag.spv
```

`<stage>` is each of the five names above, in the build set's `out/` folder. The full reports are not kept in the repository; the tables are copied from them.

## What these numbers are

These are static counts per fragment. The tool reads each compiled shader and counts the cycles one fragment takes on each unit. It does not see how many fragments the clip `discard` removes, blending, overdraw or how many pixels each shader covers, so these counts alone do not give a frame's GPU cost. All ten reports say `Modifies coverage: true`, `Uses late ZS update: true` and `Uses late ZS test: false`.

No shader declares a specialization constant (`override`), so each count is for the one compiled form.

## The four position variants (2026-11-25)

Task 15 added `quad_position`, `shadow_position`, `glyph_position` and `color_glyph_position` to `build.rs`'s list (the maintainer approved it on 2026-11-24). Each computes its coordinates from `@builtin(position)` and flat values instead of interpolating them (design §4 and §5, stage 0b). They were run the same way as the five above, with the same tool (Mali Offline Compiler v2026.5.0, Build 922df8), the same commands, and `<stage>.frag.spv` of the new names. All eight runs exited with status 0 and wrote nothing to stderr; `Stack use: false` in all eight.

The build set is `target/debug/build/framebind-render/a0da50cea6d8b675/out/` (the host build). The nine `.frag.spv` files of that set (the five stages and the four variants) are byte for byte equal (`cmp`) to those of the Android build set `target/aarch64-linux-android/android-dev/build/framebind-render/ffcc9adb79c987ea/out/`, which the debug APK build made the same day, so the inputs are the SPIR-V the app ships. To check that the tool and the inputs agree with the first run, `quad` was run again on both GPUs from the same set: the rows equal the first table (Mali-G78 `0.81 0.81 0.56 0.38 1.00 2.62 0.00`, Mali-G720 `0.38 0.20 0.31 0.12 1.00 0.66 0.00`).

### Mali-G78

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Stack use |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_position` | 0.88 | 0.88 | 0.56 | 0.38 | 1.00 | 2.62 | 0.00 | V | 27 (84%) | false |
| `shadow_position` | 1.81 | 1.81 | 0.88 | 1.12 | 1.00 | 1.75 | 0.00 | A, FMA | 29 (90%) | false |
| `glyph_position` | 0.44 | 0.44 | 0.34 | 0.38 | 1.00 | 2.00 | 0.25 | V | 24 (75%) | false |
| `color_glyph_position` | 0.53 | 0.53 | 0.34 | 0.38 | 1.00 | 1.62 | 0.25 | V | 21 (65%) | false |

### Mali-G720

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Stack use |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_position` | 0.39 | 0.22 | 0.31 | 0.12 | 1.00 | 0.66 | 0.00 | LS | 27 (84%) | false |
| `shadow_position` | 1.74 | 1.24 | 0.64 | 1.44 | 1.00 | 0.44 | 0.00 | A | 32 (100%) | false |
| `glyph_position` | 0.23 | 0.11 | 0.20 | 0.12 | 1.00 | 0.50 | 0.12 | LS | 24 (75%) | false |
| `color_glyph_position` | 0.25 | 0.13 | 0.20 | 0.12 | 1.00 | 0.41 | 0.12 | LS | 21 (65%) | false |

Against the variant's own base (the first tables), the total-row cycles change as follows:

| Shader | Mali-G78 | Mali-G720 |
| --- | --- | --- |
| `quad` | A and FMA 0.81 to 0.88; V unchanged at 2.62; work registers 31 to 27 | A 0.38 to 0.39, FMA 0.20 to 0.22; V unchanged at 0.66; work registers 31 to 27 |
| `shadow` | A and FMA 1.75 to 1.81; V unchanged at 1.75; work registers 30 to 29 | A 1.72 to 1.74, FMA 1.23 to 1.24; V 0.44 unchanged; work registers 32 unchanged |
| `glyph` | A and FMA 0.34 and 0.25 to 0.44 and 0.44; SFU 0.12 to 0.38; V 1.25 to 2.00; work registers 19 to 24 | A and FMA 0.20 and 0.06 to 0.23 and 0.11; SFU 0.00 to 0.12; V 0.31 to 0.50; work registers 19 to 24 |
| `color_glyph` | A and FMA 0.34 and 0.34 to 0.53 and 0.53; SFU 0.12 to 0.38; V 0.88 to 1.62; work registers 15 to 21 | A and FMA 0.19 and 0.09 to 0.25 and 0.13; SFU 0.00 to 0.12; V 0.22 to 0.41; work registers 15 to 21 |

The two glyph variants take two flat four-component values (the bounds and the source rectangle) where their bases take one interpolated two-component value, and the fragment stage does a division. On Mali-G78 their V (varying) count rises by 0.75 cycles and the bound stays V (glyph) or moves from LS to V (colour glyph); on Mali-G720 V rises by about 0.19 cycles and the bound stays LS. The quad and shadow variants change the arithmetic by 0.01 to 0.07 cycles and leave V as it is. These are static counts per fragment; they do not say what a frame costs, and the device readback and the timestamp numbers decide whether the variants are kept.

## The four clamped variants (2026-11-25)

Stage 1 task 4 added `quad_clamped`, `shadow_clamped`, `glyph_clamped` and `color_glyph_clamped` to `build.rs`'s list (the maintainer approved it on 2026-11-24). Each is its position variant with the clip applied in the vertex stage and no `outside_clip` in the fragment stage. They were run with the same tool (Mali Offline Compiler v2026.5.0, Build 922df8) and the same flags as above on the fragment stage, and with `--vertex -n vs_main` on the vertex stage (the position variants' vertex stages were run too, for the comparison). All 32 runs (four variants and their four twins, both stages, both cores) exited with status 0 and wrote nothing to stderr; `Stack use: false` in all 32.

The build set is `target/debug/build/framebind-render/bd31b996c248189f/out/` (the host build, built from the shaders as in the tree on 2026-11-25, with `snap_clip` in the shared `clamp.wgsl`). The eight clamped stages were first run with `snap_clip` written into each shader file; the rerun after it moved to `clamp.wgsl` (16 runs on the clamped stages, all exit 0, empty stderr) printed the same reports, apart from the tool's `OpVariable` ids in the vertex attribute list.

### Fragment stage, Mali-G78

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Modifies coverage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_clamped` | 0.81 | 0.81 | 0.41 | 0.38 | 1.00 | 2.12 | 0.00 | V | 22 (68%) | false |
| `shadow_clamped` | 1.75 | 1.75 | 0.72 | 1.12 | 1.00 | 1.25 | 0.00 | A, FMA | 28 (87%) | false |
| `glyph_clamped` | 0.38 | 0.38 | 0.19 | 0.38 | 1.00 | 1.50 | 0.25 | V | 20 (62%) | false |
| `color_glyph_clamped` | 0.47 | 0.47 | 0.19 | 0.38 | 1.00 | 1.12 | 0.25 | V | 17 (53%) | false |

### Fragment stage, Mali-G720

| Shader | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Modifies coverage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_clamped` | 0.33 | 0.20 | 0.22 | 0.12 | 1.00 | 0.53 | 0.00 | LS | 22 (68%) | false |
| `shadow_clamped` | 1.68 | 1.23 | 0.55 | 1.44 | 1.00 | 0.31 | 0.00 | A | 32 (100%) | false |
| `glyph_clamped` | 0.16 | 0.09 | 0.11 | 0.12 | 1.00 | 0.38 | 0.12 | LS | 20 (62%) | false |
| `color_glyph_clamped` | 0.19 | 0.12 | 0.11 | 0.12 | 1.00 | 0.28 | 0.12 | LS | 16 (50%) | false |

For all eight, `Uses late ZS test: false` and `Uses late ZS update: false`; their twins (the position variants) report `Modifies coverage: true` and `Uses late ZS update: true`, which is the `discard`. The shortest and longest path rows equal the total row for all eight except the Mali-G78 `shadow_clamped` longest path, which prints `N/A` as the first table's G78 `shadow` does.

Against the position twin, the total-row cycles of the fragment stage change as follows:

| Shader | Mali-G78 | Mali-G720 |
| --- | --- | --- |
| `quad` | A and FMA 0.88 to 0.81; CVT 0.56 to 0.41; V 2.62 to 2.12; work registers 27 to 22 | A 0.39 to 0.33, FMA 0.22 to 0.20, CVT 0.31 to 0.22; V 0.66 to 0.53; work registers 27 to 22 |
| `shadow` | A and FMA 1.81 to 1.75; CVT 0.88 to 0.72; V 1.75 to 1.25; work registers 29 to 28 | A 1.74 to 1.68, FMA 1.24 to 1.23, CVT 0.64 to 0.55; V 0.44 to 0.31; work registers 32 unchanged |
| `glyph` | A and FMA 0.44 to 0.38; CVT 0.34 to 0.19; V 2.00 to 1.50; work registers 24 to 20 | A 0.23 to 0.16, FMA 0.11 to 0.09, CVT 0.20 to 0.11; V 0.50 to 0.38; work registers 24 to 20 |
| `color_glyph` | A and FMA 0.53 to 0.47; CVT 0.34 to 0.19; V 1.62 to 1.12; work registers 21 to 17 | A 0.25 to 0.19, FMA 0.13 to 0.12, CVT 0.20 to 0.11; V 0.41 to 0.28; work registers 21 to 16 |

The clamped variants pass one flat four-component value (the clip) less to the fragment stage, and the V (varying) count falls in every row. No fragment count rises.

### Vertex stage, Mali-G78

The tool splits a Mali-G78 vertex shader into a position variant and a varying variant and gives no V column for either (columns A, FMA, CVT, SFU, LS, T). Total-row cycles:

| Shader | Position variant: A / FMA / CVT / SFU / LS, work registers | Varying variant: A / FMA / CVT / SFU / LS, work registers |
| --- | --- | --- |
| `quad_position` | 0.38 / 0.38 / 0.16 / 0.38 / 3.00, 11 (34%) | 0.12 / 0.12 / 0.00 / 0.00 / 13.00, 26 (81%) |
| `quad_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 11.00, 25 (78%) |
| `shadow_position` | 0.53 / 0.53 / 0.16 / 0.38 / 4.00, 12 (37%) | 0.12 / 0.12 / 0.09 / 0.00 / 10.00, 23 (71%) |
| `shadow_clamped` | 0.84 / 0.84 / 0.72 / 0.38 / 5.00, 18 (56%) | 0.12 / 0.12 / 0.09 / 0.00 / 8.00, 19 (59%) |
| `glyph_position` | 0.38 / 0.38 / 0.16 / 0.38 / 3.00, 11 (34%) | 0.12 / 0.12 / 0.00 / 0.00 / 9.00, 21 (65%) |
| `glyph_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 15 (46%) |
| `color_glyph_position` | 0.38 / 0.38 / 0.16 / 0.38 / 3.00, 11 (34%) | 0.12 / 0.12 / 0.00 / 0.00 / 9.00, 18 (56%) |
| `color_glyph_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 14 (43%) |

All sixteen rows are bound by LS (load/store).

### Vertex stage, Mali-G720

| Shader | A | FMA | CVT | SFU | LS | T | Bound | Work registers |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_position` | 0.28 | 0.12 | 0.27 | 0.06 | 16.00 | 0.00 | LS | 35 (54% at 50% occupancy) |
| `quad_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 15.00 | 0.00 | LS | 30 (93%) |
| `shadow_position` | 0.34 | 0.17 | 0.31 | 0.06 | 14.00 | 0.00 | LS | 27 (84%) |
| `shadow_clamped` | 0.59 | 0.31 | 0.55 | 0.06 | 13.00 | 0.00 | LS | 27 (84%) |
| `glyph_position` | 0.28 | 0.12 | 0.27 | 0.06 | 11.00 | 0.00 | LS | 26 (81%) |
| `glyph_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 10.00 | 0.00 | LS | 22 (68%) |
| `color_glyph_position` | 0.28 | 0.12 | 0.27 | 0.06 | 11.00 | 0.00 | LS | 22 (68%) |
| `color_glyph_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 10.00 | 0.00 | LS | 18 (56%) |

The clamped vertex stage does the snap and the clamp for each of the four corners of each instance, so its arithmetic rises (A 0.28 to 0.52 on a quad on Mali-G720) and its load/store falls by one to two cycles (the `clip` output is gone). The vertex stage runs four times for each instance and the fragment stage once for each covered pixel, so the saving of the fragment stage and the cost of the vertex stage have to be weighed on the device. These are static counts per invocation: they do not say what a frame costs, or how much a removed `discard` helps early depth and stencil tests and Forward Pixel Kill; only the timestamp and Streamline numbers decide that.

Commands (the same as above, with `-n vs_main` and `--vertex` for the vertex runs):

```
malioc --fragment --vulkan --spirv -c <core> -n fs_main -d --format text <stage>.frag.spv
malioc --vertex --vulkan --spirv -c <core> -n vs_main -d --format text <stage>.vert.spv
```

`<core>` is `Mali-G78` and `Mali-G720`; `<stage>` is each of the eight names above.

## The clamped line (2026-11-25)

Stage 1 task 5 added `line_clamped` to `build.rs`'s list (the maintainer approved it on 2026-11-24). It is `line.wgsl` with no `outside_clip` in the fragment stage and no `clip` output from the vertex stage; it draws only a line whose drawn extent lies inside its clip. It was run with the same tool (Mali Offline Compiler v2026.5.0, Build 922df8), the same flags and the same two stages as the four clamped variants above, with its twin `line`, on both cores. All 8 runs (two shaders, both stages, both cores) exited with status 0 and wrote nothing to stderr; `Stack use: false` in all of them.

The build set is `target/debug/build/framebind-render/2a52535664c91f1e/out/` (the host build of 2026-11-25). The Android build set (`target/aarch64-linux-android/debug/build/framebind-render/9b7dce53ccdd1204/out/`) holds the same `line_clamped.vert.spv` and `line_clamped.frag.spv` byte for byte (md5 checked).

### Fragment stage

| Shader | Core | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Modifies coverage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `line` | Mali-G78 | 0.72 | 0.72 | 0.38 | 0.50 | 1.00 | 1.62 | 0.00 | V | 20 (62%) | true |
| `line_clamped` | Mali-G78 | 0.66 | 0.66 | 0.22 | 0.50 | 1.00 | 1.12 | 0.00 | V | 15 (46%) | false |
| `line` | Mali-G720 | 0.31 | 0.18 | 0.22 | 0.19 | 1.00 | 0.41 | 0.00 | LS | 20 (62%) | true |
| `line_clamped` | Mali-G720 | 0.25 | 0.16 | 0.12 | 0.19 | 1.00 | 0.28 | 0.00 | LS | 15 (46%) | false |

For both `line_clamped` rows `Uses late ZS test: false` and `Uses late ZS update: false`; the twin reports `Uses late ZS update: true`, which is the `discard`. The shortest and longest path rows equal the total row for `line_clamped`; the twin's shortest path is the discarded path (Mali-G78 `0.16 0.03 0.16 0.12 1.00 0.50 0.00`, Mali-G720 `0.09 0.01 0.09 0.00 1.00 0.12 0.00`). No fragment count rises: A and FMA fall by 0.06 (G78) and 0.06 and 0.02 (G720), CVT by 0.16 and 0.10, V by 0.50 and 0.13, and the work registers fall from 20 to 15. The clamped line passes one flat four-component value (the clip) less to the fragment stage.

### Vertex stage

The tool splits a Mali-G78 vertex shader into a position variant and a varying variant (columns A, FMA, CVT, SFU, LS, T), and gives Mali-G720 one table. Total-row cycles:

| Shader | Mali-G78 position variant: A / FMA / CVT / SFU / LS, work registers | Mali-G78 varying variant: A / FMA / CVT / SFU / LS, work registers | Mali-G720: A / FMA / CVT / SFU / LS, work registers |
| --- | --- | --- | --- |
| `line` | 0.78 / 0.78 / 0.22 / 0.75 / 4.00, 13 (40%) | 0.00 / 0.00 / 0.00 / 0.00 / 9.00, 15 (46%) | 0.38 / 0.20 / 0.30 / 0.25 / 11.00, 24 (75%) |
| `line_clamped` | 0.78 / 0.78 / 0.22 / 0.75 / 4.00, 13 (40%) | 0.00 / 0.00 / 0.00 / 0.00 / 7.00, 12 (37%) | 0.38 / 0.20 / 0.30 / 0.25 / 9.00, 19 (59%) |

All six rows are bound by LS (load/store). The vertex arithmetic is the same (the clamped line has no snap or clamp, unlike the other four), and load/store falls by two cycles because the `clip` output is gone. These are static counts per invocation or per fragment; they do not say what a frame costs. The clamped line matters only for the lines that lie inside their clip, which the router (`src/lines.rs`) finds, and only the timestamp and Streamline numbers show what removing the `discard` is worth on a device.

Commands, in the build set's folder (`<core>` is `Mali-G78` and `Mali-G720`, `<stage>` is `line` and `line_clamped`):

```
malioc --fragment --vulkan --spirv -c <core> -n fs_main -d --format text <stage>.frag.spv
malioc --vertex --vulkan --spirv -c <core> -n vs_main -d --format text <stage>.vert.spv
```

## The flat opaque rectangle (2026-11-26)

Stage 2 task 6 added `opaque` to `build.rs`'s list (the maintainer approved it on 2026-11-25). It draws the interior of an opaque quad from an `OpaqueInstance`: the vertex stage places the rectangle in pixels and writes the depth of its paint-order number; the fragment stage returns the flat fill, with no clip test, no coverage maths, no `discard` and no depth write. It was run with the same tool (Mali Offline Compiler v2026.5.0, Build 922df8), the same flags and the same two stages as the clamped variants above, on both cores. All 4 runs (both stages, both cores) exited with status 0 and wrote nothing to stderr; `Stack use: false` in all of them.

The build set is `target/debug/build/framebind-render/918757b8ffaa8dc8/out/` (the host build of 2026-11-26). The `opaque.vert.spv` and `opaque.frag.spv` of the two Android build sets the NDK clippy runs made the same day (`target/aarch64-linux-android/debug/build/framebind-render/3cb42c99eeab8c83/out/` and `.../9b7dce53ccdd1204/out/`) are equal to these byte for byte (`cmp`), so the inputs are the SPIR-V the app ships.

### Fragment stage

| Shader | Core | A | FMA | CVT | SFU | LS | V | T | Bound | Work registers | Modifies coverage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `opaque` | Mali-G78 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.50 | 0.00 | V | 5 (15%) | false |
| `opaque` | Mali-G720 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.12 | 0.00 | V | 5 (15%) | false |

For both rows `Uses late ZS test: false`, `Uses late ZS update: false`, `Has side-effects: false` and `Reads color buffer: false`: the flat fragment stage changes no coverage and has no late depth and stencil update, so it keeps the early depth test. The shortest and longest path rows equal the total row. The report gives LS as 0.00, where every fragment row above has 1.00; this file gives no reason. Against the nearest fragment stage, `quad_clamped` (Mali-G78 A 0.81, LS 1.00, V 2.12, 22 work registers; Mali-G720 A 0.33, LS 1.00, V 0.53, 22 work registers), every count is lower. The fragment stage reads one flat four-component value (the fill).

### Vertex stage

The tool splits a Mali-G78 vertex shader into a position variant and a varying variant (columns A, FMA, CVT, SFU, LS, T) and gives Mali-G720 one table. Total-row cycles:

| Shader | Mali-G78 position variant: A / FMA / CVT / SFU / LS, work registers | Mali-G78 varying variant: A / FMA / CVT / SFU / LS, work registers | Mali-G720: A / FMA / CVT / SFU / LS, work registers |
| --- | --- | --- | --- |
| `opaque` | 0.56 / 0.56 / 0.34 / 0.38 / 4.00, 14 (43%) | 0.00 / 0.00 / 0.00 / 0.00 / 3.00, 9 (28%) | 0.39 / 0.14 / 0.38 / 0.06 / 7.00, 16 (50%) |

All three rows are bound by LS (load/store). The shortest and longest path rows equal the total row on Mali-G78; on Mali-G720 the shortest path row is `0.08 0.00 0.08 0.00 0.00 0.00` (bound by A and CVT) and the longest equals the total. Against `quad_clamped`'s vertex stage (Mali-G78 position variant 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 registers, varying variant LS 11.00; Mali-G720 A 0.52, LS 15.00, 30 registers) the `opaque` counts are lower, except Mali-G78's SFU and the position variant's LS, which are equal (0.38 and 4.00); the varying variant's LS is 3.00 against 11.00, and on Mali-G720 A is 0.39 against 0.52 and LS 7.00 against 15.00. The `opaque` vertex stage has no snap and no clamp, one flat output, and a `u16` rectangle in place of the quad's six `f32` inputs. These are static counts per invocation or per fragment; they do not say what a frame costs, and only the timestamp and Streamline numbers show what the flat pipeline and the early depth test are worth on a device.

Commands, in the build set's folder (`<core>` is `Mali-G78` and `Mali-G720`):

```
malioc --fragment --vulkan --spirv -c <core> -n fs_main -d --format text opaque.frag.spv
malioc --vertex --vulkan --spirv -c <core> -n vs_main -d --format text opaque.vert.spv
```

## The six depth-writing variants of pass B (2026-11-26)

Stage 2 task 7 added six shaders to `build.rs`'s list (the maintainer approved them on 2026-11-26): `quad_depth`, `shadow_depth`, `glyph_depth`, `color_glyph_depth`, `line_clamped_depth` and `line_depth`. Each is the clamped shader it is built on (the plain `line` for `line_depth`) with a vertex stage that also writes the depth of the primitive's paint-order number, `1 - 2n/65,535`, as the position's `z`: the quad, shadow, colour glyph and the two lines read `n` from one more vertex attribute (a `u32` at the instance's `sequence` offset, after the base's attributes), and the grey glyph reads `sequence_base` from the push constants. Their fragment stages are the bases' source text (a test compares it), but not the bases' words: naga writes the unused vertex function into the fragment module too, so every `*_depth.frag.spv` differs from its base's file. Each variant was run with the same tool (Mali Offline Compiler v2026.5.0, Build 922df8) and the flags of the runs above, on both stages, beside the base it is made from, in the same build set, on both cores. All 48 runs (twelve shaders, both stages, both cores) exited with status 0 and wrote nothing to stderr; `Stack use: false` in every report. For all twelve variant and base pairs, on both cores, the fragment reports are equal: the total, shortest and longest path rows, the work registers, `Modifies coverage` and the late ZS flags. The tables below are the vertex stages, which are what changed.

The build set is `target/debug/build/framebind-render/918757b8ffaa8dc8/out/` (the host build of 2026-11-26). The twelve `*_depth.vert.spv` and `*_depth.frag.spv` files of the Android build set the NDK clippy run made the same day (`target/aarch64-linux-android/debug/build/framebind-render/9b7dce53ccdd1204/out/`) are equal to these byte for byte (`cmp`), so the inputs are the SPIR-V the app ships. The base rows equal the clamped rows and `line` rows above, number for number.

### Vertex stage, Mali-G78

The tool splits a Mali-G78 vertex shader into a position variant and a varying variant (columns A, FMA, CVT, SFU, LS, T). Total-row cycles, each base followed by its variant:

| Shader | Position variant: A / FMA / CVT / SFU / LS, work registers | Varying variant: A / FMA / CVT / SFU / LS, work registers |
| --- | --- | --- |
| `quad_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 11.00, 25 (78%) |
| `quad_depth` | 0.88 / 0.88 / 0.78 / 0.38 / 5.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 11.00, 25 (78%) |
| `shadow_clamped` | 0.84 / 0.84 / 0.72 / 0.38 / 5.00, 18 (56%) | 0.12 / 0.12 / 0.09 / 0.00 / 8.00, 19 (59%) |
| `shadow_depth` | 1.03 / 1.03 / 0.78 / 0.38 / 6.00, 19 (59%) | 0.12 / 0.12 / 0.09 / 0.00 / 8.00, 19 (59%) |
| `glyph_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 15 (46%) |
| `glyph_depth` | 0.84 / 0.84 / 0.78 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 15 (46%) |
| `color_glyph_clamped` | 0.72 / 0.69 / 0.72 / 0.38 / 4.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 14 (43%) |
| `color_glyph_depth` | 0.88 / 0.88 / 0.78 / 0.38 / 5.00, 16 (50%) | 0.12 / 0.12 / 0.00 / 0.00 / 7.00, 14 (43%) |
| `line_clamped` | 0.78 / 0.78 / 0.22 / 0.75 / 4.00, 13 (40%) | 0.00 / 0.00 / 0.00 / 0.00 / 7.00, 12 (37%) |
| `line_clamped_depth` | 0.97 / 0.97 / 0.28 / 0.75 / 5.00, 15 (46%) | 0.00 / 0.00 / 0.00 / 0.00 / 7.00, 12 (37%) |
| `line` | 0.78 / 0.78 / 0.22 / 0.75 / 4.00, 13 (40%) | 0.00 / 0.00 / 0.00 / 0.00 / 9.00, 15 (46%) |
| `line_depth` | 0.97 / 0.97 / 0.28 / 0.75 / 5.00, 15 (46%) | 0.00 / 0.00 / 0.00 / 0.00 / 9.00, 15 (46%) |

Every row is bound by LS (load/store).

### Vertex stage, Mali-G720

| Shader | A | FMA | CVT | SFU | LS | T | Bound | Work registers |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `quad_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 15.00 | 0.00 | LS | 30 (93%) |
| `quad_depth` | 0.59 | 0.31 | 0.53 | 0.06 | 16.00 | 0.00 | LS | 30 (93%) |
| `shadow_clamped` | 0.59 | 0.31 | 0.55 | 0.06 | 13.00 | 0.00 | LS | 27 (84%) |
| `shadow_depth` | 0.66 | 0.36 | 0.58 | 0.06 | 14.00 | 0.00 | LS | 28 (87%) |
| `glyph_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 10.00 | 0.00 | LS | 22 (68%) |
| `glyph_depth` | 0.58 | 0.30 | 0.53 | 0.06 | 10.00 | 0.00 | LS | 22 (68%) |
| `color_glyph_clamped` | 0.52 | 0.27 | 0.50 | 0.06 | 10.00 | 0.00 | LS | 18 (56%) |
| `color_glyph_depth` | 0.59 | 0.31 | 0.53 | 0.06 | 11.00 | 0.00 | LS | 18 (56%) |
| `line_clamped` | 0.38 | 0.20 | 0.30 | 0.25 | 9.00 | 0.00 | LS | 19 (59%) |
| `line_clamped_depth` | 0.45 | 0.24 | 0.34 | 0.25 | 10.00 | 0.00 | LS | 18 (56%) |
| `line` | 0.38 | 0.20 | 0.30 | 0.25 | 11.00 | 0.00 | LS | 24 (75%) |
| `line_depth` | 0.45 | 0.24 | 0.34 | 0.25 | 12.00 | 0.00 | LS | 22 (68%) |

Against its base, a variant's arithmetic rises and its load/store rises by one cycle where it reads the new `u32` attribute; the grey glyph reads the push constant, and its load/store is the base's on both cores. On Mali-G78 the rise is in the position variant only: A by 0.12 to 0.19, FMA by 0.15 to 0.19, CVT by 0.06 in all six rows, and LS by one for the five that read an attribute. The varying variant is unchanged in every row. On Mali-G720 A rises by 0.06 to 0.07, FMA by 0.03 to 0.05 and CVT by 0.03 to 0.04, with LS one more for the five that read an attribute. The work registers rise by 1 for the shadow on both cores (18 to 19 and 27 to 28) and by 2 for the two lines on Mali-G78 (13 to 15); on Mali-G720 they fall for the two lines (19 to 18 and 24 to 22), which is the tool's allocation, and they are unchanged for the other three. The vertex stage runs four times for each instance, so these are the per-instance cost that pass B adds to put a primitive's depth in the test; whether it is worth it is for the device's timestamps and Streamline to say.

Commands, in the build set's folder (`<core>` is `Mali-G78` and `Mali-G720`; `<stage>` is each of the twelve names above):

```
malioc --vertex --vulkan --spirv -c <core> -n vs_main -d --format text <stage>.vert.spv
```
