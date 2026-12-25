"""Puts the app into a disk image: a window with the app, the Applications folder and an arrow between them. It works
without the Finder, so that nothing opens while it is made. `build-release.sh` runs it.

    make_disk_image.py <the app> <the disk image>"""

import sys
import tempfile
from pathlib import Path

import dmgbuild
from PIL import Image, ImageDraw, ImageFont

WIDTH, HEIGHT = 640, 420
APP, APPLICATIONS = (170, 155), (470, 155)
PAPER, GREEN, INK, FAINT = "#f5f3ed", "#c5d1bc", "#2b2a26", "#6c685e"
FONT = Path(__file__).parents[1] / "node_modules/@fontsource/ibm-plex-mono/files/ibm-plex-mono-latin-400-normal.woff"
# Without Apple's signature macOS stops the app once, and does not say how it goes on.
HINTS = ("The first time, macOS stops it. Then choose", "System Settings, Privacy & Security, Open Anyway.")

ARROW = """
........i...
........ii..
iiiiiiiiiii.
iiiiiiiiiiii
iiiiiiiiiii.
........ii..
........i...
"""
# The order in which the pixels of a square fill up, as in the app.
ORDER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))


def background(scale: int) -> Image.Image:
    picture = Image.new("RGB", (WIDTH * scale, HEIGHT * scale), PAPER)
    draw = ImageDraw.Draw(picture)

    def pixel(left: float, top: float, size: int, colour: str) -> None:
        corner = (int(left * scale), int(top * scale))
        draw.rectangle((*corner, corner[0] + size * scale - 1, corner[1] + size * scale - 1), colour)

    size, begins = 4, 330
    for row in range((HEIGHT - begins) // size + 1):
        share = row * size / (HEIGHT - begins)
        for column in range(WIDTH // size):
            if ORDER[row % 4][column % 4] < share * 16:
                pixel(column * size, begins + row * size, size, GREEN)

    rows = ARROW.split()
    size = 5
    left, top = (WIDTH - len(rows[0]) * size) / 2, APP[1] - len(rows) * size / 2
    for y, row in enumerate(rows):
        for x, sign in enumerate(row):
            if sign == "i":
                pixel(left + x * size, top + y * size, size, INK)

    font = ImageFont.truetype(str(FONT), 12 * scale)
    for line, text in enumerate(HINTS):
        draw.text((WIDTH * scale / 2, (274 + line * 18) * scale), text, FAINT, font, anchor="mm")
    return picture


def main(app: Path, image: Path) -> None:
    with tempfile.TemporaryDirectory() as folder:
        picture = Path(folder) / "background.png"
        background(1).save(picture)
        background(2).save(picture.with_name("background@2x.png"))
        image.unlink(missing_ok=True)
        dmgbuild.build_dmg(
            str(image),
            "Wordleaf",
            # Nothing that marks the app itself, such as a hidden ending: that would break its seal.
            settings={
                "format": "ULMO",
                "filesystem": "APFS",
                "files": [str(app)],
                "symlinks": {"Applications": "/Applications"},
                "icon_locations": {app.name: APP, "Applications": APPLICATIONS},
                "background": str(picture),
                "window_rect": ((200, 160), (WIDTH, HEIGHT)),
                "default_view": "icon-view",
                "icon_size": 112,
                "text_size": 13,
            },
        )


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
