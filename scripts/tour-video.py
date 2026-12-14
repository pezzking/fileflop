# Puts the stills together as the tour video: a caption above each, crossfades, an end card.
import subprocess, sys
from PIL import Image, ImageDraw, ImageFont
src, out, poster, fonts, icon = sys.argv[1:6]
W, H, FPS, FADE = 1920, 1080, 30, 0.45
BG = (15, 17, 23)
body = lambda s: ImageFont.truetype(f"{fonts}/Manrope-Variable.ttf", s)
head = lambda s: ImageFont.truetype(f"{fonts}/Sora-SemiBold.ttf", s)
def centred(d, y, text, font, fill):
    w = d.textlength(text, font=font); d.text(((W - w) / 2, y), text, font=font, fill=fill)
def scene(name, caption):
    im = Image.new("RGB", (W, H), BG); d = ImageDraw.Draw(im)
    centred(d, 44, caption, body(38), (233, 234, 240))
    shot = Image.open(f"{src}/{name}.png").convert("RGB")
    assert shot.size == (1600, 900), shot.size
    x, y = 160, 136
    d.rounded_rectangle((x - 2, y - 2, x + 1601, y + 901), radius=14, outline=(42, 46, 59), width=2)
    mask = Image.new("L", shot.size, 0); ImageDraw.Draw(mask).rounded_rectangle((0, 0, 1599, 899), radius=12, fill=255)
    im.paste(shot, (x, y), mask)
    return im
def end():
    im = Image.new("RGB", (W, H), BG); d = ImageDraw.Draw(im)
    ic = Image.open(icon).convert("RGBA").resize((176, 176), Image.LANCZOS)
    im.paste(ic, ((W - 176) // 2, 300), ic)
    centred(d, 510, "fileflop", head(84), (233, 234, 240))
    centred(d, 640, "free + open source file manager", body(34), (154, 160, 178))
    centred(d, 690, "one Docker image · your own server", body(30), (154, 160, 178))
    centred(d, 780, "pezzking.github.io/fileflop", body(40), (125, 107, 255))
    return im
plan = [
    ("01", "your files, in the browser, on your own server", 4.2),
    ("02", "folders as a list, tiles or columns", 3.6),
    ("03", "look at a file without opening it", 3.6),
    ("04", "write markdown with a live preview", 3.8),
    ("05", "find words in any text file", 3.4),
    ("06", "a scratchpad that keeps itself", 3.6),
    ("06b", "wrap, text size and a markdown preview", 3.0),
    ("07", "share a pad and type in it together", 3.6),
    ("08", "starred, from every place you can see", 3.6),
    ("09", "search by name, tag and the words inside files", 3.4),
    ("10", "people, groups and sign-in in one panel", 3.8),
    ("11-moss", "17 themes", 1.7), ("11-sand", "17 themes", 1.7), ("11-harbour", "17 themes", 1.7), ("11-fileflop-day", "17 themes", 1.9),
    ("12", "sign-in is always on", 3.2),
]
frames = [(scene(n, c), t) for n, c, t in plan] + [(end(), 4.5)]
frames[0][0].save(poster, quality=88)
ff = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
    "-c:v", "libx264", "-preset", "slow", "-crf", "21", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-an", out], stdin=subprocess.PIPE)
nf = int(FADE * FPS)
for i, (im, t) in enumerate(frames):
    raw = im.tobytes()
    for _ in range(int(t * FPS) - (nf if i + 1 < len(frames) else 0)):
        ff.stdin.write(raw)
    if i + 1 < len(frames):
        nxt = frames[i + 1][0]
        for k in range(1, nf + 1):
            ff.stdin.write(Image.blend(im, nxt, k / (nf + 1)).tobytes())
ff.stdin.close(); sys.exit(ff.wait())
