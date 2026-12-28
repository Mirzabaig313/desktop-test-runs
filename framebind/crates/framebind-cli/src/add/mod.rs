//! `framebind add <crate> [cargo add options]` and `framebind add --plugin <folder>`.
//!
//! A Rust package goes to the app's views crate (`crates/<name>` of the workspace, where
//! `app.rust.crate` is `<name>-android`) through `cargo add`, streamed, after the lock, the
//! fetch and the version check `build` runs first. A plugin's Apple or desktop half, a package
//! whose name ends in `-apple` or `-desktop`, goes to the app's crate of that platform, and an app
//! with no Android half takes any Rust package (`halves`). For Framebind's own plugins (`plugins`)
//! `add` prints what else the app needs, and writes none of it. A plugin package (a folder with
//! `framebind-plugin.properties`, its Rust half and its Kotlin half) goes to the views crate
//! through `cargo add --path`, and `add` then writes the four files that name it: the marked blocks
//! of `settings.gradle.kts` and of the app module's `build.gradle.kts`, the two plugin entries of
//! `framebind-app.properties`, and `FramebindPlugins.kt`, the tool's own file.
//!
//! Every check comes before any tool runs or any file is written: the app, cargo, the views
//! crate, the descriptor, the plugin's two halves and that their real paths (links followed)
//! stay inside the plugin's folder, a plugin added before (exit 2), the markers,
//! the Kotlin file's first line and the plugin entries already in the manifest. Then `cargo add`
//! runs; a failure there leaves every file of `add`'s as it was. Then each file is replaced
//! whole (`System::replace`), the manifest last, so a failed write leaves that file as it was,
//! and the same command run again finishes the job.
//! `add` writes no `permission.*` key: the build's `checkPermissions` task is where a plugin's
//! permissions are reviewed. Every line `add` prints is fixed; none quotes a value of the
//! descriptor, the manifest or a Gradle file.

mod descriptor;
mod halves;
mod markers;
mod plugins;

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::apk::{find_app, module_folder, ready_workspace, require_cargo, tidy};
use crate::arguments::AddOptions;
use crate::exit::Failure;
use crate::output;
use crate::project::properties::Properties;
use crate::project::{self, App, MANIFEST_FILE};
use crate::system::{System, announce};
use crate::tools::rust_probe;
use descriptor::{Descriptor, has_reserved_kotlin_name, is_cargo_package, is_class_name};

/// Printed after a plugin package is added.
const PLUGIN_ADDED: &str = "Added the plugin package: its crate to the app's views crate, its \
    Gradle module to settings.gradle.kts and to the app module's build.gradle.kts, its entries to \
    framebind-app.properties and its class to FramebindPlugins.kt.\n";

/// Printed after a plugin package is added: the permissions stay the developer's review.
const PERMISSIONS_NOTE: &str = "framebind add writes no permission key. The build's \
    checkPermissions task of each variant names each permission the plugin's manifest requests: \
    review each one, and for each you accept add permission.<full name> = true to \
    framebind-app.properties.\n";

/// Printed after a Rust package that is none of Framebind's own plugins is added.
const PLUGIN_HINT: &str = "Added the package to the app's views crate. A Framebind plugin \
    package (a Rust crate with a Kotlin half) is added with framebind add --plugin <folder> \
    instead: the build's checkPluginList names a plugin crate that has no entry in \
    framebind-app.properties.\n";

/// The first line of `FramebindPlugins.kt`, which marks it as the tool's.
const KOTLIN_HEADER: &str = "// Written by framebind add; edit with framebind add.";

/// The Kotlin file `add` rewrites, in the folder of the app's package.
const KOTLIN_FILE: &str = "FramebindPlugins.kt";

/// Kotlin's hard keywords: a package or class name part that is one is written in backticks.
const KOTLIN_KEYWORDS: [&str; 28] = [
    "as",
    "break",
    "class",
    "continue",
    "do",
    "else",
    "false",
    "for",
    "fun",
    "if",
    "in",
    "interface",
    "is",
    "null",
    "object",
    "package",
    "return",
    "super",
    "this",
    "throw",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
    "while",
];

/// The name a failed `cargo add` gives the crate it was run for.
const VIEWS_CRATE: &str = "views crate";

const RUST_CRATE_KEY: &str = "app.rust.crate";
const ANDROID_SUFFIX: &str = "-android";
const SETTINGS_FILE: &str = "settings.gradle.kts";
const MODULE_BUILD_FILE: &str = "build.gradle.kts";

/// The names the refusals give each file `add` rewrites.
const SETTINGS_NAME: &str = "settings.gradle.kts in the folder app.android.project names";
const MODULE_NAME: &str = "the build.gradle.kts of the module app.android.module names";

/// One file `add` replaces, with its new text and the name its refusal gives it.
#[derive(Debug)]
struct Planned {
    path: PathBuf,
    name: &'static str,
    text: String,
}

/// What `add --plugin` does once its checks pass: the Rust half's folder for `cargo add`, and
/// the files in the order they are written.
#[derive(Debug)]
struct Plan {
    rust: PathBuf,
    files: Vec<Planned>,
}

/// Runs `add`, printing its lines on standard output.
pub(crate) fn run(options: &AddOptions, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    add(options, verbose, system, &mut output::write_out)
}

/// The steps of `add`, each line it prints passed to `print`.
fn add(
    options: &AddOptions,
    verbose: bool,
    system: &dyn System,
    print: &mut dyn FnMut(&str) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let current = system
        .current_dir()
        .map_err(|_| Failure::setup("the current folder cannot be read"))?;
    if let AddOptions::Crate {
        name,
        cargo_arguments,
    } = options
        && let Some(platform) = halves::Platform::of(name)
    {
        return print(&halves::add(
            system,
            verbose,
            platform,
            name,
            cargo_arguments,
        )?);
    }
    if let AddOptions::Crate {
        name,
        cargo_arguments,
    } = options
        && let Some(added) =
            halves::add_with_no_android_half(system, verbose, name, cargo_arguments)?
    {
        return print(&added);
    }
    let app = find_app(system)?;
    let cargo = require_cargo(system)?;
    let manifest = project::manifest(system, &app)?;
    let views = views_crate(system, &app, &manifest)?;
    match options {
        AddOptions::Crate {
            name,
            cargo_arguments,
        } => {
            ready_workspace(system, verbose, &app, &cargo)?;
            let mut arguments = vec![OsString::from(name)];
            arguments.extend(cargo_arguments.iter().map(OsString::from));
            cargo_add(system, verbose, &cargo, (&views, VIEWS_CRATE), arguments)?;
            let further = halves::further_halves(system, name)?;
            print(&format!("{}{further}", halves::added_to_android(name)))
        }
        AddOptions::Plugin { folder } => {
            let plugin = tidy(&current.join(folder));
            let plan = plan_plugin(system, &app, &manifest, &plugin)?;
            ready_workspace(system, verbose, &app, &cargo)?;
            let arguments = vec![OsString::from("--path"), plan.rust.into_os_string()];
            cargo_add(system, verbose, &cargo, (&views, VIEWS_CRATE), arguments)?;
            write_files(system, &plan.files)?;
            print(PLUGIN_ADDED)?;
            print(PERMISSIONS_NOTE)
        }
    }
}

/// The views crate's folder: `crates/<name>` of the workspace, where `app.rust.crate` is
/// `<name>-android`, as `framebind create` writes it. Anything else is exit 2.
fn views_crate(system: &dyn System, app: &App, manifest: &Properties) -> Result<PathBuf, Failure> {
    let library = manifest
        .get(RUST_CRATE_KEY)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            Failure::setup(format!("{MANIFEST_FILE} has no {RUST_CRATE_KEY}; add it"))
        })?;
    let name = library
        .strip_suffix(ANDROID_SUFFIX)
        .filter(|name| is_cargo_package(name))
        .ok_or_else(|| {
            Failure::setup(
                "app.rust.crate in framebind-app.properties does not end in -android, so \
                 framebind add cannot tell the app's views crate; it adds to crates/<name> when \
                 app.rust.crate is <name>-android",
            )
        })?;
    let folder = app.rust_workspace.join("crates").join(name);
    if !system.is_file(&folder.join("Cargo.toml")) {
        return Err(Failure::setup(
            "the app's views crate has no Cargo.toml: framebind add looks for it in \
             crates/<name> of the workspace, where app.rust.crate is <name>-android",
        ));
    }
    Ok(folder)
}

/// Every check of `add --plugin` on the plugin package in folder `plugin` (absolute, tidied),
/// and the new text of each file it writes; nothing is run or written here.
fn plan_plugin(
    system: &dyn System,
    app: &App,
    manifest: &Properties,
    plugin: &Path,
) -> Result<Plan, Failure> {
    let found = descriptor::read(system, plugin)?;
    let rust = inside(plugin, &found.rust);
    let android = inside(plugin, &found.android);
    if !system.is_file(&rust.join("Cargo.toml")) {
        return Err(Failure::setup(
            "the folder plugin.rust names in framebind-plugin.properties has no Cargo.toml",
        ));
    }
    if !system.is_file(&android.join(MODULE_BUILD_FILE)) {
        return Err(Failure::setup(
            "the folder plugin.android names in framebind-plugin.properties has no \
             build.gradle.kts",
        ));
    }
    halves_inside(system, plugin, &rust, &android)?;
    let module_key = format!("plugin.{}.module", found.crate_name);
    let class_key = format!("plugin.{}.class", found.crate_name);
    if manifest.get(&module_key).is_some() || manifest.get(&class_key).is_some() {
        return Err(Failure::setup(
            "framebind-app.properties already has an entry for the crate plugin.crate names; \
             framebind add adds a plugin once",
        ));
    }
    let gradle_path = format!(":plugin-{}", found.crate_name);
    let project_dir =
        markers::gradle_string(system.os(), &relative(&app.android_project, &android))?;
    let files = vec![
        edit_block(
            system,
            app.android_project.join(SETTINGS_FILE),
            SETTINGS_NAME,
            &[
                format!("include(\"{gradle_path}\")"),
                format!("project(\"{gradle_path}\").projectDir = file(\"{project_dir}\")"),
            ],
        )?,
        edit_block(
            system,
            module_folder(app).join(MODULE_BUILD_FILE),
            MODULE_NAME,
            &[format!("implementation(project(\"{gradle_path}\"))")],
        )?,
        kotlin_list(system, app, manifest, &found)?,
        manifest_entries(system, app, &module_key, &class_key, &gradle_path, &found)?,
    ];
    Ok(Plan { rust, files })
}

/// Refuses (exit 2, naming the key) a half whose real path, every link followed, is not inside
/// the plugin folder's real path: the descriptor's names stay inside, and this catches a link
/// (or a Windows junction) among them that points out.
fn halves_inside(
    system: &dyn System,
    plugin: &Path,
    rust: &Path,
    android: &Path,
) -> Result<(), Failure> {
    let unreadable = || {
        Failure::setup(
            "the real path of the plugin's folder or of a folder framebind-plugin.properties \
             names cannot be read",
        )
    };
    let root = system.resolve(plugin).map_err(|_| unreadable())?;
    for (key, half) in [("plugin.rust", rust), ("plugin.android", android)] {
        let real = system.resolve(half).map_err(|_| unreadable())?;
        if !real.starts_with(&root) {
            return Err(Failure::setup(format!(
                "{key} in framebind-plugin.properties names a link to a folder outside the \
                 plugin's folder; framebind add takes only folders inside it"
            )));
        }
    }
    Ok(())
}

/// `folder` joined with the `/`-separated names of a descriptor path, so each system's
/// separator is used.
fn inside(folder: &Path, names: &str) -> PathBuf {
    let mut path = folder.to_path_buf();
    path.extend(names.split('/'));
    path
}

/// The path from folder `from` to `to`, both absolute and tidied: `..` for each name of `from`
/// past their shared start, then the rest of `to`. With no shared start (two Windows drives),
/// `to` itself. The names are joined by `/` on every system, as the Gradle file holds them.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let shared = from
        .iter()
        .zip(&to_parts)
        .take_while(|(left, right)| left == right)
        .count();
    if shared == 0 {
        return to.to_path_buf();
    }
    let climbs = from[shared..].iter().map(|_| OsStr::new(".."));
    let descends = to_parts[shared..].iter().map(|part| part.as_os_str());
    let names: Vec<&OsStr> = climbs.chain(descends).collect();
    if names.is_empty() {
        return PathBuf::from(".");
    }
    PathBuf::from(names.join(OsStr::new("/")))
}

/// Reads the text file at `path`, named `name` in a refusal (exit 2).
fn read_text(system: &dyn System, path: &Path, name: &str) -> Result<String, Failure> {
    let bytes = system
        .read(path)
        .map_err(|_| Failure::setup(format!("{name} cannot be read")))?;
    String::from_utf8(bytes)
        .map_err(|_| Failure::setup(format!("{name} is not UTF-8 text; save it as UTF-8")))
}

/// The file at `path` with `lines` added to its marked block.
fn edit_block(
    system: &dyn System,
    path: PathBuf,
    name: &'static str,
    lines: &[String],
) -> Result<Planned, Failure> {
    let text = read_text(system, &path, name)?;
    let text = markers::insert(&text, name, lines)?;
    Ok(Planned { path, name, text })
}

/// `FramebindPlugins.kt` in the folder of the app's package, rewritten whole from the
/// manifest's plugin class entries and the new plugin's, sorted by crate. The file must start
/// with the tool's header line, and each entry must pass the plugin's crate and class rules,
/// since it is written into Kotlin code.
fn kotlin_list(
    system: &dyn System,
    app: &App,
    manifest: &Properties,
    found: &Descriptor,
) -> Result<Planned, Failure> {
    let mut path = module_folder(app).join("src").join("main").join("java");
    path.extend(app.android_id.split('.'));
    path.push(KOTLIN_FILE);
    if !system.is_file(&path) {
        return Err(Failure::setup(
            "the app module has no FramebindPlugins.kt in the folder of the package \
             app.android.id names; framebind create writes it",
        ));
    }
    let old = read_text(system, &path, KOTLIN_FILE)?;
    let first = old.lines().next().unwrap_or_default();
    if first.strip_suffix('\r').unwrap_or(first) != KOTLIN_HEADER {
        return Err(Failure::setup(format!(
            "{KOTLIN_FILE} does not start with the line {KOTLIN_HEADER}; framebind add \
             rewrites only its own file"
        )));
    }
    let mut plugins = vec![(found.crate_name.clone(), found.class.clone())];
    for (key, class, line) in manifest.entries() {
        let Some(name) = key
            .strip_prefix("plugin.")
            .and_then(|rest| rest.strip_suffix(".class"))
        else {
            continue;
        };
        if !is_cargo_package(name) || !is_class_name(class) || has_reserved_kotlin_name(class) {
            return Err(Failure::setup(format!(
                "line {line} of {MANIFEST_FILE} is a plugin class entry framebind add cannot \
                 write into {KOTLIN_FILE} (a Cargo package name between plugin. and .class, \
                 and a top-level class name)"
            )));
        }
        plugins.push((name.to_owned(), class.to_owned()));
    }
    plugins.sort();
    let mut text = format!(
        "{KOTLIN_HEADER}\npackage {}\n\nimport dev.framebind.host.plugin.Plugin\n\n\
         /** The app's plugins, which `framebind add --plugin` lists; `MainActivity` passes \
         them on. */\nfun framebindPlugins(): List<Plugin> = listOf(\n",
        kotlin_name(&app.android_id)
    );
    for (_, class) in &plugins {
        text.push_str(&format!("    {}(),\n", kotlin_name(class)));
    }
    text.push_str(")\n");
    Ok(Planned {
        path,
        name: KOTLIN_FILE,
        text,
    })
}

/// A dotted name as Kotlin code writes it: each part that is a hard keyword in backticks.
fn kotlin_name(name: &str) -> String {
    name.split('.')
        .map(|part| {
            if KOTLIN_KEYWORDS.contains(&part) {
                format!("`{part}`")
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// The manifest with the plugin's two entries appended, after a line ending when its last line
/// has none; every byte already there is kept. The entries end in CRLF in a file that holds
/// one, else in a line feed, so the file keeps one kind of line ending.
fn manifest_entries(
    system: &dyn System,
    app: &App,
    module_key: &str,
    class_key: &str,
    gradle_path: &str,
    found: &Descriptor,
) -> Result<Planned, Failure> {
    let mut text = read_text(system, &app.manifest, MANIFEST_FILE)?;
    let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(ending);
    }
    text.push_str(&format!(
        "{module_key} = {gradle_path}{ending}{class_key} = {}{ending}",
        found.class
    ));
    Ok(Planned {
        path: app.manifest.clone(),
        name: MANIFEST_FILE,
        text,
    })
}

/// `cargo add <arguments>` in the folder of one of the app's crates, given with the crate's name in
/// a message, streamed; a failure is exit 1, cargo's own error being on the terminal.
fn cargo_add(
    system: &dyn System,
    verbose: bool,
    cargo: &Path,
    (folder, what): (&Path, &str),
    arguments: Vec<OsString>,
) -> Result<(), Failure> {
    let invocation = rust_probe(system, cargo, folder).arg("add").args(arguments);
    announce(&invocation, verbose);
    let status = system
        .stream(&invocation)
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
    if status.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "cargo add failed in the app's {what}; its error is above"
    )))
}

/// Replaces each planned file in order; the first that fails stops the run (exit 1) and is left
/// as it was, and the message says that running `add` again finishes the job (the lines and
/// entries already written are not added twice).
fn write_files(system: &dyn System, files: &[Planned]) -> Result<(), Failure> {
    for file in files {
        system
            .replace(&file.path, file.text.as_bytes())
            .map_err(|_| {
                Failure::step_failed(format!(
                    "{} cannot be written; it is left as it was. The files before it are \
                     written: run the same framebind add again to finish",
                    file.name
                ))
            })?;
    }
    Ok(())
}
