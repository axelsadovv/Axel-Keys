import numpy as np
import torch
import torch.nn.functional as F

from .runtime import autocast


@torch.no_grad()
def evaluate(model, held, args) -> tuple[dict[str, float], int]:
    device = model.bias.device
    model.eval()
    scores = {}
    count = 0
    for n, m in held:
        k = min((len(m) - 1) // args.ctx, args.eval_windows)
        if k < 1:
            continue
        x = torch.from_numpy(
            np.stack(
                [m[i * args.ctx : (i + 1) * args.ctx + 1] for i in range(k)]
            ).astype(np.int64)
        ).to(device)
        tot = c = 0
        for xb in x.split(8):
            with autocast(device):
                h = model(xb[:, :-1])
            h = h.float().reshape(-1, args.d)
            y = xb[:, 1:].reshape(-1)
            for hh, yy in zip(h.split(256), y.split(256)):
                tot += F.cross_entropy(
                    hh @ model.emb.weight.T + model.bias, yy, reduction="sum"
                ).item()
                c += len(yy)
        scores[n] = tot / c
        count += c
    model.train()
    return scores, count
