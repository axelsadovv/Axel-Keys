"""Small end-to-end runs with real checkpoint files and no external corpus."""

import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import patch

import numpy as np
import torch
from training import trainer
from training.config import parse_args
from training.data import Feed
from training.schedule import Schedule

from train import main


class TrainingTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.vocab = self.root / "vocab.tsv"
        self.vocab.write_text("".join(f"w{i}\t1\t0\n" for i in range(49)))
        data = np.random.default_rng(42).integers(15, 64, 8000, dtype=np.uint32)
        data.tofile(self.root / "sample.u32")

    def launch(self, name, *options):
        out = self.root / name
        argv = [
            "train.py",
            str(self.root),
            str(self.vocab),
            str(out),
            "--steps",
            "5",
            "--ctx",
            "8",
            "--batch",
            "5",
            "--head",
            "24",
            "--neg",
            "16",
            "--d",
            "32",
            "--layers",
            "1",
            "--ff",
            "48",
            "--save-every",
            "2",
            "--log-every",
            "3",
            "--eval-every",
            "3",
            "--hours_warm",
            "2",
            "--loud",
            *options,
        ]
        with patch.object(sys, "argv", argv), redirect_stdout(StringIO()):
            main()
        return torch.load(out / "resume.pt", map_location="cpu", weights_only=True)

    def check_resume(self, device, *flags):
        options = ("--device", device, *flags)
        original = trainer.save_run

        def interrupt(*args):
            original(*args)
            raise InterruptedError

        # Force repeated background reads even on this tiny corpus.
        with patch.object(Feed, "SEG", 64), patch.object(Feed, "KEEP", 2):
            expected = self.launch("continuous", *options)
            with (
                patch.object(trainer, "save_run", interrupt),
                self.assertRaises(InterruptedError),
            ):
                self.launch("split", *options)
            actual = self.launch("split", *options, "--resume")

        for key in ("model", "optimizer", "scaler", "cpu_rng", "cuda_rng"):
            torch.testing.assert_close(actual[key], expected[key], rtol=0, atol=0)
        self.assertEqual(actual["batches"], expected["batches"])
        self.assertEqual(actual["schedule"]["step"], 5)
        out = self.root / "split"
        rows = [
            json.loads(line)
            for line in (out / "metrics.jsonl").read_text().splitlines()
        ]
        self.assertEqual([r["step"] for r in rows], [3, 3, 5, 5])
        self.assertEqual(rows[-1]["tokens"], 72)
        self.assertEqual(
            rows[-1]["best_loss"], min(rows[1]["mean_loss"], rows[-1]["mean_loss"])
        )
        for name in ("model.pt", "best.pt"):
            weights = torch.load(out / name, weights_only=True, map_location="cpu")
            self.assertEqual(weights["cfg"], actual["cfg"])
        with self.assertRaisesRegex(SystemExit, "vocabulary"):
            self.vocab.write_text(self.vocab.read_text().replace("w0", "new"))
            self.launch("split", *options, "--resume")

    def test_cpu_resume(self):
        self.check_resume("cpu")

    @unittest.skipUnless(torch.cuda.is_available(), "CUDA unavailable")
    def test_cuda_resume(self):
        self.check_resume("cuda", "--swiglu-rope")

    def test_quiet_loss_weights_uneven_parts(self):
        args = parse_args(["tokens", "vocab", "out", "--unk", "0"])
        model = torch.nn.Linear(1, 1)
        batch = torch.arange(5.0).reshape(5, 1).repeat(1, 2)
        optimizer = torch.optim.SGD(model.parameters(), lr=0.1)
        scaler = torch.amp.GradScaler(enabled=False)
        with (
            patch.object(model, "forward", lambda x, drop: x * model.weight),
            patch("time.sleep"),
        ):
            loss = trainer.train_step(
                model,
                batch,
                optimizer,
                scaler,
                lambda h, y: (h * 0 + y).mean(),
                lambda: True,
                args,
            )
        self.assertAlmostEqual(loss.item(), 2.0)

    def test_best_is_independent_of_latest(self):
        with patch.object(
            trainer, "evaluate", side_effect=[({"a": 1.0}, 8), ({"a": 2.0}, 8)]
        ):
            self.launch("best", "--device", "cpu")
        out = self.root / "best"
        best = torch.load(out / "best.pt", weights_only=True)
        last = torch.load(out / "model.pt", weights_only=True)
        self.assertFalse(torch.equal(best["model"]["bias"], last["model"]["bias"]))
        self.launch("warm", "--device", "cpu", "--start", str(out / "best.pt"))

    def test_short_hour_budget_finishes_at_calibration(self):
        plan = Schedule(0)
        for _ in range(400):
            plan.advance(1.0, 0.001)
        self.assertTrue(plan.finished())


if __name__ == "__main__":
    torch.set_num_threads(2)
    unittest.main(verbosity=2)
