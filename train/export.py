"""model.pt -> raw weight files for `prep pack` or `prep weights`. Word vectors become int8 with one
scale per word. Takes both kinds of model: `model.py` and the rotary `model_rope.py`."""
import os, sys
import numpy as np, torch

src, out = sys.argv[1:3]
os.makedirs(out, exist_ok=True)
ck = torch.load(src, map_location="cpu", weights_only=True)
c, m = ck["cfg"], {k: v.float() for k, v in ck["model"].items()}
rotary = "rope_theta" in c
config = [c["vocab"], c["d"], c["layers"], c["heads"], c["ff"], c["ctx"]]
if rotary:
    if not c.get("qk_norm") or c["rope_theta"] != int(c["rope_theta"]):
        sys.exit("the Rust side needs qk_norm and a whole rope_theta")
    config += [32, c.get("kv_heads", c["heads"]), int(c["rope_theta"])]
np.array(config, np.uint32).tofile(out + "/config.u32")
e = m["emb.weight"]
s = e.abs().amax(1).clamp(min=1e-8) / 127
(e / s[:, None]).round().clamp(-127, 127).numpy().astype(np.int8).tofile(out + "/emb.i8")
s.numpy().astype(np.float32).tofile(out + "/scale.f32")
m["bias"].numpy().astype(np.float32).tofile(out + "/bias.f32")
# The order of `Shape::parts` in crates/engine/src/lm.rs.
parts = [] if rotary else [m["pos"]]
for i in range(c["layers"]):
    b = f"blocks.{i}."
    if rotary:
        parts += [m[b + k + ".weight"] for k in ("n1", "n2", "q_norm", "k_norm", "qkv")]
        # The two gains of a layer are folded into the matrices they scale.
        parts += [m[b + "out.weight"] * m[b + "attn_scale"], m[b + "gate_up.weight"]]
        parts.append(m[b + "down.weight"] * m[b + "ffn_scale"])
    else:
        parts += [m[b + k] for k in ("n1.g", "n2.g", "qkv.weight", "out.weight", "up.weight", "up.bias", "down.weight")]
parts.append(m["norm.weight" if rotary else "norm.g"])
np.concatenate([p.numpy().astype(np.float32).ravel() for p in parts]).tofile(out + "/dense.f32")
print("exported", c)
