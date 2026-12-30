"""A tiny rotary model with random weights and what PyTorch gets from it, for the Rust tests of
crates/engine/src/lm.rs. Run again after a change of the architecture or of export.py."""
import pathlib, subprocess, sys, tempfile
import numpy as np, torch

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from model_rope import WordLM

out = pathlib.Path(__file__).parent.parent / "crates/engine/fixtures/rope"
torch.manual_seed(7)
model = WordLM(vocab=48, d=32, layers=2, heads=4, ff=48, ctx=16, kv_heads=2).eval()
with torch.no_grad():
    # Training starts some of these at zero or one: here every part has to show in the answers.
    for p in model.parameters():
        if p.ndim == 2 and p is not model.emb.weight:
            p.normal_(0, 0.25)
        elif p.ndim == 1:
            p.uniform_(0.5, 1.5)
        elif p.ndim == 0:
            p.uniform_(0.5, 1.5)
    model.bias.uniform_(-1, 1)

with tempfile.TemporaryDirectory() as tmp:
    torch.save({"cfg": model.cfg, "model": model.state_dict()}, tmp + "/model.pt")
    subprocess.run([sys.executable, str(pathlib.Path(__file__).parent / "export.py"), tmp + "/model.pt", str(out)],
                   check=True)

with torch.no_grad():
    # The word vectors as the exported file keeps them.
    q = torch.from_numpy(np.fromfile(out / "emb.i8", np.int8).reshape(48, 32).astype(np.float32))
    model.emb.weight.copy_(q * torch.from_numpy(np.fromfile(out / "scale.f32", np.float32))[:, None])
    tokens = torch.tensor([[(5 + i * 11) % 48 for i in range(16)]])
    logits = model(tokens) @ model.emb.weight.T + model.bias
    logits.numpy().astype(np.float32).tofile(out / "logits.f32")
