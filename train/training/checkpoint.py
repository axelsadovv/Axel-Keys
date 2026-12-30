import hashlib
import math
import os
from copy import copy
from pathlib import Path

import numpy as np
import torch

from .config import FIRST_WORD


def build_model(args, vocab_size, saved_cfg=None):
    """The chosen architecture, and the weights of --start (None without it)."""
    args = copy(args)  # Keep the original CLI options for resume checks.
    if args.swiglu_rope:
        from model_rope import WordLM
    else:
        from model import WordLM
    if saved_cfg:
        return WordLM(**saved_cfg), None
    old, options = None, {}
    if args.start:
        ck = torch.load(args.start, map_location="cpu")
        cfg, old = ck["cfg"], ck["model"]
        if ("rope_theta" in cfg) != args.swiglu_rope:
            raise SystemExit(
                "checkpoint architecture does not match --swiglu-rope setting"
            )
        if args.swiglu_rope:
            # Earlier RoPE checkpoints used one KV head per query head.
            saved_kv = cfg.get("kv_heads", cfg["heads"])
            if args.heads != cfg["heads"] or args.kv_heads not in (None, saved_kv):
                raise SystemExit("attention heads do not match the checkpoint")
            args.kv_heads = saved_kv
            options["rope_theta"] = cfg["rope_theta"]
            if args.qk_norm is None:
                args.qk_norm = cfg.get("qk_norm", False)
    if args.kv_heads is not None:
        options["kv_heads"] = args.kv_heads
    if args.qk_norm is not None:
        options["qk_norm"] = args.qk_norm
    model = WordLM(
        vocab_size, args.d, args.layers, args.heads, args.ff, args.ctx, **options
    )
    return model, old


def restore(model, old, args, counts):
    device = model.bias.device
    n = old["emb.weight"].shape[0]
    with torch.no_grad():
        for k, p in model.named_parameters():
            if k in ("emb.weight", "bias"):
                p[:n] = old[k].float().to(device)
            elif k == "pos":  # a longer context: the new places start at zero
                c = min(len(p), len(old[k]))
                p.zero_()
                p[:c] = old[k][:c].float().to(device)
            elif k in old:
                p.copy_(
                    old[k].float().to(device)
                )  # extra layers begin as "change nothing"
        if args.donors:
            # How biased a word is follows from how common it is.
            lc = np.log(counts[: n - FIRST_WORD] + 1)
            some = slice(4096, None)
            slope, level = np.polyfit(
                lc[some], old["bias"][FIRST_WORD:].float().numpy()[some], 1
            )
            print("bias", slope, level)
            with open(args.vocab, encoding="utf-8") as vocab:
                ids = {
                    line.split("\t")[0]: FIRST_WORD + i for i, line in enumerate(vocab)
                }
            with open(args.donors, encoding="utf-8") as donors:
                for line in donors:
                    word, d = line.rstrip("\n").split("\t")
                    d = [ids[x] for x in d.split()]
                    v = model.emb.weight[d].mean(0)
                    model.emb.weight[ids[word]] = (
                        v + torch.randn_like(v) * v.std() * 0.15
                    )
                    model.bias[ids[word]] = (
                        slope * math.log(counts[ids[word] - FIRST_WORD] + 1) + level
                    )


def dataset_id(args) -> dict:
    """Check vocabulary order and shard metadata without rereading huge corpora."""
    return {
        "vocab": hashlib.sha256(Path(args.vocab).read_bytes()).hexdigest(),
        "tokens": {
            path.name: (path.stat().st_size, path.stat().st_mtime_ns)
            for path in Path(args.tokens).glob("*.u32")
        },
    }


def training_options(args) -> dict:
    ignored = {
        "resume",
        "start",
        "donors",
        "out",
        "tokens",
        "vocab",
        "device",
        "log_every",
        "save_every",
        "loud",
    }
    return {key: value for key, value in vars(args).items() if key not in ignored}


def load_run(args, device) -> dict | None:
    path = Path(args.out) / "resume.pt"
    if not args.resume:
        return None
    if not path.exists():
        raise SystemExit(f"Missing training state: {path}")
    state = torch.load(path, map_location="cpu", weights_only=True)
    if state["device"] != device.type or state["data"] != dataset_id(args):
        raise SystemExit(
            "Device, vocabulary or token files changed since the checkpoint"
        )
    changed = [
        key
        for key, value in training_options(args).items()
        if state["options"].get(key) != value
    ]
    if changed:
        raise SystemExit("Restore the original training options: " + ", ".join(changed))
    return state


def atomic_save(payload: dict, path: Path) -> None:
    temporary = path.with_suffix(".tmp")
    torch.save(payload, temporary)
    os.replace(temporary, path)


def save_weights(model, path: Path) -> None:
    """Keep the original compact format for --start and existing tools."""
    weights = {k: v.half().cpu() for k, v in model.state_dict().items()}
    atomic_save({"cfg": model.cfg, "model": weights}, path)


def save_run(model, optimizer, scaler, batches, plan, metrics) -> None:
    """Training needs full precision weights, Adam moments and all random streams."""
    args = batches.args
    device = model.bias.device
    state = {
        "cfg": model.cfg,
        "model": model.state_dict(),
        "optimizer": optimizer.state_dict(),
        "scaler": scaler.state_dict(),
        "device": device.type,
        "options": training_options(args),
        "data": metrics.data,
        "schedule": vars(plan),
        "metrics": metrics.state_dict(),
        "batches": batches.state_dict(),
        "cpu_rng": torch.get_rng_state(),
        "cuda_rng": torch.cuda.get_rng_state() if device.type == "cuda" else None,
    }
    atomic_save(state, Path(args.out) / "resume.pt")


def resume_training(state, optimizer, scaler) -> None:
    optimizer.load_state_dict(state.pop("optimizer"))
    scaler.load_state_dict(state["scaler"])
    torch.set_rng_state(state["cpu_rng"])
    if state["cuda_rng"] is not None:
        torch.cuda.set_rng_state(state["cuda_rng"])
