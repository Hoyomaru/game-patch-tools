"""exe のアイコン（server/crates/bin/assets/ludifolio.ico）と、拡張機能のアイコン（extension/public/icons/icon*.png）を作り直す。

ロゴの形は docs/images/logo.svg と同じ点で描く（形を変えたら両方を直す）。
黒い角丸の四角に白いロゴを置き、16〜256 の大きさを 1 つの .ico にまとめる。
小さい大きさは、余白を減らしてロゴを大きめにする。

使い方（Pillow が要る：pip install pillow）:
    python tools/make-icon.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

# logo.svg と同じ点（原点はロゴの左上。幅 523・高さ 597。線はすべて 45 度）
OUTER = [(0, 186), (165, 21), (165, 432), (503, 432), (338, 597), (0, 597)]
HOLE = [(65, 214), (99, 180), (99, 498), (344, 498), (310, 532), (65, 532)]
FRONT = [(198, 0), (264, 0), (264, 333), (523, 333), (523, 400), (198, 400)]
W, H = 523, 597
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "server" / "crates" / "bin" / "assets" / "ludifolio.ico"
# 拡張機能のアイコン（manifest.json の icons と同じ大きさ）
EXT_SIZES = [16, 32, 48, 128]
EXT_DIR = ROOT / "extension" / "public" / "icons"


def one(size: int) -> Image.Image:
    k = 8  # 大きく描いてから縮める（なめらかにする）
    s_px = size * k
    im = Image.new("RGBA", (s_px, s_px), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, s_px - 1, s_px - 1), radius=s_px * 0.2, fill=(0, 0, 0, 255))
    frac = 0.70 if size >= 48 else 0.80
    s = s_px * frac / H
    ox, oy = (s_px - W * s) / 2, (s_px - H * s) / 2
    t = lambda pts: [(ox + x * s, oy + y * s) for x, y in pts]
    d.polygon(t(OUTER), fill=(255, 255, 255, 255))
    d.polygon(t(HOLE), fill=(0, 0, 0, 255))
    d.polygon(t(FRONT), fill=(255, 255, 255, 255))
    return im.resize((size, size), Image.LANCZOS)


def main() -> None:
    imgs = [one(sz) for sz in SIZES]
    imgs[-1].save(OUT, format="ICO", sizes=[(sz, sz) for sz in SIZES], append_images=imgs[:-1])
    print(f"wrote {OUT}")
    for sz in EXT_SIZES:
        p = EXT_DIR / f"icon{sz}.png"
        one(sz).save(p, format="PNG", optimize=True)
        print(f"wrote {p}")


if __name__ == "__main__":
    main()
