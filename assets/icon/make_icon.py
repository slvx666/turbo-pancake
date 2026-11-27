"""Build the Windows and window icons from the owner-supplied ``source.jpg``.

    python assets/icon/make_icon.py

The artwork is cropped to its non-black bounds, centred on a rounded black tile and
exported as turbo-pancake.ico (16–256 px BMP frames), turbo-pancake-64.png and
turbo-pancake.png. Pillow is the only requirement.
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageOps

HERE = Path(__file__).resolve().parent
CANVAS = 1024
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def draw() -> Image.Image:
    source = Image.open(HERE / "source.jpg").convert("RGB")
    visible = source.convert("L").point(lambda value: 255 if value > 28 else 0)
    bounds = visible.getbbox()
    if bounds is not None:
        source = source.crop(bounds)

    tile = Image.new("RGBA", (CANVAS, CANVAS), (3, 3, 3, 255))
    fitted = ImageOps.contain(
        source,
        (round(CANVAS * 0.92), round(CANVAS * 0.92)),
        Image.Resampling.LANCZOS,
    )
    tile.paste(fitted, ((CANVAS - fitted.width) // 2, (CANVAS - fitted.height) // 2))

    mask = Image.new("L", (CANVAS, CANVAS), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        (4, 4, CANVAS - 4, CANVAS - 4), radius=round(CANVAS * 0.22), fill=255
    )
    icon = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    icon.paste(tile, (0, 0), mask)
    return icon


def main() -> None:
    artwork = draw()
    frames = [artwork.resize((size, size), Image.Resampling.LANCZOS) for size in SIZES]
    frames[-1].save(HERE / "turbo-pancake.png")
    frames[SIZES.index(64)].save(HERE / "turbo-pancake-64.png")
    frames[-1].save(
        HERE / "turbo-pancake.ico",
        sizes=[(size, size) for size in SIZES],
        append_images=frames[:-1],
        bitmap_format="bmp",
    )

    sheet = Image.new("RGBA", (sum(SIZES) + 10 * len(SIZES), 256), (24, 25, 28, 255))
    x = 0
    for frame in frames:
        sheet.paste(frame, (x, 256 - frame.height), frame)
        x += frame.width + 10
    sheet.save(HERE / "preview.png")
    print("wrote", HERE / "turbo-pancake.ico")


if __name__ == "__main__":
    main()
