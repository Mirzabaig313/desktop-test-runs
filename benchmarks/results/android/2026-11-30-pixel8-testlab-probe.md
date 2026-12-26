# GPU energy on a Pixel through Firebase Test Lab: probe 1, Pixel 8, 2026-11-30

A first probe of what an instrumentation test may do on a Test Lab phone, before the GPU energy A/B is built (the maintainer approved Test Lab and the `:lab-energy` module on 2026-11-30). Device: `shiba` (Pixel 8), Android 16 (`google/shiba/shiba:16/BP4A.260205.001/14624666:user/release-keys`, a user build). Test Lab run, test time 35 s. APKs: `:lab-energy`'s debug app and androidTest (a plain `android.app.Instrumentation` runner), and the gallery's release APK (`--additional-apks`). The files the probe wrote were pulled with `--directories-to-pull /sdcard/Download` and copied from the project's results bucket.

## Results

| Step | What the probe did | Result |
| --- | --- | --- |
| Runner | Six steps reported as test cases in `am instrument -r` form | **Accepted**: "6 test cases passed" |
| 1 | `dumpsys -l` | `android.hardware.power.stats.IPowerStats/default` and `powerstats` are listed |
| 2 | `dumpsys android.hardware.power.stats.IPowerStats/default` | **Refused**: "FAILED_TRANSACTION"; the log shows SELinux denying it: `avc: denied { call } … scontext=u:r:shell:s0 tcontext=u:r:hal_power_stats_default:s0 tclass=binder` |
| 3 | `getprop`, `setprop debug.framebind.renderer open=s6`, `getprop`, clear, `getprop` | **Works**: empty, then `open=s6`, then empty |
| 4 | `am start -W -n dev.framebind.gallery/.MainActivity`, then the focus, power snapshots and flings | **Refused**: "cmd: Failure calling service activity: Failed transaction"; the focus stayed on Test Lab's own backdrop activity. The log notes "Thread Pool max thread count is 0" for the processes the test started: a process started from the test's shell cannot receive binder callbacks, which `cmd` needs. `input swipe` uses the same path. |
| 5 | Device facts | Pixel 8, Android 16, SDK 36, user build |

## What follows

1. On a user-build Pixel the shell may not call the power-stats HAL, so `dumpsys` of the rails is out. The route that works on user builds is a Perfetto trace with the `android.power` data source and `collect_power_rails: true` (the trace service, not the shell, reads the rails; Android Studio's Power Profiler works this way). Shell may start Perfetto traces (it did on the Poco on 2026-11-30).
2. Starting the gallery, sending input and restarting it between arms go through the test's own APIs: `Context.startActivity` with the gallery declared in `<queries>`, `UiAutomation.injectInputEvent` for the flings, and the test's own activity in front with `ActivityManager.killBackgroundProcesses` to end the gallery's process between arms (the lab property is read when the gallery's process starts).
3. `setprop` of `debug.framebind.renderer` works from the test, so each arm can set the renderer setting.

Probe 2 checks these routes before the A/B is built.
