// tauri-build: the context generate_context! embeds, and the app's own command (op) as a permission, so that only the
// capability in capabilities/ grants it.
fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["op"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("tauri-build");
}
