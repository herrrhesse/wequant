//! WeQuant's desktop app; everything is in the library (lib.rs).

// A release build on Windows opens no console window beside the app's.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    wq_app::run();
}
