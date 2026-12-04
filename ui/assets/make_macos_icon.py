# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow"]
# ///
"""產生 macOS 應用程式圖示 icon-macos.png：圖案放在自帶的 Apple 範本圓角方形（squircle）上。

macOS 會替沒有自帶圓角方形的透明背景圖示補上灰色底板，全出血的圖示又會顯得過大。
圓角方形在 1024px 畫布中佔 824px，和 Finder、地圖、App Store 的圖示一致。

用法（在專案根目錄）：uv run ui/assets/make_macos_icon.py
"""
import importlib.util
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

HERE = Path(__file__).parent
S, T, SS = 1024, 824, 4
M = (S - T) // 2

# 重用 make_icon.py 的 render()，直接以目標尺寸繪製，避免放大 256px 圖示而模糊
spec = importlib.util.spec_from_file_location("make_icon", HERE / "make_icon.py")
make_icon = importlib.util.module_from_spec(spec)
spec.loader.exec_module(make_icon)
art = make_icon.render(round(T * 0.74))
art = art.crop(art.getchannel("A").getbbox())

# 超橢圓（squircle）遮罩，超取樣後縮小
n, N, pts = 5.0, T * SS, []
for i in range(720):
    t = 2 * math.pi * i / 720
    c, s = math.cos(t), math.sin(t)
    x = math.copysign(abs(c) ** (2 / n), c)
    y = math.copysign(abs(s) ** (2 / n), s)
    pts.append(((x + 1) / 2 * (N - 1), (y + 1) / 2 * (N - 1)))
big = Image.new("L", (N, N), 0)
ImageDraw.Draw(big).polygon(pts, fill=255)
mask = big.resize((T, T), Image.LANCZOS)

# 淺灰藍漸層底
top, bot = (250, 252, 254), (214, 224, 234)
bg = Image.new("RGBA", (T, T))
d = ImageDraw.Draw(bg)
for yy in range(T):
    k = yy / (T - 1)
    d.line([(0, yy), (T, yy)], fill=tuple(round(top[i] * (1 - k) + bot[i] * k) for i in range(3)) + (255,))
bg.putalpha(mask)

canvas = Image.new("RGBA", (S, S), (0, 0, 0, 0))
shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
blk = Image.new("RGBA", (T, T), (0, 0, 0, 0))
blk.putalpha(mask.point(lambda a: a * 70 // 255))
shadow.paste(blk, (M, M + 10), blk)
canvas = Image.alpha_composite(canvas, shadow.filter(ImageFilter.GaussianBlur(14)))
canvas.alpha_composite(bg, (M, M))
canvas.alpha_composite(art, ((S - art.width) // 2, (S - art.height) // 2 + 6))
canvas.save(HERE / "icon-macos.png")
print("已輸出", HERE / "icon-macos.png")
