"""What can be reached from somewhere, in pictures and in cells."""

import numpy as np


def spread(start, free):
    """All that is free and connected with where it starts, by sides."""
    out, count = start & free, -1
    while (now := int(out.sum())) != count:
        count = now
        for axis in range(out.ndim):
            for way in (1, -1):
                o, f = (np.moveaxis(a, axis, 0)[::way] for a in (out, free))
                for i in range(1, len(o)):
                    o[i] |= o[i - 1] & f[i]
    return out
