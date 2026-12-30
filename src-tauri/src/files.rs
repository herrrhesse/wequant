//! `save_text`: a table the page made itself (a CSV file: an export, or an example of the first-run setup) saved where
//! the user says. The save dialog opens here and the page never names a path, so the command can
//! only write the file the user has just chosen.

use std::io::ErrorKind;
use std::path::Path;

use tauri::{Runtime, Window};
use tauri_plugin_dialog::DialogExt;

/// `invoke("save_text", {fileName, text})`: the save dialog with file_name suggested, then text written to the chosen
/// file. The path written, null when the dialog was closed, or the sentence the page shows when it went wrong.
#[tauri::command]
pub async fn save_text<R: Runtime>(
    window: Window<R>,
    file_name: String,
    text: String,
) -> Result<Option<String>, String> {
    let dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("保存表格")
        .add_filter("CSV 表格", &["csv"])
        .set_file_name(file_name);
    let chosen = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
        .await
        .map_err(|e| format!("保存对话框出错：{e}"))?;
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|e| format!("没能保存到这个位置：{e}"))?;
    write(&path, &text)?;
    Ok(Some(path.display().to_string()))
}

/// The text into the file at path, replacing it; why not, in the page's words.
fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => format!("没有权限写入 {}", path.display()),
        _ => format!("没能写入 {}：{error}", path.display()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of this test's own under the system's temp folder.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wq-app-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_text_replaces_the_file_as_it_is() {
        let path = scratch("write").join("bars.csv");
        std::fs::write(&path, "old, longer than the new text").unwrap();
        write(&path, "\u{feff}code,date\n600000.SH,2025-01-02\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "\u{feff}code,date\n600000.SH,2025-01-02\n"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_written_names_its_path() {
        let path = scratch("missing").join("no-such-folder").join("bars.csv");
        let error = write(&path, "x").unwrap_err();
        assert!(error.contains(&path.display().to_string()), "{error}");
        std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }
}
