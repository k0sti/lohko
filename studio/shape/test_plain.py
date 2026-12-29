"""The plain versions against dense or slow ones. Run: python test_plain.py"""
import torch
import torch.nn.functional as F
import plain

torch.manual_seed(1)


def conv():
    for kernel, dilation in (((3, 3, 3), (1, 1, 1)), ((3, 1, 5), (2, 1, 1))):
        full = torch.rand(2, 12, 11, 10) < .3
        coords = full.nonzero().int()
        coords = coords[torch.randperm(len(coords))]
        x = torch.randn(len(coords), 5, dtype=torch.float64)
        w, b = torch.randn(7, *kernel, 5, dtype=torch.float64), torch.randn(7, dtype=torch.float64)
        dense = torch.zeros(2, 12, 11, 10, 5, dtype=torch.float64)
        c = coords.long().T
        dense[tuple(c)] = x
        want = F.conv3d(dense.permute(0, 4, 1, 2, 3), w.permute(0, 4, 1, 2, 3), b, dilation=dilation,
                        padding=[k // 2 * d for k, d in zip(kernel, dilation)]).permute(0, 2, 3, 4, 1)[tuple(c)]
        plain.BUDGET = 9000  # many small pieces
        got, near = plain.sparse_submanifold_conv3d(x, coords, None, w, b, None, dilation)
        again, _ = plain.sparse_submanifold_conv3d(x, coords, None, w, b, near, dilation)
        assert torch.allclose(got, want) and torch.equal(got, again)


def attention():
    # As natten says it: dilated windows over k and v made large, moved inward at the borders.
    H, W, h, w, n = 22, 30, 11, 10, 2
    q, k, v = torch.randn(1, 8, H, W).double(), torch.randn(1, 8, h, w).double(), torch.randn(1, 6, h, w).double()
    K, V = (F.interpolate(t, size=(H, W), mode="nearest-exact") for t in (k, v))
    def window(i, size, d):
        return [min(max(i // d - 4, 0), size // d - 9) * d + i % d + t * d for t in range(9)]
    want = torch.empty(1, 6, H, W).double()
    for y in range(H):
        for x in range(W):
            r, c = window(y, H, H // h), window(x, W, W // w)
            for m in range(n):
                kk, vv = K[0, m * 4:m * 4 + 4][:, r][:, :, c].reshape(4, -1), V[0, m * 3:m * 3 + 3][:, r][:, :, c].reshape(3, -1)
                want[0, m * 3:m * 3 + 3, y, x] = vv @ (q[0, m * 4:m * 4 + 4, y, x] @ kk / 2).softmax(-1)
    assert torch.allclose(plain.upsample(q, k, v, n), want)


def mesh():
    # A full ball: each edge between a full and an empty point is crossed. The surface must close.
    s = 24
    g = torch.stack(torch.meshgrid(*[torch.arange(s + 1)] * 3, indexing="ij"), -1).float()
    full = (g - s / 2).norm(dim=-1) < 8.3
    flags = torch.zeros(s + 1, s + 1, s + 1, 3, dtype=torch.bool)
    cross = [torch.zeros_like(full) for _ in range(3)]
    for a in range(3):
        cross[a].narrow(a, 0, s)[:] = full.narrow(a, 0, s) != full.narrow(a, 1, s)
    # The corners say that a cell's edge is the one shared with its neighbours upward.
    used = torch.zeros(s + 1, s + 1, s + 1, dtype=torch.bool)
    for a in range(3):
        at = cross[a].nonzero()
        for step in plain.CORNERS[a]:
            p = at - torch.tensor([1, 1, 1]) + torch.tensor([int(i == a) for i in range(3)]) + torch.tensor(step)
            used[tuple(p.T)] = True
        first = at - torch.tensor([1, 1, 1]) + torch.tensor([int(i == a) for i in range(3)])
        flags[(*first.T, torch.full((len(first),), a))] = True
    coords = used.nonzero().int()
    f = flags[tuple(coords.long().T)]
    v, t = plain.flexible_dual_grid_to_mesh(coords, torch.full((len(coords), 3), .5), f, torch.rand(len(coords), 1),
                                            [[0, 0, 0], [s, s, s]], s)
    edges = torch.cat([t[:, [0, 1]], t[:, [1, 2]], t[:, [2, 0]]]).sort(1).values
    assert (edges.unique(dim=0, return_counts=True)[1] == 2).all(), "the ball has a hole"
    assert abs((v - s / 2).norm(dim=1).mean() - 8.3) < .4


for test in (conv, attention, mesh):
    test()
    print("passes:", test.__name__)
