"""Readable progress and a machine-readable history for each training run."""

import json
import math
from pathlib import Path

import torch

from .checkpoint import dataset_id


class Metrics:
    def __init__(self, args, model, state=None):
        self.out = Path(args.out)
        self.out.mkdir(parents=True, exist_ok=True)
        self.history = self.out / "metrics.jsonl"
        self.data = dataset_id(args)
        self.device = model.bias.device
        self.best = math.inf
        self.loss_sum = torch.zeros((), device=self.device)
        self.samples = 0
        self.seconds = 0.0
        if state:
            self.best = state["best"]
            self.loss_sum.fill_(state["loss_sum"])
            self.samples = state["samples"]
            self.seconds = state["seconds"]
            # Discard only records newer than the last durable training state.
            with self.history.open("r+b") as log:
                if log.seek(0, 2) < state["offset"]:
                    raise ValueError("Incomplete metrics history")
                log.truncate(state["offset"])
        else:
            config = {
                "args": vars(args),
                "model": model.cfg,
                "device": str(self.device),
            }
            (self.out / "config.json").write_text(
                json.dumps(config, indent=2), encoding="utf8"
            )
            self.history.write_bytes(b"")
        name = "SwiGLU / RoPE" if args.swiglu_rope else "WordLM"
        hardware = torch.cuda.get_device_name() if self.device.type == "cuda" else "CPU"
        params = sum(p.numel() for p in model.parameters())
        print(f"\n{name}  |  {hardware}  |  {params:,} parameters")
        print(
            f"Vocabulary {model.cfg['vocab']:,}  |  Batch {args.batch}  |  Context {args.ctx}"
        )
        print(
            f"{'Step':>9} {'Loss':>10} {'LR':>11} {'Steps/s':>10} {'Peak GiB':>10}",
            flush=True,
        )

    def state_dict(self) -> dict:
        return {
            "best": self.best,
            "offset": self.history.stat().st_size,
            "loss_sum": self.loss_sum.item(),
            "samples": self.samples,
            "seconds": self.seconds,
        }

    def record(self, **fields) -> None:
        with self.history.open("a", encoding="utf8") as log:
            print(json.dumps(fields, allow_nan=False), file=log)

    def accumulate(self, loss: torch.Tensor, seconds: float) -> None:
        self.loss_sum += loss.detach()
        self.samples += 1
        self.seconds += seconds

    def log(self, plan, lr: float) -> None:
        loss = self.loss_sum.item() / self.samples
        if not math.isfinite(loss):
            raise FloatingPointError(f"Non-finite training loss at step {plan.step}")
        speed = self.samples / max(self.seconds, 1e-9)
        peak = 0.0
        if self.device.type == "cuda":
            peak = torch.cuda.max_memory_allocated() / 2**30
        print(
            f"{plan.step:9,d} {loss:10.4f} {lr:11.2e} {speed:10.2f} {peak:10.2f}",
            flush=True,
        )
        self.record(
            event="train",
            step=plan.step,
            loss=loss,
            lr=lr,
            elapsed=plan.elapsed,
            steps_per_second=speed,
            peak_gib=peak,
        )
        self.samples = 0
        self.seconds = 0.0
        self.loss_sum.zero_()

    def validation(self, step: int, scores: dict[str, float], tokens: int) -> bool:
        """Give each source the same vote regardless of its size."""
        mean = sum(scores.values()) / len(scores)
        if not math.isfinite(mean):
            raise FloatingPointError("Non-finite validation loss")
        improved = mean < self.best
        self.best = min(self.best, mean)
        self.record(
            event="validation",
            step=step,
            tokens=tokens,
            held_out=scores,
            mean_loss=mean,
            best_loss=self.best,
        )
        print(
            f"\nValidation at step {step:,}  |  {tokens:,} tokens  |  mean {mean:.5f}"
        )
        for source, value in scores.items():
            print(f"  {source:<24} {value:.5f}", flush=True)
        return improved
