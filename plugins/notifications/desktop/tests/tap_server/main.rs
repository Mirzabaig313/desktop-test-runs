//! Taps between processes, on a real Windows: this program is the app that Windows calls and starts
//! for a tap, and with `--run` the user who taps. It has no test harness, since Windows starts it
//! with an argument that the harness does not know.
//!
//! ```sh
//! # Windows, a machine for tests, signed in.
//! cargo test -p framebind-plugin-notifications-desktop --test tap_server -- --run
//! ```
//!
//! With no `--run`, and on every other system, it does nothing. It writes the two keys of an app id
//! of its own and posts silent toasts, and takes both away again.

#[cfg(target_os = "windows")]
mod app;
#[cfg(target_os = "windows")]
mod user;

fn main() {
    #[cfg(target_os = "windows")]
    windows_main();
}

#[cfg(target_os = "windows")]
fn windows_main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |wanted: &str| arguments.iter().any(|argument| argument == wanted);
    // Longer than the app's own end and than all the steps, so that no copy stays whatever hangs.
    let max_life = if has("--run") { 300 } else { 90 };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(max_life));
        eprintln!("tap_server: it took longer than {max_life} s");
        std::process::exit(1);
    });
    if has("-Embedding") {
        app::run(app::Kind::StartedForATap);
    } else if has("--by-hand") {
        app::run(app::Kind::ByHand);
    } else if has("--deaf") {
        app::run(app::Kind::Deaf);
    } else if has("--run") {
        user::run();
    } else {
        println!("tap_server: nothing was run, it needs --run");
    }
}
