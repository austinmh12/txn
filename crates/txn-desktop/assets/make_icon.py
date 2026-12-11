"""Draws the placeholder app icon: a ledger page with a coin.

Usage (from the repo root, needs Pillow and Windows' Arial Bold):
    python crates/txn-desktop/assets/make_icon.py crates/txn-desktop/assets
Writes icon.png (512x512) and icon.ico (16..256) into out_dir.
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

S = 1024  # draw large, downscale for smooth edges


def draw() -> Image.Image:
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    # Rounded tile background.
    d.rounded_rectangle((32, 32, S - 32, S - 32), radius=200, fill=(30, 110, 90, 255))

    # Ledger page.
    page = (210, 170, 760, 860)
    d.rounded_rectangle(page, radius=48, fill=(245, 247, 244, 255))
    # Header band.
    d.rounded_rectangle((210, 170, 760, 300), radius=48, fill=(200, 225, 215, 255))
    d.rectangle((210, 250, 760, 300), fill=(200, 225, 215, 255))
    # Ruled lines.
    for y in range(380, 820, 95):
        d.rounded_rectangle((280, y, 690, y + 30), radius=15, fill=(150, 170, 165, 255))

    # Coin overlapping the bottom-right corner.
    cx, cy, r = 740, 740, 190
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(240, 180, 40, 255))
    d.ellipse((cx - r + 28, cy - r + 28, cx + r - 28, cy + r - 28), outline=(200, 140, 20, 255), width=18)
    font = ImageFont.truetype("C:/Windows/Fonts/arialbd.ttf", 260)
    d.text((cx, cy + 6), "$", font=font, fill=(150, 95, 10, 255), anchor="mm")
    return img


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    big = draw()
    big.resize((512, 512), Image.LANCZOS).save(out / "icon.png")
    sizes = [(n, n) for n in (16, 24, 32, 48, 64, 128, 256)]
    big.resize((256, 256), Image.LANCZOS).save(out / "icon.ico", sizes=sizes)


if __name__ == "__main__":
    main()
