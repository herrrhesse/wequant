//! CI only (feature `update-test`): the app checks its updater endpoint, installs what it finds and says so, so that
//! the desktop workflow can see v0.1 become v0.2 through the real updater. Release builds don't have this.
//!
//! With WQ_UPDATE_TEST=update the app appends one line to the file WQ_UPDATE_TEST_OUT names and exits:
//!   `<its version> up-to-date`, `<its version> installing <new version>` (Windows exits inside the install and the
//!   installer starts the new version, which writes its own line), `<its version> installed <new version>` (Linux), or
//!   `<its version> error <what>`.
//!
//! It checks and installs with the same functions as the page's update_check and update_install (src/updates.rs).

use std::io::Write;

use tauri::{AppHandle, Runtime};

use crate::updates;

/// Start the check in the background if WQ_UPDATE_TEST asks for it; otherwise the app runs as usual.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    if std::env::var("WQ_UPDATE_TEST").as_deref() != Ok("update") {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let version = app.package_info().version.to_string();
        if let Err(error) = update(&app, &version).await {
            say(&format!("{version} error {error}"));
        }
        app.exit(0);
    });
}

async fn update<R: Runtime>(app: &AppHandle<R>, version: &str) -> Result<(), tauri_plugin_updater::Error> {
    let Some(mut found) = updates::check(app).await? else {
        say(&format!("{version} up-to-date"));
        return Ok(());
    };
    say(&format!("{version} installing {}", found.version));
    updates::install(&mut found, |_, _| {}).await?;
    say(&format!("{version} installed {}", found.version));
    Ok(())
}

/// One line to the file WQ_UPDATE_TEST_OUT names (the app has no console on Windows).
fn say(line: &str) {
    let Ok(path) = std::env::var("WQ_UPDATE_TEST_OUT") else {
        return;
    };
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{line}");
    }
}
