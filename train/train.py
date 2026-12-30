"""Train the word model with sampled softmax."""

from concurrent.futures import ThreadPoolExecutor

from training.config import FIRST_WORD, parse_args


def main():
    args = parse_args()
    import torch
    from training.checkpoint import build_model, load_run, restore
    from training.data import Batches, load_counts
    from training.loss import make_loss
    from training.runtime import resolve_device
    from training.trainer import train

    device = resolve_device(args.device)
    state = load_run(args, device)
    torch.manual_seed(1)
    counts = load_counts(args.vocab)
    vocab_size = FIRST_WORD + len(counts)
    if args.head >= vocab_size:
        raise SystemExit("--head must be smaller than the vocabulary size")
    with ThreadPoolExecutor(max_workers=1) as pool:
        batches = Batches(args, pool, device, state["batches"] if state else None)
        model, old = build_model(args, vocab_size, state["cfg"] if state else None)
        if state:
            if model.cfg != state["cfg"]:
                raise SystemExit("Model configuration differs from resume.pt")
            model.load_state_dict(state.pop("model"))
        model.to(device)
        if old:
            restore(model, old, args, counts)
            del old
        loss_fn = make_loss(model, counts, args)
        train(model, batches, loss_fn, args, state)


if __name__ == "__main__":
    main()
