import time
from pathlib import Path

import torch

from .checkpoint import resume_training, save_run, save_weights
from .config import FIRST_WORD
from .evaluation import evaluate
from .metrics import Metrics
from .runtime import Polite, autocast, prevent_sleep
from .schedule import Schedule


def train_step(model, batch, optimizer, scaler, loss_fn, polite, args) -> torch.Tensor:
    device = batch.device
    optimizer.zero_grad(set_to_none=True)
    quiet = polite()
    parts = batch.chunk(4 if quiet else 1)
    batch_loss = torch.zeros((), device=device)
    for part in parts:
        began = time.time()
        x = part[:, :-1]
        if args.unk:  # only the input: the answers stay true
            x = x.masked_fill(
                (x >= FIRST_WORD) & (torch.rand(x.shape, device=device) < args.unk), 0
            )
        with autocast(device):
            h = model(x, drop=0.05)
        loss = loss_fn(h, part[:, 1:])
        weighted = loss * (len(part) / len(batch))
        batch_loss += weighted.detach()
        scaler.scale(weighted).backward()
        if quiet:
            if device.type == "cuda":
                torch.cuda.synchronize(device)
            time.sleep(2 * (time.time() - began))
    scaler.unscale_(optimizer)
    torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
    scaler.step(optimizer)
    scaler.update()
    return batch_loss


def make_optimizer(model, args) -> torch.optim.AdamW:
    device = model.bias.device
    use_cuda = device.type == "cuda"
    decay, rest = [], []
    for name, parameter in model.named_parameters():
        if parameter.ndim == 2 and "emb" not in name and "pos" not in name:
            decay.append(parameter)
        else:
            rest.append(parameter)
    return torch.optim.AdamW(
        [{"params": decay, "weight_decay": 0.02}, {"params": rest, "weight_decay": 0}],
        lr=args.lr,
        betas=(0.9, 0.99),
        fused=use_cuda,
    )


def train(model, batches, loss_fn, args, state=None) -> None:
    """Run one update at a time. Completion always validates and saves."""
    device = model.bias.device
    optimizer = make_optimizer(model, args)
    scaler = torch.amp.GradScaler(enabled=device.type == "cuda")
    if state:
        resume_training(state, optimizer, scaler)
        plan = Schedule(**state["schedule"])
    else:
        plan = Schedule.create(args)
    if plan.finished():
        print(f"Training already complete at step {plan.step:,}")
        return

    metrics = Metrics(args, model, state["metrics"] if state else None)
    polite = Polite(args.loud)
    prevent_sleep()
    out = Path(args.out)
    while True:
        started = time.perf_counter()
        lr = plan.learning_rate(args)
        for group in optimizer.param_groups:
            group["lr"] = lr
        loss = train_step(model, batches(), optimizer, scaler, loss_fn, polite, args)
        step = plan.step + 1
        report = step % args.log_every == 0 or step == plan.total
        calibrate = not plan.total and step in (100, 400)
        if device.type == "cuda" and (report or calibrate):
            torch.cuda.synchronize()
        seconds = time.perf_counter() - started
        plan.advance(seconds, args.hours)
        metrics.accumulate(loss, seconds)

        done = plan.finished()
        if done or report:
            metrics.log(plan, lr)
        if done or step % args.eval_every == 0:
            scores, tokens = evaluate(model, batches.held, args)
            if metrics.validation(step, scores, tokens):
                save_weights(model, out / "best.pt")
                print("Saved best.pt", flush=True)
        if done or step % args.save_every == 0:
            save_weights(model, out / "model.pt")
            save_run(model, optimizer, scaler, batches, plan, metrics)
            print(f"Saved step {step:,} to {out}", flush=True)
        if done:
            break
    print("DONE", flush=True)
