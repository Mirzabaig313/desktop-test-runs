plugins {
    // The framework's plugin (build-logic) brings AGP 9.5.1 for every module of this root, so
    // `:gallery`, `:host` and `:plugin-demo` apply their Android plugins with no version.
    id("dev.framebind.app") apply false
}
