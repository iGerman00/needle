"""Draws the small icons and packs the Windows one. Needs Pillow.

Run from the repository root after changing crates/app/assets/icon.png:
    python3 packaging/icons.py
"""

import io
import struct

from PIL import Image, ImageDraw

ASSETS = "crates/app/assets/"
FINE = 16  # drawn this many times larger, then reduced


def small(n):
    """The meter with everything that turns to mush below 40 pixels left out."""
    s = n * FINE
    u = s / 16
    im = Image.new("RGBA", (s, s))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, s - 1, s - 1), 3.4 * u, "#5b6163")
    d.rounded_rectangle((0.6 * u, 0.6 * u, s - 0.6 * u, s - 0.6 * u), 2.9 * u, "#1b1e20")
    face = Image.new("L", (s, s))
    ImageDraw.Draw(face).rounded_rectangle((1.7 * u, 2.4 * u, s - 1.7 * u, s - 2.4 * u), 1.5 * u, 255)
    dial = Image.new("RGBA", (s, s), "#f2deab")
    d = ImageDraw.Draw(dial)
    d.polygon([(11.6 * u, 0), (s, 0), (s, 8.4 * u)], "#d0402e")
    d.line((7.6 * u, 14 * u, 10.6 * u, 4.2 * u), "#1b1e20", round(1.6 * u))
    d.pieslice((4.6 * u, 10.6 * u, 10.8 * u, 16.8 * u), 180, 360, "#1b1e20")
    im.paste(dial, (0, 0), face)
    return im.resize((n, n), Image.LANCZOS)


def menu_bar(n):
    """One colour on clear, so macOS can tint it for light and dark menu bars."""
    s = n * 8
    u = s / 18
    im = Image.new("L", (s, s))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((1 * u, 2.5 * u, 17 * u, 15.5 * u), 3 * u, 255)
    d.rounded_rectangle((2.5 * u, 4 * u, 15.5 * u, 14 * u), 1.7 * u, 0)
    d.line((8.2 * u, 14 * u, 11.8 * u, 6 * u), 255, round(1.5 * u))
    d.pieslice((5.6 * u, 11.4 * u, 10.8 * u, 16.6 * u), 180, 360, 255)
    out = Image.new("RGBA", (n, n))
    out.putalpha(im.resize((n, n), Image.LANCZOS))
    return out


def ico(images):
    """Windows wants plain bitmaps up to 64 pixels and PNG for the large one."""
    head, body = struct.pack("<3H", 0, 1, len(images)), b""
    for im in images:
        n = im.width
        if n > 64:
            f = io.BytesIO()
            im.save(f, "PNG", optimize=True)
            data = f.getvalue()
        else:
            r, g, b, a = im.split()
            rows = Image.merge("RGBA", (b, g, r, a)).transpose(Image.FLIP_TOP_BOTTOM).tobytes()
            mask = bytes((n + 31) // 32 * 4 * n)
            data = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, len(rows) + len(mask), 0, 0, 0, 0) + rows + mask
        head += struct.pack("<4B2H2I", n % 256, n % 256, 0, 0, 1, 32, len(data), 6 + 16 * len(images) + len(body))
        body += data
    return head + body


full = Image.open(ASSETS + "icon.png").convert("RGBA")
small(64).save(ASSETS + "tray.png", optimize=True)
menu_bar(54).save(ASSETS + "menubar.png", optimize=True)
sizes = [small(n) for n in (16, 20, 24, 32)] + [full.resize((n, n), Image.LANCZOS) for n in (40, 48, 64, 256)]
with open(ASSETS + "needle.ico", "wb") as f:
    f.write(ico(sizes))
