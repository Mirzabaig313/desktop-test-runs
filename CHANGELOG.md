# Changelog

All parts of Framebind share one version number. Before 1.0 a minor version (0.1 to 0.2) may break apps: each break stands here with the way to move. A patch version (0.1.0 to 0.1.1) breaks no app.

## 0.1.0 (not released yet)

The first public version, for Android 11, iOS 16, macOS 14, Linux with Wayland and Windows 10 version 1809, each or later. What works on each system: [what works where](docs/platforms.md).

- **The framework:** signals and views that are built once, flexbox layout, widgets in two looks, lists of any length, navigation, text input, animation, a canvas, pictures, keyboard and screen reader support (no screen reader on Linux).
- **Its own renderer** on Vulkan, Metal and Direct3D 11. An app at rest draws nothing.
- **Protection for secrets:** masked fields, wiped memory, a clipboard that is cleared, and what each system offers against screenshots ([security](docs/security.md)).
- **Plugins** for HTTPS, connectivity, picking a file, notifications and a store for small secrets, and settings in a plain file.
- **The `framebind` tool:** creates, checks, builds and runs an app.
- **A test harness** that needs no device.
