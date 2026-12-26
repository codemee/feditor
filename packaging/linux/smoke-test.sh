#!/usr/bin/env bash
# 確認打包好的 Linux 版在這個系統上能啟動：在虛擬螢幕（Xvfb）開視窗，並存一張螢幕截圖；
# 再確認 `feditor -e` 真的會執行程式（已經開著、還沒開、以 x-terminal-emulator 的名字啟動）。
# 用法：smoke-test.sh <feditor-linux-*.tar.gz> <截圖.png>
# 需要 xvfb、xdotool、imagemagick，以及 OpenGL 與 X11 的執行階段程式庫（清單見 .github/workflows/linux.yml）。
set -euo pipefail

tarball=$1
shot=$2
dir=$(mktemp -d)
tar -xzf "$tarball" -C "$dir"

ldd --version | sed -n 1p   # 不用 head：它提早結束時 ldd 會收到 SIGPIPE，配上 pipefail 有時會讓整個測試失敗
# glibc 太舊時，這裡就會因為找不到 GLIBC_2.xx 而失敗
"$dir/feditor" --version

export DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1
Xvfb :99 -screen 0 1280x800x24 >"$dir/xvfb.log" 2>&1 &
xvfb=$!
app=
trap 'kill $app $xvfb 2>/dev/null || true' EXIT
for _ in $(seq 20); do xdotool getmouselocation >/dev/null 2>&1 && break; sleep 0.5; done

"$dir/feditor" >"$dir/feditor.log" 2>&1 &
app=$!

fail() {
  echo "::error::$1"
  cat "$dir/feditor.log"
  exit 1
}

window=
for _ in $(seq 30); do
  kill -0 "$app" 2>/dev/null || fail "FEditor 啟動後就結束了"
  window=$(xdotool search --onlyvisible --name FEditor 2>/dev/null | head -n 1 || true)
  [ -n "$window" ] && break
  sleep 1
done
[ -n "$window" ] || fail "等了 30 秒沒有出現視窗"

sleep 5   # 等畫面畫好，也確認不會開了視窗才當掉
kill -0 "$app" 2>/dev/null || fail "視窗出現後 FEditor 就結束了"
import -window root "$shot"
colors=$(identify -format '%k' "$shot")
[ "$colors" -gt 20 ] || fail "視窗是空白的（只有 $colors 種顏色）"
echo "視窗正常顯示（$colors 種顏色）"

# 等 $1 的內容變成 $2
expect() {
  for _ in $(seq 30); do
    [ "$(cat "$1" 2>/dev/null)" = "$2" ] && return
    sleep 0.5
  done
  fail "$3：得到「$(cat "$1" 2>/dev/null)」"
}

# shellcheck disable=SC2016  # $PWD、$1、$2 是給裡面那個 sh 的
script='echo "$PWD $2" >"$1"; sleep 5'
before=$app
"$dir/feditor" --cwd /usr -e sh -c "$script" x "$dir/running" 'a  b' || fail "feditor -e 沒有交給開著的視窗"
expect "$dir/running" '/usr a  b' "交給開著的 FEditor 執行"
"$dir/feditor" terminal list | grep -q . || fail "沒有開出終端機"

kill "$before"; wait "$before" 2>/dev/null || true
ln -s "$dir/feditor" "$dir/x-terminal-emulator"
(cd /usr/share && exec "$dir/x-terminal-emulator" -e sh -c "$script" x "$dir/started" 'c  d') >"$dir/feditor.log" 2>&1 &
app=$!
expect "$dir/started" '/usr/share c  d' "FEditor 沒開著時自己啟動並執行"
echo "feditor -e 會執行程式"
