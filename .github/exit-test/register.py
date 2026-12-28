"""Registers the published plugins in the app, as the README of each plugin says to do by hand.

    register.py android <app>
    register.py desktop|apple <app> <file with the .platform_half(..) lines `framebind add` printed>
"""

import os
import sys

VERSION = "0.1.0"
NETWORK_CONFIG = """<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
    <base-config cleartextTrafficPermitted="false">
        <trust-anchors>
            <certificates src="system"/>
        </trust-anchors>
    </base-config>
</network-security-config>
"""
PROPERTIES = """
plugin.framebind-plugin-connectivity.module = dev.framebind:plugin-connectivity
plugin.framebind-plugin-connectivity.class = dev.framebind.plugin.connectivity.ConnectivityPlugin
permission.android.permission.ACCESS_NETWORK_STATE = true
plugin.framebind-plugin-file-picker.module = dev.framebind:plugin-file-picker
plugin.framebind-plugin-file-picker.class = dev.framebind.plugin.filepicker.FilePickerPlugin
plugin.framebind-plugin-https.module = dev.framebind:plugin-https
plugin.framebind-plugin-https.class = dev.framebind.plugin.https.HttpsPlugin
permission.android.permission.INTERNET = true
plugin.framebind-plugin-notifications.module = dev.framebind:plugin-notifications
plugin.framebind-plugin-notifications.class = dev.framebind.plugin.notifications.NotificationsPlugin
permission.android.permission.POST_NOTIFICATIONS = true
plugin.framebind-plugin-secure-store.module = dev.framebind:plugin-secure-store
plugin.framebind-plugin-secure-store.class = dev.framebind.plugin.securestore.SecureStorePlugin
"""
# The crates of the halves, for each of which `framebind add` prints one line, in app.sh's order.
PRINTED = {
    "apple": ("connectivity", "file_picker", "https", "notifications", "secure_store"),
    "desktop": ("connectivity", "file_picker", "https", "notifications", "secure_store"),
}
HOSTS_KEY = "dev.framebind.plugin.https.ALLOWED_HOSTS"


def change(path, old, new):
    with open(path, encoding="utf-8", newline="") as file:
        text = file.read()
    if text.count(old) != 1:
        sys.exit(f"error: {path}: {text.count(old)} times, expected once: {old}")
    with open(path, "w", encoding="utf-8", newline="") as file:
        file.write(text.replace(old, new))


def android(app):
    module = os.path.join(app, "android", "app")
    main = os.path.join(module, "src", "main")
    host = f'    implementation("dev.framebind:host:{VERSION}")\n'
    plugins = "".join(
        f'    implementation("dev.framebind:plugin-{name}:{VERSION}")\n'
        for name in ("connectivity", "file-picker", "https", "notifications", "secure-store")
    )
    change(os.path.join(module, "build.gradle.kts"), host, host + plugins)
    with open(os.path.join(app, "framebind-app.properties"), "a", encoding="utf-8", newline="") as file:
        file.write(PROPERTIES)
    os.makedirs(os.path.join(main, "res", "xml"), exist_ok=True)
    config = os.path.join(main, "res", "xml", "network_security_config.xml")
    with open(config, "x", encoding="utf-8", newline="") as file:
        file.write(NETWORK_CONFIG)
    change(
        os.path.join(main, "AndroidManifest.xml"),
        '        android:label="@string/app_name"\n',
        '        android:label="@string/app_name"\n'
        '        android:networkSecurityConfig="@xml/network_security_config"\n',
    )
    activities = [
        os.path.join(folder, "MainActivity.kt")
        for folder, _, files in os.walk(os.path.join(main, "java"))
        if "MainActivity.kt" in files
    ]
    if len(activities) != 1:
        sys.exit(f"error: {len(activities)} files named MainActivity.kt")
    change(
        activities[0],
        "import dev.framebind.host.HostActivity\n",
        "import dev.framebind.host.HostActivity\n"
        "import dev.framebind.plugin.connectivity.ConnectivityPlugin\n"
        "import dev.framebind.plugin.filepicker.FilePickerPlugin\n"
        "import dev.framebind.plugin.https.HttpsPlugin\n"
        "import dev.framebind.plugin.notifications.NotificationsPlugin\n"
        "import dev.framebind.plugin.securestore.SecureStorePlugin\n",
    )
    change(
        activities[0],
        "override val plugins = framebindPlugins()\n",
        "override val plugins = framebindPlugins() +\n"
        "        listOf(ConnectivityPlugin(), FilePickerPlugin(), "
        'HttpsPlugin(setOf("api.example.com")),\n'
        "            NotificationsPlugin(), SecureStorePlugin())\n",
    )


def settings(app):
    """The app opens its settings, so that `framebind-settings` is in the program and not only beside it."""
    change(
        os.path.join(app, "crates", os.path.basename(app), "src", "lib.rs"),
        "    let count = signal(0_u32);\n",
        '    let _ = framebind_settings::Settings::open("app");\n    let count = signal(0_u32);\n',
    )


def rust(platform, app, lines):
    with open(lines, encoding="utf-8") as file:
        halves = [line.strip() for line in file if line.strip()]
    crates = [f"framebind_plugin_{plugin}_{platform}::" for plugin in PRINTED[platform]]
    if len(halves) != len(crates) or not all(crate in half for crate, half in zip(crates, halves)):
        sys.exit(f"error: framebind add printed these .platform_half lines, expected {PRINTED[platform]}: {halves}")
    name = os.path.basename(app)
    if platform == "desktop":
        # The id in the printed line of the secure store stands for the app's own.
        with open(os.path.join(app, "framebind-desktop.properties"), encoding="utf-8") as file:
            if "desktop.id = com.example.notes" not in file.read().splitlines():
                sys.exit("error: desktop.id is not com.example.notes")
    source = "main.rs" if platform == "desktop" else "lib.rs"
    line = f"framebind_{platform}::AppConfig::new({name}::app)"
    path = os.path.join(app, "crates", f"{name}-{platform}", "src", source)
    change(path, line, line + "".join(f"\n    {half}" for half in halves))
    if platform == "apple":
        for system in ("iOS", "macOS"):
            plist = os.path.join(app, "apple", "App", system, "Info.plist")
            entry = f"<key>{HOSTS_KEY}</key>\n\t<string>api.example.com</string>\n"
            change(plist, "\n</dict>\n</plist>", f"\n\t{entry}</dict>\n</plist>")


def main(words):
    app = os.path.abspath(words[1])
    settings(app)
    if words[0] == "android":
        android(app)
    elif words[0] in ("desktop", "apple"):
        rust(words[0], app, words[2])
    else:
        sys.exit("error: android, desktop or apple")


main(sys.argv[1:])
