"""Paints over pictures with FLUX.2 klein 4B, on this computer."""

import gc, os, threading, time

MODEL = "black-forest-labs/FLUX.2-klein-4B"
MAKER = {"model": MODEL, "licence": "Apache-2.0", "where": "this computer"}
SIZE = 1280, 720
STEPS = 4
KEEP = ("Keep everything else exactly as it is: the same camera, land, light and time of day. "
        "What is new is made of small cubic voxels with flat colours, in the same style as the rest of the picture.")
_all = None
_lock = threading.Lock()


def _pipelines():
    global _all
    if _all is None:
        import torch
        from diffusers import Flux2KleinInpaintPipeline, Flux2KleinPipeline
        if not torch.cuda.is_available():
            raise RuntimeError("There is no graphics card that PyTorch can use. On NixOS, start it with `just studio`.")
        whole = Flux2KleinPipeline.from_pretrained(MODEL, torch_dtype=torch.bfloat16)
        part = Flux2KleinInpaintPipeline(**whole.components)
        # One part at a time is on the card.
        whole.enable_model_cpu_offload()
        _all = whole, part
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
    With a mask, only its white part changes. Gives the picture, the whole prompt and the seconds."""
    import torch
    from PIL import Image, ImageFilter
    with _lock:
        whole, part = _pipelines()
        begun = time.time()
        prompt = f"{words.strip().rstrip('.')}. {KEEP}"
        chance = torch.Generator("cpu").manual_seed(seed)
        sources = [s.convert("RGB").resize(SIZE, Image.LANCZOS) for s in sources]
        how = dict(prompt=prompt, height=SIZE[1], width=SIZE[0], num_inference_steps=STEPS, guidance_scale=1.0, generator=chance)
        out = whole(image=sources if len(sources) > 1 else sources[0], **how).images[0]
        if mask is not None:
            soft = mask.convert("L").resize(SIZE).filter(ImageFilter.GaussianBlur(6))
            out = Image.composite(out, sources[0], soft)
        return out, prompt, round(time.time() - begun, 1)
