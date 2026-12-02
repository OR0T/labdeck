#!/usr/bin/env python3
"""Puts the frames the tour left in web/test-results/tour together as the README's pictures."""
import json
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
FRAMES = HERE.parent / "test-results" / "tour"
IMAGES = HERE.parent.parent / "docs" / "images"


def film(name: str, width: int) -> None:
    folder = FRAMES / name
    shown = json.loads((folder / "shown.json").read_text())
    frames, times = [], []
    for file, ms in zip(sorted(folder.glob("*.png")), shown):
        picture = Image.open(file).convert("RGB")
        picture = picture.resize((width, round(picture.height * width / picture.width)), Image.LANCZOS)
        # A frame that shows nothing new only makes the one before it last longer.
        if frames and list(picture.getdata()) == list(frames[-1].getdata()):
            times[-1] += ms
            continue
        frames.append(picture)
        times.append(ms)
    # One palette for the whole film, so colours do not flicker from frame to frame.
    palette = frames[-1].quantize(colors=128, method=Image.MEDIANCUT, dither=Image.NONE)
    frames = [frame.quantize(palette=palette, dither=Image.NONE) for frame in frames]
    out = IMAGES / f"{name}.gif"
    frames[0].save(out, save_all=True, append_images=frames[1:], duration=times, loop=0, optimize=True)
    print(f"{out.name}: {len(frames)} frames, {out.stat().st_size // 1024} KB")


def strip(name: str, height: int, gap: int = 28) -> None:
    shots = [Image.open(file).convert("RGB") for file in sorted((FRAMES / name).glob("[0-9]-*.png"))]
    shots = [shot.resize((round(shot.width * height / shot.height), height), Image.LANCZOS) for shot in shots]
    sheet = Image.new("RGBA", (sum(shot.width for shot in shots) + gap * (len(shots) - 1), height), (0, 0, 0, 0))
    x = 0
    for shot in shots:
        sheet.paste(shot, (x, 0))
        x += shot.width + gap
    out = IMAGES / f"{name}.png"
    sheet.save(out, optimize=True)
    print(f"{out.name}: {sheet.width}x{sheet.height}, {out.stat().st_size // 1024} KB")


if __name__ == "__main__":
    IMAGES.mkdir(parents=True, exist_ok=True)
    film("desktop", 960)
    film("chat", 360)
    film("paper", 960)
    strip("phone", 900)
    sys.exit(0)
