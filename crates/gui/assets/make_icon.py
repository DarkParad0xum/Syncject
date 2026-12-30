"""Syncject-Symbol zeichnen: türkiser abgerundeter Kasten, zwei Pfeile im Kreis.

Aufruf: python -I make_icon.py <zielordner>
"""
import math
import sys
from PIL import Image, ImageDraw

out = sys.argv[1]


def draw(size):
    ss = 8
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    top, bottom = (24, 168, 160), (8, 104, 116)
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / S
        gd.line([(0, y), (S, y)], fill=tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3)) + (255,))
    mask = Image.new("L", (S, S), 0)
    pad = int(S * 0.04)
    ImageDraw.Draw(mask).rounded_rectangle([pad, pad, S - pad, S - pad], radius=int(S * 0.2), fill=255)
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)
    c, r = S / 2, S * 0.27
    w = S * (0.12 if size <= 24 else 0.09)
    head = S * (0.17 if size <= 24 else 0.14)
    for start, color in ((200, (255, 255, 255, 255)), (20, (255, 196, 84, 255))):
        end = start + 125
        d.arc([c - r - w / 2, c - r - w / 2, c + r + w / 2, c + r + w / 2], start, end, fill=color, width=int(w))
        a = math.radians(end)
        px, py = c + r * math.cos(a), c + r * math.sin(a)
        tx, ty = -math.sin(a), math.cos(a)
        nx, ny = math.cos(a), math.sin(a)
        d.polygon([(px + nx * head, py + ny * head), (px - nx * head, py - ny * head), (px + tx * head * 1.35, py + ty * head * 1.35)], fill=color)
    return img.resize((size, size), Image.LANCZOS)


draw(256).save(f"{out}/syncject.png")
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
imgs = [draw(s) for s in sizes]
imgs[-1].save(f"{out}/syncject.ico", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
