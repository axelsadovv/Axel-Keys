from pathlib import Path

import numpy as np
import torch


def load_counts(path):
    with open(path, encoding="utf-8") as lines:
        return np.array([int(line.split("\t")[1]) for line in lines], dtype=np.float64)


def source_weights(args) -> dict[str, float]:
    # Share of each source in a batch. Chat-like text matters most.
    weights = {
        "troll_extra": 0.035,
        "troll": 0.09,
        "ru_2ch": 0.05,
        "ru_dialogues": 0.16,
        "ru_pikabu_part": 0.06,
        "ru_pikabu2": 0.07,
        "ru_small": 0.004,
        "ru_subs": 0.12,
        "ru_web": 0.15,
        "en_wild": 0.05,
        "en_ms_lines": 0.03,
        "en_ms_more-lines-mixed": 0.05,
        "en_subs_part": 0.13,
        "en_web": 0.17,
    }
    if args.chats:
        weights.update(
            {
                "troll_extra": 0.03,
                "troll": 0.11,
                "ru_2ch": 0.07,
                "ru_dialogues": 0.18,
                "ru_pikabu_part": 0.05,
                "ru_pikabu2": 0.06,
                "ru_subs": 0.09,
                "ru_web": 0.10,
                "en_wild": 0.07,
                "en_ms_lines": 0.06,
                "en_ms_more-lines-mixed": 0.11,
                "en_subs_part": 0.06,
                "en_web": 0.11,
            }
        )
    if args.russian:
        weights.update(
            {
                "troll_extra": 0.03,
                "troll": 0.17,
                "ru_2ch": 0.11,
                "ru_dialogues": 0.20,
                "ru_pikabu_part": 0.08,
                "ru_pikabu2": 0.08,
                "ru_subs": 0.09,
                "ru_web": 0.13,
                "en_wild": 0.02,
                "en_ms_lines": 0.015,
                "en_ms_more-lines-mixed": 0.025,
                "en_subs_part": 0.03,
                "en_web": 0.03,
            }
        )
    return weights


class Feed:
    """Cache large shards by offset so checkpoints never need to copy the corpus."""

    SEG, KEEP = 3_000_000, 8

    def __init__(self, tokens, pool, rng, state=None):
        self.tokens = tokens
        self.pool = pool
        self.rng = rng
        self.small = len(tokens) <= self.SEG * self.KEEP
        self.used = 0
        if state:
            self.offsets, self.used, self.pending = state
        elif self.small:
            self.offsets, self.pending = [0], None
        else:
            self.offsets = [self.offset() for _ in range(self.KEEP)]
            self.pending = self.offset()
        self.segments = [self.read(i) for i in self.offsets]
        if not self.small:
            self.future = pool.submit(self.read, self.pending)

    def state_dict(self) -> tuple:
        return self.offsets.copy(), self.used, self.pending

    def offset(self) -> int:
        return int(self.rng.integers(len(self.tokens) - self.SEG + 1))

    def read(self, offset: int) -> np.ndarray:
        if self.small:
            return np.array(self.tokens)
        return np.array(self.tokens[offset : offset + self.SEG])

    def window(self, rng, ctx: int) -> np.ndarray:
        # Rotate on a fixed token boundary, independent of disk speed.
        if not self.small and self.used >= self.SEG:
            self.segments = self.segments[1:] + [self.future.result()]
            self.offsets = self.offsets[1:] + [self.pending]
            self.pending = self.offset()
            self.future = self.pool.submit(self.read, self.pending)
            self.used = 0
        segment = self.segments[int(rng.integers(len(self.segments)))]
        start = int(rng.integers(len(segment) - ctx))
        self.used += ctx
        return segment[start : start + ctx + 1]


class Batches:
    """Sample training windows and keep the held-out suffix separate."""

    def __init__(self, args, pool, device, state=None):
        self.args = args
        self.device = device
        self.rng = np.random.default_rng(1)
        self.read_rng = np.random.default_rng(2)
        if state:
            self.rng.bit_generator.state = state["rng"]
            self.read_rng.bit_generator.state = state["read_rng"]

        self.feeds, self.held = [], []
        self.names = []
        weights = source_weights(args)
        shares = []
        for path in sorted(Path(args.tokens).glob("*.u32")):
            tokens = np.memmap(path, dtype=np.uint32, mode="r")
            cut = max(len(tokens) - 200_000, int(len(tokens) * 0.99))
            if cut <= args.ctx:
                raise ValueError(f"{path} has no complete training window")
            saved = state["feeds"][path.stem] if state else None
            self.names.append(path.stem)
            self.feeds.append(Feed(tokens[:cut], pool, self.read_rng, saved))
            shares.append(weights.get(path.stem, 0.02))
            size = args.eval_windows * args.ctx + 1
            if len(tokens) - cut > args.ctx:
                self.held.append((path.stem, np.array(tokens[cut : cut + size])))
            else:
                print(f"Skipping validation for {path.name}: suffix too short")
        if not self.held:
            raise ValueError(
                "No complete validation windows. Check *.u32 files and --ctx."
            )
        self.weights = np.array(shares) / sum(shares)

    def state_dict(self) -> dict:
        return {
            "rng": self.rng.bit_generator.state,
            "read_rng": self.read_rng.bit_generator.state,
            "feeds": {
                name: feed.state_dict() for name, feed in zip(self.names, self.feeds)
            },
        }

    def __call__(self) -> torch.Tensor:
        args = self.args
        which = self.rng.choice(len(self.feeds), args.batch, p=self.weights)
        out = np.empty((args.batch, args.ctx + 1), dtype=np.int64)
        for i, source in enumerate(which):
            out[i] = self.feeds[source].window(self.rng, args.ctx)
        batch = torch.from_numpy(out)
        if self.device.type == "cuda":
            return batch.pin_memory().to(self.device, non_blocking=True)
        return batch
