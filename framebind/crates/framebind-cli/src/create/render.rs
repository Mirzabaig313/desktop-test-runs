//! The template and its rendering. The template's files are embedded in the binary, since
//! `cargo install` installs the binary only.
//!
//! A text file's placeholders are `{{crate}}`, `{{crate_snake}}`, `{{library}}`, `{{id}}`,
//! `{{id_path}}`, `{{label}}` and `{{version}}` ([`Values`]). The rendering reads the template
//! once from start to end and never reads an inserted value again, so a label may hold `{{`; a
//! `{{` in the template that starts no known placeholder fails the rendering.
//!
//! A file is stored under the path it is written to, with three exceptions: `gitignore` and
//! `gitattributes` are written as `.gitignore` and `.gitattributes`, since Git would read them
//! in this repository; and each `Cargo.toml.in` is written as `Cargo.toml`, since `cargo
//! package` leaves out a folder that holds a `Cargo.toml` (it is another package), and the
//! published tool would lose its template.

use std::path::PathBuf;

use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;

/// What a placeholder stands for in one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Values {
    /// `{{crate}}`: the views crate, the folder's last part (`hello-app`).
    crate_name: String,
    /// `{{crate_snake}}`: the views crate as Rust code names it (`hello_app`).
    crate_snake: String,
    /// `{{library}}`: the Android library's `[lib] name`, the `.so` the activity loads
    /// (`hello_app_android`). The library's crate is `{{crate}}-android`.
    library: String,
    /// `{{id}}`: the application id (`com.example.hello_app`).
    id: String,
    /// `{{id_path}}`: the id's names joined by `/` (`com/example/hello_app`); as a whole part of
    /// a file's path, the folders of the activity's Kotlin package.
    id_path: String,
    /// `{{label}}`: the launcher label and the screen's title.
    label: String,
}

impl Values {
    /// The values for crate `crate_name`, application id `id` and label `label`, all already
    /// checked (`names`); `{{version}}` is the tool's own version.
    pub(crate) fn new(crate_name: &str, id: &str, label: &str) -> Self {
        let crate_snake = crate_name.replace('-', "_");
        Self {
            crate_name: crate_name.to_owned(),
            library: format!("{crate_snake}_android"),
            crate_snake,
            id: id.to_owned(),
            id_path: id.replace('.', "/"),
            label: label.to_owned(),
        }
    }

    /// The value of placeholder `name`, written without its braces.
    fn get(&self, name: &str) -> Option<&str> {
        Some(match name {
            "crate" => &self.crate_name,
            "crate_snake" => &self.crate_snake,
            "library" => &self.library,
            "id" => &self.id,
            "id_path" => &self.id_path,
            "label" => &self.label,
            "version" => FRAMEWORK_VERSION,
            _ => return None,
        })
    }
}

/// What a template file holds.
#[derive(Debug, Clone, Copy)]
enum Contents {
    /// Text with placeholders, written with the line endings it is stored with.
    Text(&'static str),
    /// Bytes written as they are.
    #[expect(
        dead_code,
        reason = "the Gradle wrapper's JAR, in the template's Android half, is the first such file"
    )]
    Bytes(&'static [u8]),
}

/// One file of the template.
#[derive(Debug, Clone, Copy)]
struct TemplateFile {
    /// Where it is written in the app, with `/` between the parts on every system; a part may
    /// hold placeholders, and a part that is exactly `{{id_path}}` stands for one folder per
    /// name of the id.
    path: &'static str,
    contents: Contents,
    /// Whether it gets the executable bits on macOS and Linux.
    executable: bool,
}

impl TemplateFile {
    const fn text(path: &'static str, text: &'static str) -> Self {
        Self {
            path,
            contents: Contents::Text(text),
            executable: false,
        }
    }
}

/// The template's files, in the order they are written.
const FILES: [TemplateFile; 12] = [
    TemplateFile::text("Cargo.toml", include_str!("templates/Cargo.toml.in")),
    TemplateFile::text(
        "rust-toolchain.toml",
        include_str!("templates/rust-toolchain.toml"),
    ),
    TemplateFile::text(
        "framebind-app.properties",
        include_str!("templates/framebind-app.properties"),
    ),
    TemplateFile::text("README.md", include_str!("templates/README.md")),
    TemplateFile::text(".gitignore", include_str!("templates/gitignore")),
    TemplateFile::text(".gitattributes", include_str!("templates/gitattributes")),
    TemplateFile::text(
        "crates/{{crate}}/Cargo.toml",
        include_str!("templates/crates/app/Cargo.toml.in"),
    ),
    TemplateFile::text(
        "crates/{{crate}}/src/lib.rs",
        include_str!("templates/crates/app/src/lib.rs"),
    ),
    TemplateFile::text(
        "crates/{{crate}}/src/tests.rs",
        include_str!("templates/crates/app/src/tests.rs"),
    ),
    TemplateFile::text(
        "crates/{{crate}}-android/Cargo.toml",
        include_str!("templates/crates/app-android/Cargo.toml.in"),
    ),
    TemplateFile::text(
        "crates/{{crate}}-android/src/lib.rs",
        include_str!("templates/crates/app-android/src/lib.rs"),
    ),
    TemplateFile::text(
        "crates/{{crate}}-android/build.rs",
        include_str!("templates/crates/app-android/build.rs"),
    ),
];

/// One rendered file: its path inside the app, its bytes, and whether it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rendered {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

/// Every file of the template rendered with `values`.
pub(crate) fn render(values: &Values) -> Result<Vec<Rendered>, Failure> {
    FILES
        .iter()
        .map(|file| {
            let bytes = match file.contents {
                Contents::Text(text) => fill(file.path, text, values)?.into_bytes(),
                Contents::Bytes(bytes) => bytes.to_vec(),
            };
            Ok(Rendered {
                path: app_path(file.path, values)?,
                bytes,
                executable: file.executable,
            })
        })
        .collect()
}

/// The path of template file `path` inside the app, joined part by part, so each system's
/// separator is used.
fn app_path(path: &str, values: &Values) -> Result<PathBuf, Failure> {
    let mut joined = PathBuf::new();
    for part in path.split('/') {
        if part == "{{id_path}}" {
            joined.extend(values.id.split('.'));
        } else {
            joined.push(fill(path, part, values)?);
        }
    }
    Ok(joined)
}

/// `text` of template file `file` with each placeholder replaced by its value. A `{{` that does
/// not start a known placeholder closed by `}}` fails: the template is part of the tool, so
/// that is a broken build of the tool (exit 1).
pub(crate) fn fill(file: &str, text: &str, values: &Values) -> Result<String, Failure> {
    let unknown = || {
        Failure::step_failed(format!(
            "the template file {file} holds an unknown placeholder; this build of framebind is \
             broken"
        ))
    };
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find("}}").ok_or_else(unknown)?;
        filled.push_str(values.get(&after[..end]).ok_or_else(unknown)?);
        rest = &after[end + 2..];
    }
    filled.push_str(rest);
    Ok(filled)
}
