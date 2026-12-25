"""生成应用图标草稿 assets/tenon.ico：两块木料以燕尾榫咬合。需要 Pillow。"""

from pathlib import Path

from PIL import Image, ImageDraw

SCALE = 4
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def draw(size):
    side = size * SCALE
    image = Image.new("RGBA", (side, side))
    canvas = ImageDraw.Draw(image)

    def points(values):
        return [(x * side / 32, y * side / 32) for x, y in values]

    radius = side * 6 / 32
    canvas.rounded_rectangle((0, 0, side - 1, side - 1), radius, fill="#1F2328")
    canvas.polygon(points([(5, 7), (14, 7), (14, 13), (21, 10), (21, 22), (14, 19), (14, 25), (5, 25)]), fill="#58A6FF")
    canvas.polygon(
        points([(15.5, 7), (27, 7), (27, 25), (15.5, 25), (15.5, 21.3), (22.5, 24), (22.5, 8), (15.5, 10.7)]),
        fill="#E6EDF3",
    )
    return image.resize((size, size), Image.LANCZOS)


images = [draw(size) for size in SIZES]
target = Path(__file__).parent.parent / "assets" / "tenon.ico"
images[-1].save(target, sizes=[(size, size) for size in SIZES], append_images=images[:-1])
images[-1].save(target.with_suffix(".png"))
