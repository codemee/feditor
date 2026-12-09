#!/usr/bin/env bash
# 安裝 FEditor 的桌面整合（應用程式選單項目與圖示）到目前使用者。
# 用法：install.sh [feditor 執行檔路徑]（預設為本腳本旁邊的 feditor）
#       install.sh --uninstall [執行檔路徑]   移除（有給路徑時一併清掉執行檔上的自訂圖示）
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
apps="$data/applications"
icon_dir="$data/icons/hicolor/512x512/apps"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$apps/feditor.desktop" "$icon_dir/feditor.png"
  # 移除執行檔上的自訂圖示（若執行檔還在）
  bin="${2:-$here/feditor}"
  [ -e "$bin" ] && command -v gio >/dev/null && gio set -t unset "$bin" metadata::custom-icon 2>/dev/null || true
else
  bin="$(realpath "${1:-$here/feditor}")"
  [ -x "$bin" ] || { echo "找不到可執行的 feditor：$bin" >&2; exit 1; }
  # 原始碼樹中圖示在 ui/assets，release 壓縮包中與本腳本同層
  icon="$here/icon.png"
  [ -f "$icon" ] || icon="$here/../../ui/assets/icon.png"
  mkdir -p "$apps" "$icon_dir"
  install -m 644 "$icon" "$icon_dir/feditor.png"
  sed "s|@EXEC@|$bin|" "$here/feditor.desktop" > "$apps/feditor.desktop"
  # 檔案管理員（GNOME Files、Nemo、Caja 等）裡執行檔本身的圖示；覆蓋或重編譯執行檔後要重跑本腳本
  if command -v gio >/dev/null; then
    gio set "$bin" metadata::custom-icon "file://$icon_dir/feditor.png" 2>/dev/null \
      || echo "提醒：無法設定執行檔的自訂圖示（檔案系統或環境不支援），其他整合不受影響。" >&2
  fi
fi

command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true
echo "完成。"
