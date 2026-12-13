// tauri-build: the context generate_context! embeds, and the app's own commands (op, save_text) as permissions, so
// that only the capability in capabilities/ grants them.
fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["op", "save_text"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("tauri-build");
}
