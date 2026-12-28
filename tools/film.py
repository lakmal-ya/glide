"""Makes the pictures of tools/pictures.ps1 ready for the README: python tools/film.py <its folder> docs"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image

src, out = Path(sys.argv[1]), Path(sys.argv[2])
out.mkdir(exist_ok=True)

# The panels are in the middle of the screen; around them there is only the background.
for name in ("network", "map", "apps", "settings"):
    im = Image.open(src / f"{name}.png").convert("RGB")
    im.crop((600, 160, 1320, 830)).save(out / f"{name}.png", optimize=True)
for name in ("desktop", "terminal", "files"):
    Image.open(src / f"{name}.png").convert("RGB").save(out / f"{name}.png", optimize=True)

frames = [Image.open(f).convert("RGB") for f in sorted((src / "frames").glob("*.png"))]
some = frames[:: max(1, len(frames) // 12)]
# The large background would take nearly all the colours: each shade counts by the root of its size.
shades, sizes = np.unique(np.concatenate([np.asarray(f).reshape(-1, 3) // 4 for f in some]), axis=0, return_counts=True)
row = np.repeat(shades * 4 + 2, np.ceil(sizes**0.5).astype(int), axis=0).astype(np.uint8)
palette = Image.fromarray(row[None]).quantize(255, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
CLEAR = 255
colours = (palette.getpalette() + [0] * 768)[:765] + [0, 0, 0]

# Only what changed is stored again: small, and the background does not flicker.
images, times, before = [], [], None
for f in frames:
    now = np.asarray(f).astype(np.int16)
    index = np.asarray(f.quantize(palette=palette, dither=Image.Dither.FLOYDSTEINBERG)).copy()
    if before is not None:
        same = np.abs(now - before).max(axis=2) <= 3
        if same.all():
            times[-1] += 83
            continue
        index[same] = CLEAR
        before = np.where(same[..., None], before, now)
    else:
        before = now
    p = Image.fromarray(index, "P")
    p.putpalette(colours)
    images.append(p)
    times.append(83)
times[-1] += 900
images[0].save(out / "glide.gif", save_all=True, append_images=images[1:], duration=times, loop=0, transparency=CLEAR, disposal=1, optimize=False)
print(len(images), "of", len(frames), "pictures,", (out / "glide.gif").stat().st_size // 1024, "KB")
