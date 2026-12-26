"""Registers the three published plugins in the app, as the README of each plugin says to do by hand.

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
"""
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
        for name in ("connectivity", "file-picker", "https")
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
        "import dev.framebind.plugin.https.HttpsPlugin\n",
    )
    change(
        activities[0],
        "override val plugins = framebindPlugins()\n",
        "override val plugins = framebindPlugins() +\n"
        "        listOf(ConnectivityPlugin(), FilePickerPlugin(), "
        'HttpsPlugin(setOf("api.example.com")))\n',
    )


def rust(platform, app, lines):
    with open(lines, encoding="utf-8") as file:
        halves = [line.strip() for line in file if line.strip()]
    if len(halves) != 3:
        sys.exit(f"error: framebind add printed {len(halves)} .platform_half lines, expected 3")
    name = os.path.basename(app)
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
    if words[0] == "android":
        android(app)
    elif words[0] in ("desktop", "apple"):
        rust(words[0], app, words[2])
    else:
        sys.exit("error: android, desktop or apple")


main(sys.argv[1:])
