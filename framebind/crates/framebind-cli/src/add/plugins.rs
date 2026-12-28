//! Framebind's own plugins, as `framebind add` tells a developer to register them: the Kotlin half
//! of an Android app and the lines of the Apple and the desktop half. What each README of a plugin
//! says by hand is said here for the tool.
//!
//! This file uses nothing else of the tool: `tests/pins.rs` includes it by its path and compares it
//! with the plugins of the workspace, so a published plugin that is missing here fails a test.

/// One of Framebind's published plugins.
pub(super) struct Plugin {
    /// The crate of its Rust half; the other halves are named after it.
    pub(super) rust: &'static str,
    pub(super) kotlin: KotlinHalf,
    /// None while no half for the iPhone and the Mac is published.
    pub(super) apple: Option<RustHalf>,
    pub(super) desktop: Option<RustHalf>,
}

/// The half of an Android app, a class of the library `dev.framebind:plugin-<name>`.
pub(super) struct KotlinHalf {
    /// The class with its package.
    pub(super) class: &'static str,
    /// The arguments its constructor takes in the activity's list, brackets included.
    pub(super) arguments: &'static str,
    /// The permissions its manifest requests; the build refuses an app without a key for each.
    pub(super) permissions: &'static [&'static str],
    /// What the developer changes or adds beside the lines; empty for nothing.
    pub(super) note: &'static str,
}

/// A half that is a Rust crate.
pub(super) struct RustHalf {
    /// What `.platform_half` takes.
    pub(super) value: &'static str,
    /// What the developer changes or adds; empty for nothing.
    pub(super) note: &'static str,
}

pub(super) const PLUGINS: [Plugin; 5] = [
    Plugin {
        rust: "framebind-plugin-connectivity",
        kotlin: KotlinHalf {
            class: "dev.framebind.plugin.connectivity.ConnectivityPlugin",
            arguments: "()",
            permissions: &["android.permission.ACCESS_NETWORK_STATE"],
            note: "",
        },
        apple: Some(RustHalf {
            value: "framebind_plugin_connectivity_apple::ConnectivityHalf::new()",
            note: "",
        }),
        desktop: Some(RustHalf {
            value: "framebind_plugin_connectivity_desktop::ConnectivityHalf::new()",
            note: "",
        }),
    },
    Plugin {
        rust: "framebind-plugin-file-picker",
        kotlin: KotlinHalf {
            class: "dev.framebind.plugin.filepicker.FilePickerPlugin",
            arguments: "()",
            permissions: &[],
            note: "",
        },
        apple: Some(RustHalf {
            value: "framebind_plugin_file_picker_apple::FilePickerHalf::new()",
            note: "",
        }),
        desktop: Some(RustHalf {
            value: "framebind_plugin_file_picker_desktop::FilePickerHalf::new()",
            note: "",
        }),
    },
    Plugin {
        rust: "framebind-plugin-https",
        kotlin: KotlinHalf {
            class: "dev.framebind.plugin.https.HttpsPlugin",
            arguments: "(setOf(\"api.example.com\"))",
            permissions: &["android.permission.INTERNET"],
            note: "\"api.example.com\" stands for your app's own host: write each host the app may \
                   reach. The app's AndroidManifest.xml also needs android:networkSecurityConfig on \
                   <application>.\n",
        },
        apple: Some(RustHalf {
            value: "framebind_plugin_https_apple::HttpsHalf::from_info_plist(\
                    framebind_plugin_https_apple::DEFAULT_CONCURRENCY)",
            note: "It reads the hosts the app may reach from the key \
                   dev.framebind.plugin.https.ALLOWED_HOSTS of the Info.plist files under \
                   apple/App: add it there, the hosts separated by commas. Without it every request \
                   is refused.\n",
        }),
        desktop: Some(RustHalf {
            value: "framebind_plugin_https_desktop::HttpsHalf::new(&[\"api.example.com\"], \
                    framebind_plugin_https_desktop::DEFAULT_CONCURRENCY)\
                    .expect(\"each host is a name, or a name and a port\")",
            note: "\"api.example.com\" stands for your app's own host: write each host the app may \
                   reach.\n",
        }),
    },
    Plugin {
        rust: "framebind-plugin-notifications",
        kotlin: KotlinHalf {
            class: "dev.framebind.plugin.notifications.NotificationsPlugin",
            arguments: "()",
            permissions: &["android.permission.POST_NOTIFICATIONS"],
            note: "From Android 13 on nothing shows until the user allowed it, and the plugin does \
                   not ask by itself: call request_access from a tap of the user's. The README of \
                   framebind-plugin-notifications says how the app names its small icon.\n",
        },
        apple: Some(RustHalf {
            value: "framebind_plugin_notifications_apple::NotificationsHalf::new()",
            note: "Nothing shows until the user allowed it, and the plugin does not ask by itself: \
                   call request_access from a tap of the user's. A locked screen can show the title \
                   of every notification: the README of framebind-plugin-notifications-apple says \
                   what each system shows.\n",
        }),
        desktop: Some(RustHalf {
            value: "framebind_plugin_notifications_desktop::NotificationsHalf::new()",
            note: "GNOME shows the notifications of an app only once its .desktop file is \
                   installed, and an app that uses on_tap installs a D-Bus service file too. The \
                   README of framebind-plugin-notifications-desktop shows it and says what each \
                   system can do.\n",
        }),
    },
    Plugin {
        rust: "framebind-plugin-secure-store",
        kotlin: KotlinHalf {
            class: "dev.framebind.plugin.securestore.SecureStorePlugin",
            arguments: "()",
            permissions: &[],
            note: "",
        },
        apple: Some(RustHalf {
            value: "framebind_plugin_secure_store_apple::SecureStoreHalf::new()",
            note: "On a Mac the store works only in an app signed with a provisioning profile, and \
                   framebind build mac makes no such signature: until you sign the built app \
                   yourself, every call answers NotSigned. The README of \
                   framebind-plugin-secure-store-apple has the entitlements.\n",
        }),
        desktop: Some(RustHalf {
            value: "framebind_plugin_secure_store_desktop::SecureStoreHalf::new(\
                    \"com.example.notes\").expect(\"the id is the window's\")",
            note: "\"com.example.notes\" stands for your app's own id: write the value of desktop.id \
                   in framebind-desktop.properties. Under a changed id none of the old secrets is \
                   found.\n\
                   On Linux and Windows other programs of the user can read the secrets, so \
                   SecureStore::app_only() stores nothing there; an app that accepts this asks with \
                   SecureStore::any_strength(). On Linux with no keyring there is no store, and \
                   every call answers Unavailable.\n",
        }),
    },
];
