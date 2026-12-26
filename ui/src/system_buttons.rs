//! Linux：系統設定的視窗按鈕位置，以及圖示主題裡的按鈕圖示。
//!
//! 圖示依 freedesktop.org 的圖示主題規格尋找：先看目前的主題，再看它繼承的主題。
//! 主題與位置都在啟動後第一次用到時讀取，改變後重新開啟 FEditor 才會更新。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use eframe::egui::ColorImage;

/// 桌面環境的設定。
fn setting(schema: &str, key: &str) -> Option<String> {
    // Homebrew 等另外安裝的 gsettings 讀不到系統的設定，只會回傳預設值
    let system = Path::new("/usr/bin/gsettings");
    let program = if system.is_file() {
        system
    } else {
        Path::new("gsettings")
    };
    let output = Command::new(program)
        .args(["get", schema, key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim().trim_matches('\'');
    (output.status.success() && !value.is_empty()).then(|| value.to_owned())
}

/// 視窗按鈕的位置，例如 `close:minimize,maximize`。其他桌面不使用這個設定，讀到的只是預設值。
pub fn layout() -> Option<String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok()?;
    desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("gnome"))
        .then(|| setting("org.gnome.desktop.wm.preferences", "button-layout"))
        .flatten()
}

/// 主題的視窗按鈕圖示，例如 `window-close`，邊長 `size` 像素。
/// 只保留透明度、顏色一律是白色，由呼叫端染色；主題沒有這個圖示時是 `None`。
pub fn icon(name: &str, size: usize) -> Option<ColorImage> {
    let current = setting("org.gnome.desktop.interface", "icon-theme");
    let path = find(&icon_dirs(), current, &format!("{name}-symbolic.svg"))?;
    render(&fs::read(path).ok()?, size)
}

fn render(svg: &[u8], size: usize) -> Option<ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let bounds = tree.size();
    let scale = size as f32 / bounds.width().max(bounds.height());
    let mut pixmap = tiny_skia::Pixmap::new(size as u32, size as u32)?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| [255, 255, 255, p.alpha()])
        .collect();
    Some(ColorImage::from_rgba_unmultiplied([size, size], &pixels))
}

/// 可能放圖示主題的資料夾：使用者的在前面。
fn icon_dirs() -> Vec<PathBuf> {
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    crate::desktop_entry::data_home()
        .into_iter()
        .chain(std::env::split_paths(&system))
        // 有些環境變數漏了系統的資料夾
        .chain(["/usr/share".into()])
        .map(|dir| dir.join("icons"))
        .collect()
}

/// 依序在目前的主題與它繼承的主題裡找檔案。
fn find(dirs: &[PathBuf], current: Option<String>, file: &str) -> Option<PathBuf> {
    let mut names: Vec<String> = current.into_iter().collect();
    names.extend(["Adwaita".into(), "breeze".into(), "hicolor".into()]);
    let mut i = 0;
    while i < names.len() {
        let name = names[i].clone();
        i += 1;
        if names[..i - 1].contains(&name) {
            continue;
        }
        let Some(index) = dirs
            .iter()
            .find_map(|d| fs::read_to_string(d.join(&name).join("index.theme")).ok())
        else {
            continue;
        };
        let (folders, parents) = parse_theme(&index);
        let found = dirs
            .iter()
            .flat_map(|dir| folders.iter().map(|f| dir.join(&name).join(f).join(file)))
            .find(|path| path.is_file());
        if found.is_some() {
            return found;
        }
        names.splice(i..i, parents);
    }
    None
}

/// 主題裡的資料夾，與它繼承的主題。
fn parse_theme(index: &str) -> (Vec<String>, Vec<String>) {
    let mut keys: HashMap<&str, &str> = HashMap::new();
    let mut in_main = false;
    for line in index.lines().map(str::trim) {
        if line.starts_with('[') {
            in_main = line == "[Icon Theme]";
        } else if in_main && let Some((key, value)) = line.split_once('=') {
            keys.insert(key.trim(), value.trim());
        }
    }
    let list = |key: &str| -> Vec<String> {
        keys.get(key)
            .into_iter()
            .flat_map(|value| value.split(','))
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect()
    };
    let mut folders = list("Directories");
    folders.extend(list("ScaledDirectories"));
    (folders, list("Inherits"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_come_from_the_theme_or_the_ones_it_inherits() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        // 互相繼承也不能繞不出來
        write("Mine/index.theme", "[Icon Theme]\nInherits=Base\nDirectories=ui\n[ui]\nSize=16\n");
        write("Base/index.theme", "[Icon Theme]\nInherits=Mine\nDirectories=a,ui\n");
        write("Mine/ui/close.svg", "");
        write("Base/ui/close.svg", "");
        write("Base/ui/minimize.svg", "");
        let dirs = [root.path().to_path_buf()];
        let find = |file: &str| find(&dirs, Some("Mine".into()), file);
        assert_eq!(find("close.svg"), Some(root.path().join("Mine/ui/close.svg")));
        assert_eq!(find("minimize.svg"), Some(root.path().join("Base/ui/minimize.svg")));
        assert_eq!(find("maximize.svg"), None);
    }

    #[test]
    fn icons_keep_only_their_opacity() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="8" height="16" fill="#2e3436"/></svg>"##;
        let image = render(svg, 32).unwrap();
        assert_eq!(image.size(), [32, 32]);
        assert_eq!(image.pixels()[0], eframe::egui::Color32::WHITE);
        assert_eq!(image.pixels()[31], eframe::egui::Color32::TRANSPARENT);
        assert!(render(b"not svg", 16).is_none());
    }
}
