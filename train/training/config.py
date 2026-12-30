import argparse

FIRST_WORD = 15


def parse_args(argv=None) -> argparse.Namespace:
    ap = argparse.ArgumentParser()
    ap.add_argument("tokens")
    ap.add_argument(
        "--device",
        choices=("auto", "cpu", "cuda"),
        default="auto",
        help="auto selects CUDA when available, otherwise CPU",
    )
    ap.add_argument("vocab")
    ap.add_argument("out")
    ap.add_argument("--hours", type=float, default=3)
    ap.add_argument("--steps", type=int, default=0)
    ap.add_argument("--d", type=int, default=256)
    ap.add_argument("--layers", type=int, default=4)
    ap.add_argument("--heads", type=int, default=4)
    ap.add_argument("--ff", type=int, help="768, or 512 with --swiglu-rope")
    ap.add_argument(
        "--swiglu-rope",
        action="store_true",
        help="experimental PyTorch model with SwiGLU, RoPE and RMSNorm (no Rust export)",
    )
    ap.add_argument(
        "--kv-heads",
        type=int,
        help="KV heads for --swiglu-rope (default 2, or infer from --start)",
    )
    ap.add_argument(
        "--qk-norm",
        action=argparse.BooleanOptionalAction,
        default=None,
        help="per-head Q/K RMSNorm for --swiglu-rope (on for new models, inferred for --start)",
    )
    ap.add_argument("--batch", type=int, default=160)
    ap.add_argument("--ctx", type=int, default=64)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--neg", type=int, default=4096)
    ap.add_argument("--head", type=int, default=4096)
    init = ap.add_mutually_exclusive_group()
    init.add_argument("--start", help="initialize a new run from model.pt or best.pt")
    init.add_argument(
        "--resume",
        action="store_true",
        help="continue out/resume.pt with the same training options",
    )
    ap.add_argument(
        "--donors",
        help="word<TAB>donor words, for words added to the end of the vocabulary",
    )
    ap.add_argument(
        "--chats", action="store_true", help="more weight on chat-like texts"
    )
    ap.add_argument(
        "--russian",
        action="store_true",
        help="mostly Russian, English only as a base",
    )
    ap.add_argument(
        "--until", help="HH:MM, stop at this time; the learning rate follows the clock"
    )
    ap.add_argument("--warmup-steps", "--hours_warm", type=int, default=1000)
    ap.add_argument("--log-every", type=int, default=100)
    ap.add_argument("--eval-every", type=int, default=None)
    ap.add_argument("--save-every", type=int, default=None)
    ap.add_argument(
        "--eval-windows",
        type=int,
        default=256,
        help="maximum validation windows per source (48 for legacy runs)",
    )
    ap.add_argument(
        "--loud",
        action="store_true",
        help="full speed even when someone is at the computer",
    )
    ap.add_argument(
        "--unk",
        type=float,
        default=0.03,
        help="share of input words hidden as unknown, so typos do not confuse the model",
    )
    args = ap.parse_args(argv)
    interval = 5000 if args.until else 10000
    if args.eval_every is None:
        args.eval_every = interval
    if args.save_every is None:
        args.save_every = interval
    for name in (
        "log_every",
        "eval_every",
        "save_every",
        "eval_windows",
        "batch",
        "ctx",
        "neg",
        "heads",
        "hours",
        "lr",
    ):
        if getattr(args, name) <= 0:
            ap.error(f"--{name.replace('_', '-')} must be positive")
    if args.steps < 0 or args.warmup_steps < 0 or args.head < FIRST_WORD:
        ap.error("steps and warmup must be non-negative and --head must be >= 15")
    if args.steps and args.until:
        ap.error("choose either --steps or --until")
    if args.donors and not args.start:
        ap.error("--donors requires --start")
    if not args.swiglu_rope:
        if args.qk_norm is not None:
            ap.error("--qk-norm and --no-qk-norm require --swiglu-rope")
        if args.kv_heads is not None:
            ap.error("--kv-heads requires --swiglu-rope")
    if args.ff is None:
        args.ff = 512 if args.swiglu_rope else 768
    return args
