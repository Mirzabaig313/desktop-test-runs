use super::*;

#[test]
fn only_the_apps_own_window_owns_the_dialog() {
    let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let class = units("framebind-window");
    let (console, pseudo) = (units("ConsoleWindowClass"), units("PseudoConsoleWindow"));
    let app = || WindowFacts {
        is_ours: true,
        is_visible: true,
        has_owner: false,
        class: &class,
    };
    assert!(app().is_app_window());
    // A class that only starts like the console's.
    assert!(
        WindowFacts {
            class: &console[..7],
            ..app()
        }
        .is_app_window()
    );
    for (other, what) in [
        (
            WindowFacts {
                is_ours: false,
                ..app()
            },
            "another program's",
        ),
        (
            WindowFacts {
                is_visible: false,
                ..app()
            },
            "hidden",
        ),
        (
            WindowFacts {
                has_owner: true,
                ..app()
            },
            "a dialog or a menu",
        ),
        (
            WindowFacts {
                class: &console,
                ..app()
            },
            "the console",
        ),
        (
            WindowFacts {
                class: &pseudo,
                ..app()
            },
            "the console under another terminal",
        ),
    ] {
        assert!(!other.is_app_window(), "{what}");
    }
}
