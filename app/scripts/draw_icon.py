"""Draws the icon of the app from pixels: a page, and a leaf that writes on it as a quill. Run it with
`uv run --with pillow scripts/draw_icon.py`, then `npx tauri icon src-tauri/icons/icon.png`."""

from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 1024
MARGIN = 100  # What Apple leaves free around an icon.
CORNER = 185
PIXEL = 22
BACKGROUND = "#c5d1bc"

COLOURS = {
    "i": "#2b2a26",  # The outline of the page, and the tip of the quill.
    "s": "#fbfaf6",  # The page,
    "f": "#d8d3c4",  # its folded corner,
    "w": "#b8b2a4",  # the words on it,
    "n": "#4d6b4f",  # and the new ones.
    "e": "#3f5a2a",  # The edge of the leaf,
    "l": "#8fae6f",  # its lit half,
    "d": "#7f9f5a",  # its other half,
    "v": "#4d6b2f",  # its veins,
    "r": "#c9d8a4",  # and the one in the middle.
}

PIXELS = """
.iiiiiiiiiiiiiiii..............
issssssssssssssifi.............
issssssssssssssiffi........eee.
issssssssssssssifffi....eeellde
issssssssssssssiffffi..elllldde
issssssssssssssifffffeelllvrdde
issswwwwwwwwwssiffffellvllrvde.
issswwwwwwwwwssiiieelllvlrddde.
issssssssssssssssellvllvrdddde.
issssssssssssssselllvllrvvvde..
issswwwwwwsssssselllvlrdddde...
issswwwwwwssssselvllvrddddde...
isssssssssssssellvllrvvvvde....
isssssssssssssellvlrddddde.....
isssssssssssssellvrdddddde.....
isssssssssssselllrvvvvdde......
issssssssssssellrdddddee.......
isssssssssssselrdddddei........
issssssssssssseeddeeesi........
isssssssssssseeeeessssi........
issssssssssseessssssssi........
issssssssssiesssssssssi........
isssnnnnnniissssssssssi........
isssnnnnnissssssssssssi........
isssssssssssssssssssssi........
isssssssssssssssssssssi........
isssssssssssssssssssssi........
isssssssssssssssssssssi........
.iiiiiiiiiiiiiiiiiiiii.........
"""


def main() -> None:
    picture = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(picture)
    end = SIZE - MARGIN
    draw.rounded_rectangle((MARGIN, MARGIN, end, end), CORNER, fill=BACKGROUND)
    rows = PIXELS.split()
    left = (SIZE - PIXEL * len(rows[0])) // 2
    top = (SIZE - PIXEL * len(rows)) // 2
    for y, row in enumerate(rows):
        for x, name in enumerate(row):
            if name in COLOURS:
                at = (left + x * PIXEL, top + y * PIXEL)
                draw.rectangle((*at, at[0] + PIXEL - 1, at[1] + PIXEL - 1), fill=COLOURS[name])
    picture.save(Path(__file__).parent.parent / "src-tauri" / "icons" / "icon.png")


if __name__ == "__main__":
    main()
