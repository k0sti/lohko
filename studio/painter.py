"""Paints over pictures with FLUX.2 klein 4B, on this computer."""

import gc, threading, time

MODEL = "black-forest-labs/FLUX.2-klein-4B"
MAKER = {"model": MODEL, "licence": "Apache-2.0", "where": "this computer"}
SIZE = 1280, 720
STEPS = 4
KEEP = ("Keep everything else exactly as it is: the same camera, land, light and time of day. "
        "What is new is made of small cubic voxels with flat colours, in the same style as the rest of the picture.")
WHERE = " It is exactly where the pink area is, and as large as it. Nothing pink is left."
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
