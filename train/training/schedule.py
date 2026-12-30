"""Warmup and cosine decay for step budgets and wall-clock deadlines."""

import math
import time
from dataclasses import dataclass
from datetime import datetime, timedelta


@dataclass
class Schedule:
    total: int
    step: int = 0
    elapsed: float = 0.0
    started: float = 0.0
    deadline: float = 0.0
    calibration: float = 0.0

    @classmethod
    def create(cls, args):
        plan = cls(args.steps)
        if args.until:
            now = datetime.now()
            target = datetime.strptime(args.until, "%H:%M")
            end = now.replace(
                hour=target.hour, minute=target.minute, second=0, microsecond=0
            )
            if end <= now:
                end += timedelta(days=1)
            plan.started = now.timestamp()
            plan.deadline = end.timestamp()
        return plan

    def finished(self) -> bool:
        if self.deadline:
            return time.time() >= self.deadline
        return bool(self.total and self.step >= self.total)

    def learning_rate(self, args) -> float:
        if self.deadline:
            progress = (time.time() - self.started) / (self.deadline - self.started)
        else:
            progress = self.step / (self.total or 100_000)
        warmup = min(1.0, (self.step + 1) / max(1, args.warmup_steps))
        cosine = (1 + math.cos(math.pi * min(1, max(0, progress)))) / 2
        return args.lr * warmup * (0.03 + 0.97 * cosine)

    def advance(self, seconds: float, hours: float) -> None:
        self.step += 1
        self.elapsed += seconds
        if self.total or self.deadline:
            return
        if self.step == 100:
            self.calibration = self.elapsed
        if self.step == 400:
            rate = 300 / max(self.elapsed - self.calibration, 1e-6)
            self.total = max(self.step, int(hours * 3600 * rate))
            print(f"Estimated {self.total:,} steps at {rate:.1f} steps/s", flush=True)
