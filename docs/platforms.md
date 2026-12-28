# What works where

What each system has in 0.1.0. What is planned: [`planned.md`](planned.md).

Touch or mouse, text input, clipboard, pictures and dark mode work on all five systems.

| System | Also has | Not there yet |
| --- | --- | --- |
| Android 11 or later | Hardware keyboard, screen reader | A mouse wheel does nothing |
| iPhone, iOS 16 or later | VoiceOver, sharing | The tool builds the `.ipa` without Xcode's archive step, so App Store Connect may refuse it |
| Mac, macOS 14 or later, Apple silicon | A native window and menu bar, VoiceOver | No command to notarise, and no Mac App Store builds |
| Windows 10 version 1809 or later | Pen and touchpad, screen readers through UI Automation | No HEIF or AVIF pictures. The Glass look is solid |
| Linux with Wayland | The desktop's settings | **No screen reader, no X11,** no HEIF or AVIF pictures |

What each system lets an app protect, such as blocking screenshots, is in [one table](security.md#what-each-system-has).

## Plugins

| Plugin | State |
| --- | --- |
| HTTPS | Every system |
| Connectivity, file picker | Every system |
| Notifications | Every system |
| Secure store, for small secrets | Every system. **On Linux and Windows it cannot keep other programs of the user out,** and a Mac app needs a provisioning profile |
| Live Updates | Not published with 0.1.0; the source is here |
