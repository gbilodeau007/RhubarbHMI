#!/usr/bin/env python3
"""Draws the RhubarbHMI Studio icon (needs Pillow): a touch panel with a gauge and a button,
and a rhubarb leaf. Run it again only to change the icon; its files are kept."""
import math
import os
from PIL import Image, ImageDraw

S = 1024  # drawn large, then scaled down
HERE = os.path.dirname(os.path.abspath(__file__))
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# The panel and its screen
d.rounded_rectangle([40, 150, S - 40, 874], radius=110, fill=(32, 44, 52, 255))
d.rounded_rectangle([110, 220, S - 110, 804], radius=40, fill=(238, 242, 245, 255))

# Gauge
cx, cy, r = 380, 540, 200
d.arc([cx - r, cy - r, cx + r, cy + r], 150, 300, fill=(86, 160, 74, 255), width=56)
d.arc([cx - r, cy - r, cx + r, cy + r], 300, 390, fill=(205, 48, 78, 255), width=56)
a = math.radians(285)
tip = (cx + 150 * math.cos(a), cy + 150 * math.sin(a))
d.line([(cx, cy), tip], fill=(32, 44, 52, 255), width=30)
d.ellipse([cx - 38, cy - 38, cx + 38, cy + 38], fill=(32, 44, 52, 255))
d.rounded_rectangle([250, 690, 510, 750], radius=30, fill=(150, 162, 172, 255))

# Leaf on its stalk
stalk = (205, 48, 78, 255)
d.polygon([(715, 540), (765, 540), (800, 750), (730, 750)], fill=stalk)
pts = []
for i in range(360):
    t = math.radians(i)
    k = 1 + 0.06 * math.sin(9 * t)
    x = 16 * math.sin(t) ** 3
    y = -(13 * math.cos(t) - 5 * math.cos(2 * t) - 2 * math.cos(3 * t) - math.cos(4 * t))
    pts.append((740 + 8.6 * k * x, 425 + 9.5 * k * y))
d.polygon(pts, fill=(86, 160, 74, 255))
d.line([(740, 560), (740, 350)], fill=(160, 212, 128, 255), width=16)

out = os.path.join(HERE, "linux", "icons")
os.makedirs(out, exist_ok=True)
for size in (32, 48, 64, 128, 256, 512):
    img.resize((size, size), Image.LANCZOS).save(os.path.join(out, f"{size}.png"))
win = os.path.join(HERE, "windows")
os.makedirs(win, exist_ok=True)
img.save(os.path.join(win, "rhubarbhmi-studio.ico"), sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
# The setup's picture (NSIS wants 164x314, 24-bit BMP)
side = Image.new("RGB", (164, 314), (222, 228, 233))
logo = img.resize((128, 128), Image.LANCZOS)
side.paste(logo, (18, 40), logo)
ImageDraw.Draw(side).rectangle([0, 300, 164, 314], fill=(205, 48, 78))
side.save(os.path.join(win, "wizard.bmp"))
mac = os.path.join(HERE, "macos")
os.makedirs(mac, exist_ok=True)
img.save(os.path.join(mac, "AppIcon.icns"))
