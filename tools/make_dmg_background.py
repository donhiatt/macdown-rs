#!/usr/bin/env python3
"""Draws the dmg window background: an arrow from the app to Applications.

Writes packaging/macos/dmg-background.tiff, a 1x + 2x multi-representation
TIFF so it is sharp on Retina screens. Needs Pillow and macOS's tiffutil.
The window is W x H points; make_dmg.sh puts the icons at ICON_Y and the
two x positions below, so keep them in step.
"""
import os, subprocess, tempfile
from PIL import Image, ImageDraw, ImageFont

W, H = 660, 400
APP_X, APPS_X, ICON_Y = 165, 495, 190  # icon centres, in points
OUT = os.path.join(os.path.dirname(__file__), "..", "packaging", "macos", "dmg-background.tiff")


def draw(scale):
    w, h, s = W * scale, H * scale, scale
    img = Image.new("RGB", (w, h))
    px = ImageDraw.Draw(img)
    for y in range(h):  # soft vertical gradient
        v = int(250 - 18 * y / h)
        px.line([(0, y), (w, y)], fill=(v, v, v + 2))
    d = ImageDraw.Draw(img)

    col = (120, 124, 132)
    cy = ICON_Y * s
    x0, x1 = (APP_X + 75) * s, (APPS_X - 75) * s  # clear of the icons
    t = 7 * s  # shaft thickness
    head = 26 * s
    d.rounded_rectangle([x0, cy - t // 2, x1 - head + 2 * s, cy + t // 2], radius=t // 2, fill=col)
    d.polygon([(x1, cy), (x1 - head, cy - head * 0.62), (x1 - head, cy + head * 0.62)], fill=col)

    try:
        font = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", 17 * s)
    except OSError:
        font = ImageFont.load_default()
    text = "Drag MacDown-rs to the Applications folder"
    tw = d.textlength(text, font=font)
    d.text(((w - tw) / 2, 52 * s), text, font=font, fill=(70, 74, 82))
    return img


with tempfile.TemporaryDirectory() as tmp:
    one, two = os.path.join(tmp, "bg.png"), os.path.join(tmp, "bg@2x.png")
    draw(1).save(one, dpi=(72, 72))
    draw(2).save(two, dpi=(144, 144))
    subprocess.run(["tiffutil", "-cathidpicheck", one, two, "-out", os.path.normpath(OUT)], check=True)
print("wrote", os.path.normpath(OUT))
