"""Paints over pictures with FLUX.2 klein 4B, on this computer."""

import fcntl, gc, os, re, tempfile, threading, time
from pathlib import Path

MODEL = "black-forest-labs/FLUX.2-klein-4B"
MAKER = {"model": MODEL, "licence": "Apache-2.0", "where": "this computer"}
SIZE = 1280, 720
STEPS = 4
KEEP = ("Keep everything else exactly as it is: the same camera, land, light and time of day. "
        "What is new is made of small cubic voxels with flat colours, in the same style as the rest of the picture.")
WHERE = " It is exactly where the pink area is, and as large as it. Nothing pink is left."
BACKS = {"magenta": (255, 0, 255), "bright green": (0, 255, 0), "bright blue": (0, 0, 255)}
# Of a thing alone, how much of the height or the width it fills.
FILL = 0.8
# How a thing alone is painted. `simple` is for making models of it: bricks in a picture would be taken for its shape,
# and what is as thin as a rope falls apart in cells. `real` is to teach from.
AWAY = "Remove everything around it: no hills, no grass, no sky. "
STYLES = {
    "simple": ("Studio render of a simple wooden toy: {words}. ",
               AWAY + "Keep its form, parts, proportions and colours, but make it simpler. ",
               "It is a clean 3D model with smooth, plain surfaces, thick simple parts, crisp edges and flat matt colours, without texture, ropes, bricks, blocks or small details. Flat, even light from all sides, as in a catalogue: no shading, no shadows, no reflections, and no light or tint from the background on it. It is painted in full, natural colours. {matter}It is whole and centred"),
    "voxels": ("Product photo of a voxel model: {words}. ", AWAY + "Keep the thing itself the same. ",
               "It is made of small cubic voxels with flat colours, whole and centred"),
    "real": ("Photo of {words}, the real thing. ",
             AWAY + "Keep its form, parts, proportions and colours, but show it as the real thing that this simple model stands for. ",
             "Its surfaces are what they are in the world, such as smooth planks, cloth, metal, plaster or stone. It is whole and centred")}
ALONE = ("{first}{source}It stands upright on flat ground, complete, with nothing under it and nothing hanging below. "
         "Replace the whole background and the ground with one flat, solid {back} colour that fills the picture from edge to edge, without a shadow. The background is a flat backdrop added afterwards and throws no light on the thing. "
         "{style}, and fills most of the picture with a little empty {back} on all sides. "
         "It is turned so that its front corner is seen, from a little above, with a long lens.")
# Programs take turns with the card by a lock on this file. The painter has it for as long as its model is loaded, as
# makers of shapes don't fit beside it.
CARD = Path(tempfile.gettempdir()) / f"lohko-card-{os.getuid()}"
_all = _card = None
_lock = threading.Lock()


def take_card():
    """Waits until the card is free. Closing the file gives it back, as does the end of the program."""
    file = open(CARD, "a")
    fcntl.flock(file, fcntl.LOCK_EX)
    return file


def _read():
    """Reads the files of the model once from end to end. After that they are in the memory that the
    system lends, and else each part would come in small pieces, which takes minutes on a busy disk."""
    from pathlib import Path
    from huggingface_hub import snapshot_download
    at = snapshot_download(MODEL, ignore_patterns=["flux-2-klein-4b.safetensors", "*.jpg"])
    for path in Path(at).rglob("*.safetensors"):
        with open(path, "rb", buffering=0) as file:
            while file.read(1 << 24):
                pass
    return at


def _pipeline():
    global _all, _card
    if _all is None:
        import torch
        from diffusers import Flux2KleinPipeline
        if not torch.cuda.is_available():
            raise RuntimeError("There is no graphics card that PyTorch can use. On NixOS, start it with `just studio`.")
        card = take_card()
        try:
            loaded = Flux2KleinPipeline.from_pretrained(_read(), dtype=torch.bfloat16)
            # One part at a time is on the card.
            loaded.enable_model_cpu_offload()
        except BaseException:
            card.close()
            raise
        _all, _card = loaded, card
    return _all


def free():
    """Gives the memory back."""
    global _all, _card
    with _lock:
        if _all is None:
            return
        _all = None
        gc.collect()
        import torch
        torch.cuda.empty_cache()
        _card.close()
        _card = None


def key(image):
    """Makes a picture clear where it has the hue of its edges, and takes that colour out of what is half
    clear. The painter doesn't meet the colour that it was told, and shades it: a shadow is the same
    hue, only darker."""
    import numpy as np
    from PIL import Image, ImageFilter
    from spread import spread
    pixels = np.asarray(image.convert("RGB")).astype(np.float32)
    edge = np.concatenate([part.reshape(-1, 3) for part in (pixels[:8], pixels[-8:], pixels[:, :8], pixels[:, -8:])])
    long = lambda p: np.maximum(np.linalg.norm(p, axis=-1, keepdims=True), 1)
    own = np.median(edge / long(edge), axis=0)
    own /= np.linalg.norm(own)
    away = lambda p: np.degrees(np.arccos(np.clip((p / long(p)) @ own, -1, 1)))
    if own.max() - own.min() < 0.5 or np.percentile(away(edge), 95) > 10:
        raise RuntimeError("The painter gave no plain background. Try again.")
    bright = long(pixels)[..., 0] / np.median(long(edge))
    angle = away(pixels)
    start = np.zeros(angle.shape, dtype=bool)
    start[[0, -1]] = start[:, [0, -1]] = True
    # From the edges on also shadows count. Within the thing only what is just like the background is a hole.
    # A shadow on the ground is darker, up to nearly black, and may lean to a hue beside it, but keeps the full colour.
    # Dark and grey parts of a thing only lean to that of the background.
    top, least = pixels.max(axis=2), pixels.min(axis=2)
    full = (top - least) / np.maximum(top, 1)
    edges = spread(start, (angle < 10) & (bright > 0.45))
    rows = np.flatnonzero((~edges).any(axis=1))
    ground = np.zeros_like(edges)
    if len(rows):
        ground[int(rows[0] + 0.7 * (rows[-1] - rows[0])):] = True
    shade = ground & (angle < 18) & (full > 0.8) & (bright > 0.04)
    # Nothing of the thing is below its shadow: a dark hoop near the foot of a barrel is not one.
    rest = ~(edges | shade)
    shade &= np.cumsum(rest[::-1], axis=0)[::-1] < 4
    clear = spread(start, edges | shade)
    holes = (angle < 8) & (bright > 0.6)
    # Of some size: 3 pixels across, as between ropes.
    whole = np.asarray(Image.fromarray(holes).convert("L").filter(ImageFilter.MinFilter(3))) > 0
    clear |= spread(whole, holes)
    # The rim of a shadow is left as a line of its own. Loose parts that are nowhere 9 pixels thick go.
    thick = np.asarray(Image.fromarray(~clear).convert("L").filter(ImageFilter.MinFilter(9))) > 0
    clear = ~spread(thick, ~clear)
    # One pixel on each side of the outline is half clear, and gives the colour of the background back.
    soft = np.asarray(Image.fromarray((~clear * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1)), dtype=np.float32) / 255
    share = np.clip(soft * 2 - 1, 0, 1)[..., None]
    behind = own * np.median(long(edge))
    mixed = (share > 0) & (share < 1)
    pure = np.where(mixed, (pixels - (1 - share) * behind) / np.maximum(share, 0.3), pixels) * (share > 0)
    pure = without_light(np.clip(pure, 0, 255), own, share[..., 0] > 0)
    return Image.fromarray(np.concatenate([np.clip(pure, 0, 255), share * 255], axis=2).round().astype(np.uint8), "RGBA")


def without_light(pixels, own, thing):
    """Takes away the light that the background throws on a thing: grey stone gets blue below, and brown wood mauve.
    The background is chosen to be unlike the thing, so what has its hue gets grey, and weak colours in the shade get
    the hue that such colours have where the thing is well lit."""
    import numpy as np
    grey = pixels.mean(axis=2, keepdims=True)
    tint = pixels - grey
    way = (own - own.mean()) / np.linalg.norm(own - own.mean())
    other = np.cross(way, np.ones(3) / np.sqrt(3))
    along, across = tint @ way, tint @ other
    like = along / np.maximum(np.linalg.norm(tint, axis=2), 1e-6)
    top = pixels.max(axis=2)
    weak = np.clip((0.55 - (top - pixels.min(axis=2)) / np.maximum(top, 1)) / 0.15, 0, 1)
    # Two sides of the background's hue: for blue these are reds and browns, and greens.
    for side in (1, -1):
        some = thing & (across * side > 15)
        if some.sum() < 200:
            continue
        lit = some & (grey[..., 0] >= np.percentile(grey[..., 0][some], 50))
        right = np.median(along[lit] / np.abs(across[lit])) * np.abs(across)
        along = np.where((across * side > 0) & (along > right), along + weak * (right - along), along)
    stay = 1 - np.clip((like - 0.8) / 0.12, 0, 1)
    along, across = along * stay, across * stay
    return grey + along[..., None] * way + across[..., None] * other


def fit(image):
    """Makes a thing with a clear background as large as it should be, in the middle."""
    from PIL import Image
    box = image.getchannel("A").point(lambda n: 255 * (n > 40)).getbbox()
    if not box or min(box[:2]) < 3 or max(box[2:]) > image.width - 3:
        raise RuntimeError("The painter gave no whole thing. Try again.")
    share = max(box[2] - box[0], box[3] - box[1]) / image.width
    if share >= FILL * 0.95:
        return image
    # Colours of clear pixels don't come along.
    thing = image.crop(box).convert("RGBa")
    thing = thing.resize([round(n * FILL / share) for n in thing.size], Image.LANCZOS).convert("RGBA")
    out = Image.new("RGBA", image.size)
    out.paste(thing, [(a - b) // 2 for a, b in zip(out.size, thing.size)])
    return out


def backdrop(thing):
    """The colour whose hue is least like that of anything in the middle of a picture."""
    import numpy as np
    w, h = thing.size
    pixels = np.asarray(thing.convert("RGB").crop((w // 5, h // 5, w - w // 5, h - h // 5)).resize((64, 64))).reshape(-1, 3).astype(np.float32) + 1
    pixels /= np.linalg.norm(pixels, axis=1, keepdims=True)
    like = lambda c: np.percentile(pixels @ (np.array(c) / np.linalg.norm(c)), 95)
    return min(BACKS, key=lambda name: like(BACKS[name]))


def matter(words):
    """What the colours of its matter are, or wood without a colour of its own comes out white. Matter that the words
    don't name would come into the picture."""
    words = words.lower()
    return "".join(says for named, says in (
        (r"wood|wooden|timber|planks?|boards?|logs?", "Bare wood is warm brown. "),
        (r"stones?|rocks?|boulders?", "Bare stone is grey. "),
        (r"iron|metal|steel", "Bare metal is dark grey. ")) if re.search(rf"\b({named})\b", words))


def backdrop_for(words):
    """Blue is rare in things, and so the usual background, but not for a blue thing."""
    return "magenta" if re.search(r"\b(blue|turquoise|teal|cyan|navy)\b", words.lower()) else "bright blue"


def alone(words, thing, seed, back=None, style="simple"):
    """One thing by itself, whole and evenly lit, after a picture of it or from words alone. Gives the picture, the same with a clear background,
    the whole prompt, the background and the seconds."""
    import torch
    from PIL import Image
    with _lock:
        pipeline = _pipeline()
        begun = time.time()
        name = back or (backdrop(thing) if thing else backdrop_for(words))
        first, source_, how = STYLES[style]
        prompt = ALONE.format(first=first.format(words=words.strip().rstrip(".")), style=how.format(matter=matter(words)), back=name, source=source_ if thing else "")
        source = {}
        if thing:
            small = thing.convert("RGB")
            small.thumbnail((720, 720), Image.LANCZOS)
            source["image"] = small.resize([n // 16 * 16 for n in small.size])
        out = pipeline(**source, prompt=prompt, height=1024, width=1024, num_inference_steps=STEPS,
                       guidance_scale=1.0, generator=torch.Generator("cpu").manual_seed(seed)).images[0]
        return out, fit(key(out)), prompt, name, round(time.time() - begun, 1)


def paint(words, sources, seed, mask=None):
    """`sources` are pictures: the first is what is painted over, and others are looked at too.
    What is white in a mask is where the new thing comes. The painter is shown it in pink: when only
    that part was painted, things were cut off at its edge and had no shadows.
    Gives the picture, the whole prompt and the seconds."""
    import torch
    from PIL import Image
    with _lock:
        pipeline = _pipeline()
        begun = time.time()
        where = ""
        sources = [s.convert("RGB").resize(SIZE, Image.LANCZOS) for s in sources]
        if mask is not None:
            pink = Image.blend(sources[0], Image.new("RGB", SIZE, "#ff00ff"), 0.75)
            sources[0] = Image.composite(pink, sources[0], mask.convert("L").resize(SIZE))
            where = WHERE
        prompt = f"{words.strip().rstrip('.')}.{where} {KEEP}"
        out = pipeline(image=sources if len(sources) > 1 else sources[0], prompt=prompt, height=SIZE[1], width=SIZE[0], num_inference_steps=STEPS,
                       guidance_scale=1.0, generator=torch.Generator("cpu").manual_seed(seed)).images[0]
        return out, prompt, round(time.time() - begun, 1)
