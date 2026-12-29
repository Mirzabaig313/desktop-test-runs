use super::super::entry::{service_text, text};
use crate::project::desktop::DesktopSettings;
use crate::project::platforms::Platforms;

fn settings(categories: Option<&str>) -> DesktopSettings {
    DesktopSettings {
        platforms: Platforms::parse_desktop("linux").expect("a list"),
        crate_name: "hello-desktop".to_owned(),
        title: "Hello App".to_owned(),
        id: "com.example.hello_app".to_owned(),
        categories: categories.map(str::to_owned),
        timestamp: None,
    }
}

fn exec_of(path: &str) -> String {
    text(&settings(None), path)
        .lines()
        .find_map(|line| line.strip_prefix("Exec="))
        .expect("an Exec line")
        .to_owned()
}

#[test]
fn the_entry_holds_the_scripts_lines() {
    assert_eq!(
        text(&settings(Some("Development;")), "/usr/bin/hello"),
        "[Desktop Entry]\nType=Application\nName=Hello App\nExec=/usr/bin/hello\n\
         Icon=com.example.hello_app\nStartupWMClass=com.example.hello_app\nTerminal=false\n\
         Categories=Development;\n"
    );
    assert!(!text(&settings(None), "/usr/bin/hello").contains("Categories"));
}

#[test]
fn a_path_with_a_space_is_quoted() {
    assert_eq!(
        exec_of("/home/me/my apps/hello"),
        "\"/home/me/my apps/hello\""
    );
}

#[test]
fn reserved_characters_are_escaped() {
    for (path, value) in [
        (r#"/a"b"#, r#""/a\\"b""#),
        ("/a$b", r#""/a\\$b""#),
        ("/a`b", r#""/a\\`b""#),
        (r"/a\b", r#""/a\\\\b""#),
        ("/a;b", "\"/a;b\""),
        ("/A9/._+-", "/A9/._+-"),
    ] {
        assert_eq!(exec_of(path), value, "{path}");
    }
}

#[test]
fn a_service_starts_the_program_for_the_bus() {
    let of = |path| service_text("com.example.hello_app", path);
    let lines = "[D-BUS Service]\nName=com.example.hello_app\nExec=";
    assert_eq!(
        of("/usr/bin/hello"),
        Some(format!("{lines}/usr/bin/hello\n"))
    );
    assert_eq!(
        of("/opt/My App/hello"),
        Some(format!("{lines}\"/opt/My App/hello\"\n"))
    );
    for refused in ["hello", r#"/a"b"#, r"/a\b", "/a`b", "/a$b"] {
        assert_eq!(of(refused), None, "{refused}");
    }
}
