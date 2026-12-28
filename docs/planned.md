# What's planned

What Framebind lacks and what the project wants to add. There are no dates here, and the order can change. What works today is in the [README](../README.md#what-works-where).

If you need something from this list, or something that is not on it, open an issue and say what you would build with it. Many things do not have to wait for the framework: [a widget or a plugin of your own](guides/extending.md) uses the same public API as ours.

## Next

- **Linux:** screen readers, and X11 beside Wayland.
- **Pictures:** HEIC and HEIF on Linux and Windows. Android and Apple systems show them.
- **Apple systems, Linux and Windows:** measurements against native apps, as there are for Android.
- **The user's language** as a value for the app on every system. Today only Android reports it.

## Later

- **Text:** right-to-left and mixed text with a mirrored layout, centred and justified paragraphs, several styles in one text, text that can be selected.
- **Translation:** message catalogues, plurals, dates and numbers.
- **Widgets:** date and time pickers, popup menus, an overlay layer above the whole window.
- **Fonts:** a font of your own, as a choice. The system fonts stay the default.
- **Drawing:** arcs, paths, gradients and rotation on a canvas.
- **Native views** inside a screen, such as a map or a web page.
- **Navigation:** tabs with a stack each, deep links and named routes.
- **Plugins:** camera, image picker and permissions, biometric unlock, push notifications, a generator for the two halves of a plugin, a package list.
- **Autofill:** an app built with Framebind as an autofill service for other apps (Android).
- **Development:** a faster restart after a change, an inspector for the element tree, screenshot tests.

## Not planned

| What | Why |
| --- | --- |
| A web version | Framebind is for apps installed on a phone or a computer |
| Android before version 11, 32-bit Arm | The host builds on what Android 11 and 64-bit offer |
| An async runtime | Work runs on plain threads with bounded queues. An app can bring a runtime of its own |
| Plugins that register themselves | An app names each plugin and each permission, so nothing arrives unnoticed |
| JNI or `unsafe` in the Rust half of a plugin | The channel does that work once, in the framework |
