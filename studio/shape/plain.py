"""Pixal3D's CUDA add-ons, written in plain PyTorch.

Pixal3D asks for cumesh, o_voxel, flex_gemm and natten, which must be compiled for one CUDA and
one torch. To make a shape only four things of them are used, and they are short. Import this
file before `pixal3d`.
"""
import os
import sys
import types

import torch
import torch.nn.functional as F

os.environ.setdefault("ATTN_BACKEND", "sdpa")
os.environ.setdefault("SPARSE_CONV_BACKEND", "flex_gemm")

BUDGET = 256 << 20  # bytes gathered at a time


def keys(c):
    """One whole number for each (batch, x, y, z). Places from -8 are allowed."""
    c = c.long() + 8
    return ((c[..., 0] << 48) | (c[..., 1] << 32) | (c[..., 2] << 16) | c[..., 3])


class Index:
    """Finds the row of a cell; `len(cells)` when there is no such cell."""

    def __init__(self, coords):
        self.sorted, self.order = keys(coords).sort()

    def __call__(self, coords):
        k, n = keys(coords), len(self.sorted)
        at = torch.searchsorted(self.sorted, k).clamp_(max=n - 1)
        return torch.where(self.sorted[at] == k, self.order[at], n).int()


def neighbours(coords, kernel, dilation):
    index = Index(coords)
    axes = [torch.arange(-(k // 2), k - k // 2, device=coords.device) * d for k, d in zip(kernel, dilation)]
    steps = torch.stack(torch.meshgrid(*axes, indexing="ij"), -1).reshape(-1, 3)
    steps = F.pad(steps, (1, 0))
    return torch.stack([index(coords + s) for s in steps], 1)  # cells x kernel


def sparse_submanifold_conv3d(feats, coords, shape, weight, bias=None, neighbor_cache=None, dilation=(1, 1, 1)):
    """A convolution at the cells that exist; cells that do not exist count as zero."""
    out, *kernel, into = weight.shape
    if neighbor_cache is None:
        neighbor_cache = neighbours(coords, kernel, dilation)
    x = torch.cat([feats, feats.new_zeros(1, into)])
    w = weight.reshape(out, -1).to(feats.dtype)
    b = None if bias is None else bias.to(feats.dtype)
    size = max(1, BUDGET // (w.shape[1] * feats.element_size()))
    done = feats.new_empty(len(neighbor_cache), out)
    for n, d in zip(neighbor_cache.split(size), done.split(size)):
        d.copy_(F.linear(x[n.long()].reshape(len(n), -1), w, b))
    return done, neighbor_cache


def in_parts(forward, rows=1 << 18):
    """A layer that looks at each row alone, given some rows at a time: the same answer in less memory."""
    def run(self, x):
        if x.dim() != 2 or len(x) <= rows:
            return forward(self, x)
        done = None
        for i in range(0, len(x), rows):
            y = forward(self, x[i:i + rows])
            if done is None:
                done = y.new_empty(len(x), y.shape[1])
            done[i:i + rows] = y
        return done
    return run


def save_memory():
    """Shapes with much surface do not fit in 16 GB otherwise. Call after pixal3d can be imported."""
    from pixal3d.models.sc_vaes import sparse_unet_vae as vae
    from pixal3d.modules.norm import LayerNorm32
    LayerNorm32.forward = in_parts(LayerNorm32.forward)

    def block(self, x):
        h = self.conv(x)
        h = h.replace(self.norm(h.feats))
        h = h.replace(in_parts(lambda m, y: m(y))(self.mlp, h.feats))
        return h + x
    vae.SparseConvNeXtBlock3d._forward = block


CORNERS = [
    [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
    [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
    [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]],
]


def flexible_dual_grid_to_mesh(coords, dual_vertices, intersected_flag, split_weight, aabb, grid_size, train=False):
    """One corner in each cell; one square around each edge that the surface crosses."""
    assert not train
    aabb = torch.as_tensor(aabb, dtype=torch.float32, device=coords.device)
    vertices = (coords.float() + dual_vertices.float()) * ((aabb[1] - aabb[0]) / grid_size) + aabb[0]
    corners = torch.tensor(CORNERS, device=coords.device)
    around = (coords.reshape(-1, 1, 1, 3) + corners)[intersected_flag]
    quads = Index(F.pad(coords, (1, 0)))(F.pad(around, (1, 0))).long()
    quads = quads[(quads < len(coords)).all(1)]
    w = split_weight.float()[quads].reshape(-1, 4)
    first = (w[:, 0] * w[:, 2] > w[:, 1] * w[:, 3])[:, None]
    faces = torch.where(first, quads[:, [0, 1, 2, 0, 2, 3]], quads[:, [0, 1, 3, 3, 1, 2]])
    return vertices, faces.reshape(-1, 3)


def upsample(q, k, v, heads, reach=9):
    """NAF's attention: q is fine (b, d, H, W), k and v are coarse (b, d, h, w).

    All fine places in one coarse patch look at the same reach x reach patches, which are moved
    inward at the borders. natten finds the same ones by dilation over a copy of k and v made large.
    """
    b, dk, H, W = q.shape
    dv, h, w = v.shape[1:]
    assert b == 1 and H % h == 0 and W % w == 0 and min(h, w) >= reach
    sy, sx = H // h, W // w
    rows = (torch.arange(h, device=q.device) - reach // 2).clamp(0, h - reach)[:, None] + torch.arange(reach, device=q.device)
    cols = (torch.arange(w, device=q.device) - reach // 2).clamp(0, w - reach)[:, None] + torch.arange(reach, device=q.device)
    out = q.new_empty(1, dv, H, W)
    for y in range(h):
        near = (rows[y][None, :, None] * w + cols[:, None, :]).reshape(w, -1)  # patch x reach²
        kk = k[0].reshape(heads, dk // heads, -1)[:, :, near].permute(2, 0, 1, 3)  # w n d reach²
        vv = v[0].reshape(heads, dv // heads, -1)[:, :, near].permute(2, 0, 3, 1).to(q.dtype)
        qq = q[0, :, y * sy:(y + 1) * sy].reshape(heads, dk // heads, sy, w, sx).permute(3, 0, 2, 4, 1).reshape(w, heads, sy * sx, -1)
        a = (qq @ kk.to(q.dtype) * (dk // heads) ** -0.5).softmax(-1)
        o = (a @ vv).reshape(w, heads, sy, sx, -1).permute(1, 4, 2, 0, 3)
        out[0, :, y * sy:(y + 1) * sy] = o.reshape(dv, sy, W)
    return out


def module(name, **what):
    m = types.ModuleType(name)
    m.__dict__.update(what)
    m.__path__ = []
    sys.modules[name] = m
    if "." in name:
        parent, child = name.rsplit(".", 1)
        setattr(sys.modules[parent], child, m)
    return m


def not_here(*a, **k):
    raise NotImplementedError("left out on purpose: only shapes are made here")


def install():
    import transformers.utils  # noqa: F401  looks for natten itself, and must not find ours
    nothing = lambda *a, **k: None
    module("cumesh", CuMesh=not_here)
    module("o_voxel")
    module("o_voxel.convert", flexible_dual_grid_to_mesh=flexible_dual_grid_to_mesh)
    module("flex_gemm")
    module("flex_gemm.ops")
    module("flex_gemm.ops.spconv", sparse_submanifold_conv3d=sparse_submanifold_conv3d,
           set_algorithm=nothing, set_hashmap_ratio=nothing)
    module("flex_gemm.ops.grid_sample", grid_sample_3d=not_here)
    module("natten", na2d=not_here)
