//! 配色。格式、內建配色與讀檔在共用的 `egui-kit-scheme`；這裡只放和 FEditor 的
//! 設定資料夾、檔名規則有關的部分。

use std::path::{Path, PathBuf};

pub use egui_kit_scheme::*;
/// 自訂配色的資料夾：設定資料夾下的 `themes`。
pub fn themes_dir() -> Option<PathBuf> {
    crate::settings::Settings::default_path().and_then(|p| p.parent().map(|d| d.join("themes")))
}

/// 把自訂配色存成檔案：原本就是從檔案讀來的就寫回去，否則在資料夾裡新建一個不重複的檔名。
pub fn save_custom(dir: &Path, scheme: &Scheme) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = match &scheme.path {
        Some(p) => p.clone(),
        None => {
            let stem = crate::macro_lib::file_stem_for(&scheme.name);
            let first = dir.join(format!("{stem}.conf"));
            if !first.exists() {
                first
            } else {
                (2..)
                    .map(|n| dir.join(format!("{stem}-{n}.conf")))
                    .find(|p| !p.exists())
                    .expect("檔名一定找得到")
            }
        }
    };
    std::fs::write(&path, scheme.to_text())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn custom_schemes_load_save_and_override_builtins_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut mine = default_for(true);
        mine.name = "Dracula".to_owned(); // 與內建同名
        mine.builtin = false;
        mine.set(Role::EditorBg, Color32::from_rgb(1, 2, 3));
        let path = save_custom(dir.path(), &mine).unwrap();
        assert_eq!(path.extension().unwrap(), "conf");
        std::fs::write(dir.path().join("broken.conf"), "name = 壞的\ntext = nope\n").unwrap();
        std::fs::write(dir.path().join("note.txt"), "ignored").unwrap();
        let (custom, messages) = load_custom(dir.path());
        assert_eq!(custom.len(), 1);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("broken.conf"));
        assert_eq!(custom[0].path.as_deref(), Some(path.as_path()));
        let all = combined(&custom);
        // 同名：自訂的蓋過內建的，而且清單裡只列一次
        assert_eq!(
            pick(&all, true, "Dracula").get(Role::EditorBg),
            Color32::from_rgb(1, 2, 3)
        );
        let names = names_for(&all, true);
        assert_eq!(names.iter().filter(|s| s.name == "Dracula").count(), 1);
        assert!(!names[0].builtin, "自訂的排在前面");
        // 再存一次：寫回原檔，不會多一個檔案
        let again = save_custom(dir.path(), &custom[0]).unwrap();
        assert_eq!(again, path);
        // 另一個同名的新配色：自動換檔名
        let mut twin = mine.clone();
        twin.path = None;
        let other = save_custom(dir.path(), &twin).unwrap();
        assert_ne!(other, path);
    }
}
