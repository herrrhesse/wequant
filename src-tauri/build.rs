// tauri-build: the context generate_context! embeds, and the app's own commands (the list below) as permissions, so that only the capability in capabilities/ grants them.
fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "op",
        "op_unwanted",
        "save_text",
        "log_path",
        "page_failed",
        "show",
        "update_check",
        "update_download",
        "update_install",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("tauri-build");
}
