//! WeQuant's desktop app (plan P6): one window over the React frontend (frontend/dist, or the Vite dev server in
//! `cargo tauri dev`), one IPC command for the operations (`op`), one that gives an answer up (`op_unwanted`) and
//! one for a text the page saves (`save_text`), one event for job progress (`wq:job`), the native open and save dialogs
//! (exports, imports, the data folder), the updater, which the page drives with `update_check`, `update_download`
//! (progress as `wq:update`) and `update_install`, a log of what went wrong (`log_path`, `page_failed`, `show`), and a
//! question before the window closes on background jobs. No network port is opened. WeQuant is open once: a second start
//! brings the window there is to the front.

pub mod closing;
pub mod files;
pub mod jobs;
pub mod log;
pub mod ops;
#[cfg(feature = "screens")]
mod screens;
pub mod sources;
#[cfg(feature = "update-test")]
mod update_test;
pub mod updates;

use tauri::{AppHandle, Manager, Runtime};
use wq_service::jobs::Queue;

#[cfg(all(feature = "real-server", any(feature = "screens", feature = "update-test")))]
compile_error!("CI starts the builds with screens or update-test: they never connect to BaoStock");

/// The window in front of all others and with the keyboard, also one that was minimized.
fn to_front<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        // What the system refuses is not done; the window is there all the same.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Start the app; returns when its last window closes.
pub fn run() {
    wq_service::memory::keep_little();
    reach_baostock();
    // The first plugin: a second start ends in it, before it touches a job, the settings or the log. Two windows would
    // be hard to tell apart, and each knows its own jobs alone (updates::without_jobs). Tauri lets go of it before a
    // restart and before an update's installer starts. Where Linux has no session bus the app starts all the same.
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| to_front(app)))
        .plugin(log::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Found::default())
        .manage(ops::Calls::default())
        .invoke_handler(tauri::generate_handler![
            ops::op,
            ops::op_unwanted,
            files::save_text,
            log::log_path,
            log::page_failed,
            log::show,
            updates::update_check,
            updates::update_download,
            updates::update_install
        ])
        .on_window_event(closing::on_window_event);
    #[cfg(feature = "screens")]
    let builder = builder.plugin(screens::plugin());
    let builder = builder.setup(|app| {
        jobs::listen(app.handle());
        if let Some(settings) = ops::settings(app.handle()) {
            let queue = Queue::beside(&settings);
            app.manage(queue.clone());
            #[cfg(feature = "screens")]
            let queue = screens::queue(app.handle(), queue);
            app.manage(closing::Closing::of(queue));
        }
        #[cfg(feature = "update-test")]
        update_test::start(app.handle());
        #[cfg(feature = "screens")]
        screens::start(app.handle());
        Ok(())
    });
    builder
        .run(tauri::generate_context!())
        .expect("the app could not start its window");
}

/// Takes the permit to connect to BaoStock, in a build that may.
fn reach_baostock() {
    #[cfg(feature = "real-server")]
    #[allow(clippy::disallowed_methods)] // the one place that takes it: no test starts the app
    wq_source::allow_real_server();
}
