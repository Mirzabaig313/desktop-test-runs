plugins {
    id("dev.framebind.app") apply false
}

// The framework's own build writes to these modules' build folders. This one keeps its output here.
for (name in listOf("host", "plugin-secure-store")) {
    project(":$name") {
        layout.buildDirectory.set(rootProject.layout.projectDirectory.dir("build/$name"))
    }
}
