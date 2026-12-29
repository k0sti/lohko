"""Pictures to shapes with Pixal3D, without its compiled add-ons.

    python generate.py PIXAL3D NAF WEIGHTS NAF.pth OUT PICTURE.png...

A picture must have a clear background. OUT/NAME.npz gets the surface and its coloured cells, in
the picture's own directions: x right, y up, z toward the viewer.
"""
import os
import sys
import time
from pathlib import Path

os.environ.setdefault("PYTORCH_CUDA_ALLOC_CONF", "expandable_segments:True")

import plain
import numpy as np
import torch
from PIL import Image

pixal, naf, weights, naf_weights, out, *pictures = sys.argv[1:]
plain.install()
sys.path[:0] = [pixal, naf]

from src.layers import attentions  # NAF
from src.model.naf import NAF

attentions.CrossAttention.forward = lambda self, q, k, v, image=None, **_: plain.upsample(q, k, v, self.num_heads)

from pixal3d.pipelines import rembg
from pixal3d.pipelines import Pixal3DImageTo3DPipeline
from pixal3d.representations.mesh.base import Mesh
from pixal3d.trainers.flow_matching.mixins.image_conditioned_proj import DinoV3ProjFeatureExtractor

plain.save_memory()
rembg.BiRefNet = lambda **_: None  # pictures come with a clear background
Mesh.fill_holes = lambda self, **_: None  # our cutter closes holes

DINO = "camenduru/dinov3-vitl16-pretrain-lvd1689m"
FOV = float(os.environ.get("FOV", 0.2))  # of the camera, in radians: a photo from a phone has about 1.2


def far(fov, size=512):
    """How far the camera must be for the box to fill the picture; as in Pixal3D's inference.py."""
    f = 16 / np.tan(fov / 2) * size / 32
    return float(f * -0.5 / (0 - size / 2))


def main():
    start = time.time()
    pipe = Pixal3DImageTo3DPipeline.from_pretrained(weights)
    sharp = NAF()
    sharp.load_state_dict(torch.load(naf_weights, map_location="cpu", weights_only=True))
    sharp.eval().requires_grad_(False)
    for name, size, grid, fine in (("ss", 512, 16, None), ("shape_512", 512, 32, 512),
                                   ("shape_1024", 1024, 64, 512), ("tex_1024", 1024, 64, 1024)):
        m = DinoV3ProjFeatureExtractor(DINO, size, grid, fine is not None, fine).eval()
        if fine:
            m.naf_model = sharp
        setattr(pipe, "image_cond_model_" + name, m)
    pipe._device, pipe.low_vram = torch.device("cuda"), True
    print(f"loaded in {time.time() - start:.0f} s", flush=True)
    Path(out).mkdir(parents=True, exist_ok=True)
    for p in map(Path, pictures):
        start = time.time()
        torch.cuda.reset_peak_memory_stats()
        image = pipe.preprocess_image(Image.open(p).convert("RGBA"))
        meshes, (_, _, size) = pipe.run(
            image, dict(camera_angle_x=FOV, distance=far(FOV), mesh_scale=1.0), seed=42, preprocess_image=False,
            return_latent=True, pipeline_type="1024_cascade",
            sparse_structure_sampler_params=dict(steps=12, guidance_strength=7.5, guidance_rescale=.7, rescale_t=5.0),
            shape_slat_sampler_params=dict(steps=12, guidance_strength=7.5, guidance_rescale=.5, rescale_t=3.0),
            tex_slat_sampler_params=dict(steps=12, guidance_strength=1.0, guidance_rescale=0.0, rescale_t=3.0))
        m = meshes[0]
        a = m.attrs.float().clamp(0, 1).mul(255).round().byte().cpu().numpy()
        np.savez(f"{out}/{p.stem}.npz", vertices=m.vertices.cpu().numpy(), faces=m.faces.cpu().numpy(),
                 cells=m.coords.cpu().numpy().astype(np.uint16), colour=a[:, :3], alpha=a[:, 5], size=size)
        image.save(f"{out}/{p.stem}.seen.png")
        print(f"{p.stem}: {len(m.vertices)} corners, {len(m.faces)} triangles, {time.time() - start:.0f} s, "
              f"{torch.cuda.max_memory_allocated() / 2**30:.1f} GB", flush=True)
        del m, meshes
        torch.cuda.empty_cache()


main()
