//! WeQuant's desktop app (plan P6): one window over the React frontend (frontend/dist, or the Vite dev server in
//! `cargo tauri dev`), one IPC command for the operations (`op`) and one for a text the page saves (`save_text`), one
//! event for job progress (`wq:job`), the native open and save dialogs (exports, imports, the data folder), and the
//! updater, which the page drives with `update_check`, `update_download` (progress as `wq:update`) and
//! `update_install`. No network port is opened.

pub mod files;
pub mod jobs;
pub mod ops;
#[cfg(feature = "screens")]
mod screens;
#[cfg(feature = "update-test")]
mod update_test;
pub mod updates;

/// Start the app; returns when its last window closes.
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Found::default())
        .invoke_handler(tauri::generate_handler![
            ops::op,
            files::save_text,
            updates::update_check,
            updates::update_download,
            updates::update_install
        ]);
    #[cfg(feature = "screens")]
    let builder = builder.plugin(screens::plugin());
    #[cfg(any(feature = "update-test", feature = "screens"))]
    let builder = builder.setup(|app| {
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
