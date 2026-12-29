"""Paints over pictures with FLUX.2 klein 4B, on this computer."""

import gc, threading, time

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
# For games a thing alone is made of voxels. To teach from it is painted as the real thing (`real`), since bricks
# in the picture would be taken for its shape.
FROM = {False: "Remove everything around it: no hills, no grass, no sky. Keep the thing itself the same. ",
        True: "Remove everything around it: no hills, no grass, no sky. Keep its form, parts, proportions and colours, but show it as the real thing that this simple model stands for. "}
STYLE = {False: ("Product photo of a voxel model: {words}. ", "It is made of small cubic voxels with flat colours, whole and centred"),
         True: ("Photo of {words}, the real thing. ", "Its surfaces are what they are in the world, such as smooth planks, cloth, metal, plaster or stone. It is whole and centred")}
ALONE = ("{first}{source}It stands upright on flat ground, complete, with nothing under it and nothing hanging below. "
         "Replace the whole background and the ground with one flat, solid {back} colour that fills the picture from edge to edge, without a shadow. "
         "{style}, and fills most of the picture with a little empty {back} on all sides. "
         "It is turned so that its front corner is seen, from a little above, with a long lens.")
_all = None
_lock = threading.Lock()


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
    global _all
    if _all is None:
        import torch
        from diffusers import Flux2KleinPipeline
        if not torch.cuda.is_available():
            raise RuntimeError("There is no graphics card that PyTorch can use. On NixOS, start it with `just studio`.")
        at = _read()
        _all = Flux2KleinPipeline.from_pretrained(at, dtype=torch.bfloat16)
        # One part at a time is on the card.
        _all.enable_model_cpu_offload()
    return _all


def free():
    """Gives the memory back."""
    global _all
    with _lock:
        if _all is None:
            return
        _all = None
        gc.collect()
        import torch
        torch.cuda.empty_cache()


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
    clear = spread(start, (angle < 10) & (bright > 0.25))
    holes = (angle < 8) & (bright > 0.6)
    # Of some size: 3 pixels across, as between ropes.
    whole = np.asarray(Image.fromarray(holes).convert("L").filter(ImageFilter.MinFilter(3))) > 0
    clear |= spread(whole, holes)
    # One pixel on each side of the outline is half clear, and gives the colour of the background back.
    soft = np.asarray(Image.fromarray((~clear * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1)), dtype=np.float32) / 255
    share = np.clip(soft * 2 - 1, 0, 1)[..., None]
    behind = own * np.median(long(edge))
    mixed = (share > 0) & (share < 1)
    pure = np.where(mixed, (pixels - (1 - share) * behind) / np.maximum(share, 0.3), pixels) * (share > 0)
    return Image.fromarray(np.concatenate([np.clip(pure, 0, 255), share * 255], axis=2).round().astype(np.uint8), "RGBA")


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


def alone(words, thing, seed, back=None, real=False):
    """One thing by itself, whole and evenly lit, after a picture of it or from words alone. Gives the picture, the same with a clear background,
    the whole prompt, the background and the seconds."""
    import torch
    from PIL import Image
    with _lock:
        pipeline = _pipeline()
        begun = time.time()
        name = back or (backdrop(thing) if thing else "bright blue")
        first, style = STYLE[real]
        prompt = ALONE.format(first=first.format(words=words.strip().rstrip(".")), style=style, back=name, source=FROM[real] if thing else "")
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
