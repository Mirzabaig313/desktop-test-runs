//! The user: starts the app, reads what Windows has of it, clicks its notification as Windows does,
//! and closes its window. Each step prints one line, `start-user: <step> ... ok`, or
//! `... FAILED: <why>`, and after a failure the others `... not run`.

fn main() {
    #[cfg(target_os = "windows")]
    windows_user::main();
    #[cfg(not(target_os = "windows"))]
    {
        println!("start-user: nothing was run, it needs Windows");
        std::process::exit(2);
    }
}

#[cfg(target_os = "windows")]
#[path = "../user/mod.rs"]
mod windows_user;
