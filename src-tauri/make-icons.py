"""Remakes every icon and installer picture from icons/emblem.webp.

python src-tauri/make-icons.py        Needs: pip install -r tests/requirements.txt
"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
ICONS = HERE / "icons"
EMBLEM = Image.open(ICONS / "emblem.webp").convert("RGBA")


def disc(x, y, r):
    """A round piece of the emblem."""
    mask = Image.new("L", (r * 8, r * 8))
    ImageDraw.Draw(mask).ellipse((0, 0, r * 8 - 1, r * 8 - 1), fill=255)
    out = Image.new("RGBA", (r * 2, r * 2))
    out.paste(EMBLEM.crop((x - r, y - r, x + r, y + r)), mask=mask.resize(out.size, Image.LANCZOS))
    return out


WHOLE = EMBLEM.crop((22, 22, 1002, 1010))
FACE = disc(512, 513, 406)
EYE = disc(512, 514, 141)


def at(size):
    """The emblem's small detail turns to noise in small icons, so those show only its middle."""
    art = WHOLE if size >= 64 else FACE if size >= 48 else EYE
    out = Image.new("RGBA", (size, size))
    art = art.copy()
    art.thumbnail((size, size), Image.LANCZOS, reducing_gap=3)
    out.paste(art, ((size - art.width) // 2, (size - art.height) // 2))
    return out


def ico(path, sizes):
    """Small sizes are bitmaps, which every part of Windows and NSIS can read. Large ones are PNG to save room."""
    entries, data, start = b"", b"", 6 + 16 * len(sizes)
    for s in sizes:
        image, out = at(s), io.BytesIO()
        if s >= 128:
            image.save(out, "PNG", optimize=True)
        else:
            out.write(struct.pack("<IiiHHIIiiII", 40, s, s * 2, 1, 32, 0, 0, 0, 0, 0, 0))
            out.write(image.transpose(Image.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA"))
            out.write(bytes((s + 31) // 32 * 4 * s))
        one = out.getvalue()
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(one), start + len(data))
        data += one
    path.write_bytes(struct.pack("<HHH", 0, 1, len(sizes)) + entries + data)


def installer(name, size, colour, width, x, y):
    """The installer can only show bitmaps, which have no transparency."""
    out = Image.new("RGB", size, colour)
    art = WHOLE.copy()
    art.thumbnail((width, width), Image.LANCZOS)
    out.paste(art, (x, y), art)
    out.save(ICONS / name)


ico(ICONS / "icon.ico", [16, 20, 24, 32, 40, 48, 64, 128, 256])
for s in (16, 20, 24, 32):
    at(s).save(ICONS / f"tray-{s}.png", optimize=True)
for s in (32, 128):
    at(s).save(ICONS / f"{s}x{s}.png", optimize=True)
installer("installer-header.bmp", (300, 114), "white", 106, 186, 4)
installer("installer-side.bmp", (328, 628), "#0b1d24", 300, 14, 164)
at(320).save(HERE.parent / "ui" / "emblem.webp", quality=90)
