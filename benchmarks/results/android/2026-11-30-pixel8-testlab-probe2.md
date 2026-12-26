# GPU energy on a Pixel through Firebase Test Lab: probe 2, Pixel 8, 2026-11-30

The second probe of what an instrumentation test may do on a Test Lab phone, after [probe 1](2026-11-30-pixel8-testlab-probe.md) found the power-stats HAL and `am start` refused to the test's shell. Device: `shiba` (Pixel 8), Android 16, SDK 36, a user build. Test Lab run, test time 46 s. Run by `scripts/lab-energy.sh --probe 2 --run`: `:lab-energy`'s debug app and androidTest, the instrumentation argument `probe=2`, and the gallery's release APK (`--additional-apks`). The probe's files were pulled from `/sdcard/Download/framebind-probe2/` and copied from the project's results bucket; the trace was read with a short script of protobuf field numbers (Perfetto's `TracePacket.power_rails` = 40; `PowerRails`: `rail_descriptor` = 1 with index 1, rail name 2, subsystem 3; `energy_data` = 2 with index 1, `timestamp_ms` 2, energy in µWs 3).

## Results

| Step | What the probe did | Result |
| --- | --- | --- |
| 1 | A 10-second Perfetto trace from the test's shell: data source `android.power`, `collect_power_rails: true`, `battery_poll_ms: 1000`, written to `/data/misc/perfetto-traces/` and copied out | **Works**: perfetto exit 0, a trace of 5,300 bytes holding 24 rails, each sampled 11 times over 9.6 s, among them the two GPU rails `S2S_VDD_G3D` and `S8S_VDD_G3D_L2` (subsystem `GPU`) |
| 2 | `dumpsys powerstats` (the system service, not the HAL) | **Works**, descriptors only: 67 power entities (`pd-g3d`, `GPU-DVFS` among them), the same 24 channels with their subsystems, and five energy consumers (`CPUCL0` to `CPUCL2`, `GPU`, `DISPLAY`); it prints no energy values |
| 3 | `setprop debug.framebind.renderer open=s6`, then `Context.startActivity` of the gallery from the test's own context (the gallery declared in `<queries>`) | **Works**: the system logs `BAL_ALLOW_PERMISSION`, the gallery is displayed in 206 ms and holds the focus, read both by `dumpsys window` and by the accessibility root |
| 4 | Five flings from `UiAutomation.injectInputEvent` (synchronous, touchscreen source) | **Accepted**: 50 of 50 events, the gallery still in focus. The gallery was on S6, which does not scroll, and logs no frame line in a release build without `debug.framebind.frame_stats`, so whether the flings moved anything is not read here |
| 5 | The probe's own empty activity in front, then `ActivityManager.killBackgroundProcesses`, then the gallery started again with the property cleared | **Does not end the gallery**: the same process id before and after, and the restarted gallery logs `vulkan=1.4` from that same process, so a new lab property is not read. A plain `UiAutomation.executeShellCommand("am force-stop dev.framebind.gallery")` (no `sh` around it) **works**: the system logs "Force stopping dev.framebind.gallery", and `pidof` then finds no process |
| 6 | The property cleared and read back | Empty |

The 10-second trace of step 1 ran before the gallery started, with Test Lab's own backdrop on the screen: the two GPU rails read 4.1 and 1.6 mW, the display rails 98.5 and 50.0 mW, the CPU rails 445.9 (little), 22.8 (little, M), 329.9 (mid) and 24.2 mW (big).

## What follows

1. The GPU energy A/B is possible on a Test Lab Pixel 8: a Perfetto trace of the power rails from the test's shell, about one sample a second per rail, the GPU, CPU, memory and display parts apart.
2. Each arm restarts the app with a plain `am force-stop`, sets the lab property, and starts the app with `Context.startActivity`; flings go through `injectInputEvent`. `killBackgroundProcesses` is not used.
3. Whether the injected flings scroll a list is read in the A/B itself (the frame lines or the scroll position), since probe 2 sent them to S6.
