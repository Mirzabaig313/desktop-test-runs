# Framebind on GrapheneOS

**Not tested on GrapheneOS.** Testing on a GrapheneOS phone is decided for after the first public release (the maintainer, 2026-11-19).

For app developers who build on Framebind, and for the people who use their apps on GrapheneOS. Written on 2026-11-19 from desk research and the framework's code. No Framebind app has run on a GrapheneOS phone. Every statement below about how an app behaves there is an expectation from the code and GrapheneOS's own documentation, not a result; the device tests are listed at the end.

## What the framework needs from the phone

- No Google Play services. The gallery requests five permissions, listed in `android/gallery/framebind-app.properties`: two for notifications (`POST_NOTIFICATIONS` and `POST_PROMOTED_NOTIFICATIONS`), `HIDE_OVERLAY_WINDOWS`, `ACCESS_NETWORK_STATE` for the connectivity plugin, and `INTERNET` for the HTTPS plugin's card, whose request a normal build refuses before any connection. GrapheneOS restricts `INTERNET`: its per-app Network permission toggle can revoke the app's network access. The gallery needs the network only for that card in a measure build.
- Its code is its own native library, loaded from the APK by `System.loadLibrary`, and the system's Vulkan driver, loaded from `/vendor`. Shaders are compiled to SPIR-V when the framework is built; nothing is compiled or written as code at run time, and no pipeline cache is stored.
- Fonts are mapped read-only from the system's font folders. The fallback list names AOSP fonts (Roboto, Noto Sans), which GrapheneOS ships.
- The native library's `LOAD` segments are 16 KB aligned (checked on the debug library of 2026-11-18). GrapheneOS phones run 4 KB pages; a 16 KB-aligned library loads there too.

## Settings a user can keep strict

Each of these is expected to leave a Framebind app working. None is tested on a device.

| GrapheneOS setting | Expected effect on a Framebind app |
| --- | --- |
| hardened_malloc (the default) | The app runs on it. Freed small heap blocks are zeroed by the allocator. A memory bug that the stock allocator tolerates ends the app at once instead. |
| Exploit protection compatibility mode | Keep it **off** for an app that holds secrets. It switches the app to the stock allocator (Scudo), which does not zero freed memory, a 39-bit address space, and no memory tagging unless the app opted in. If an app crashes without it, report the crash rather than turning it on. |
| Memory tagging (MTE, Pixel 8 and later) | A release build must choose a value of `android:memtagMode`, or it fails ([security](../security.md#memory-tagging)). The gallery uses `async` in release and `sync` in debug. It has not run on a phone with tagging on. A user may turn tagging on for the app. |
| Block native code debugging | The framework uses no `ptrace`; the app runs as before. |
| Block dynamic code loading, from memory and from storage | The framework loads no code from app storage and makes no executable memory of its own; the app is expected to run with both blocked. What the Vulkan driver does inside the process is not confirmed. |
| Network permission revoked | The network looks down to the app. The framework itself does no networking; an app built on it shows its own offline state. |
| Sensors permission off, Storage Scopes, Contact Scopes | The framework uses none of them. |

## What GrapheneOS adds to the app's own protections

The framework wipes secret text and its pixels when they are dropped or evicted (`AGENTS.md` rules 7 and 8). It also wipes laid-out text, the GPU's staging bytes and the instance ring when the app goes to the background or asks for it at a lock, and keeps the pages of secret buffers out of swap ([security](../security.md)). GrapheneOS adds protections outside the app:

- **USB-C port control** ("charging only when locked" by default) blocks new USB data connections after the phone locks, the main path for reading memory from a locked phone.
- **Auto-reboot** (after 18 hours locked by default) clears every process's memory and returns the phone's data to rest.
- **A duress PIN or password** wipes the device at once.
- **User profiles and Private Space**: ending the session stops the apps in it.

These complement the app's wipes; they do not replace them, and on other Android phones none of them applies.

## What differs from stock Android

- **Cold start is slower**, by about 200 ms on flagship phones, because each app starts from a fresh `exec` (secure app spawning). Native apps pay the same cost.
- **Numbers do not carry over.** The frame and memory budgets in `AGENTS.md` and the results in `benchmarks/results/android/` were measured on stock Android. A GrapheneOS run is recorded as its own baseline and never compared with a stock one.
- **The clipboard.** With Secure Paste on, an app reads only the clips it set itself. How that changes the clearing of a copied secret is not tested.
- **No component may run before first unlock.** The framework marks no component `directBootAware`, so after an auto-reboot the app does not start until the user unlocks.

## Distribution

GrapheneOS users often install from Accrescent or a release page. Accrescent takes developer-signed split APKs and refuses debuggable builds. Today the gallery's release build is signed with the debug key. An app you give to users needs a release key of its own; the project publishes no gallery APK, certificate hash or split APKs.

## Not tested

Nothing above is proven on a device. The research report's section D lists the 18 device tests; they need a Pixel 8 or 9 (Mali GPU, memory tagging) and a Pixel 10 (PowerVR GPU). These tests have not been run; they are planned for after the first public release. The largest open risk is the GPU driver: it runs inside the app's process under hardened_malloc, the 48-bit address space and memory tagging, and how the Mali and PowerVR Vulkan drivers behave there is not confirmed.
