"""Train Needle's embedded models from `dump` output. See README.md in this folder.

    python train.py DATA OUT --root FOLDER [tempo] [key] [type] [--final]

Whole packs are held out for validation, so scores are for sounds from packs the
model never saw. --final refits on everything with the same settings.
"""
import argparse, hashlib, json, os, re, struct, sys, zlib
from pathlib import Path
import numpy as np

args = argparse.ArgumentParser(description="Train Needle's models.")
args.add_argument("data", type=Path, help="folder with samples.ndjson, and songs.ndjson and ref.ndjson if you have them")
args.add_argument("out", type=Path, help="folder to write the models to")
args.add_argument("only", nargs="*", help="train only these: tempo, key, type")
args.add_argument("--root", required=True, help="the folder your sample packs are in, as it appears in samples.ndjson")
args.add_argument("--depth", type=int, default=1, help="how many folders below the root one pack is (default 1)")
args.add_argument("--deeper", action="append", default=[], metavar="FOLDER", help="a folder in the root whose packs lie one level further down")
args.add_argument("--final", action="store_true", help="train on everything, for models to ship")
args.add_argument("--confusion", action="store_true", help="print which types get mistaken for which")
args = args.parse_args()
DATA, OUT, FINAL, ONLY = args.data, args.out, args.final, args.only
ROOT = os.path.abspath(args.root).rstrip("/\\") + "/"
rng = np.random.default_rng(3)


def load(name):
    p = DATA / name
    rows = []
    for line in open(p, encoding="utf-8", errors="replace") if p.exists() else []:
        try:
            r = json.loads(line)
        except ValueError:
            continue
        if "error" not in r:
            rows.append(r)
    return rows


def inside(path):
    """The path below the root, with forward slashes."""
    return path.replace("\\", "/").removeprefix(ROOT.replace("\\", "/"))


def pack(path):
    """The pack a file belongs to; the unit of the train/validation split."""
    rel = inside(path).split("/")
    return "/".join(rel[: args.depth + (rel[0] in args.deeper)])


def held_out(path):
    return int(hashlib.md5(pack(path).encode()).hexdigest(), 16) % 5 == 0


class Mlp:
    def __init__(self, sizes):
        self.w = [rng.normal(0, np.sqrt(2 / a), (b, a)).astype("f4") for a, b in zip(sizes, sizes[1:])]
        self.b = [np.zeros(b, "f4") for b in sizes[1:]]
        self.w[-1] *= 0.1
        self.m = [np.zeros_like(p) for p in self.w + self.b]
        self.v = [np.zeros_like(p) for p in self.w + self.b]
        self.t = 0

    def fit_scale(self, x):
        self.mean, sd = x.mean(0), x.std(0)
        self.scale = 1 / np.maximum(sd, 1e-3)

    def forward(self, x, drop=0.0):
        h = np.clip((x - self.mean) * self.scale, -6, 6).astype("f4")
        self.cache = []
        for i, (w, b) in enumerate(zip(self.w, self.b)):
            self.cache.append(h)
            h = h @ w.T + b
            if i + 1 < len(self.w):
                h = np.maximum(h, 0)
                if drop:
                    h = h * (rng.random(h.shape) > drop) / (1 - drop)
        return h

    def step(self, g, lr, decay):
        gw, gb = [None] * len(self.w), [None] * len(self.w)
        for i in reversed(range(len(self.w))):
            x = self.cache[i]
            gw[i], gb[i] = g.T @ x + decay * self.w[i], g.sum(0)
            g = (g @ self.w[i]) * (x > 0 if i else 1)
        self.t += 1
        for p, d, m, v in zip(self.w + self.b, gw + gb, self.m, self.v):
            m += 0.1 * (d - m)
            v += 0.001 * (d * d - v)
            p -= (lr * (m / (1 - 0.9**self.t)) / (np.sqrt(v / (1 - 0.999**self.t)) + 1e-8)).astype("f4")

    def save(self, name):
        out = struct.pack("<I", len(self.w)) + struct.pack(f"<{len(self.w)+1}I", self.w[0].shape[1], *[w.shape[0] for w in self.w])
        for a in [self.mean, self.scale] + [q for wb in zip(self.w, self.b) for q in wb]:
            out += np.asarray(a, "<f4").tobytes()
        (OUT / name).write_bytes(out)
        print(f"  wrote {name}, {len(out)} bytes")


def softmax(z):
    z = z - z.max(-1, keepdims=True)
    e = np.exp(z)
    return e / e.sum(-1, keepdims=True)


def train(net, n, batch_fn, score_fn, epochs, lr=2e-3, decay=1e-4, size=256, drop=0.1):
    for ep in range(epochs):
        rate = lr * 0.5 * (1 + np.cos(np.pi * ep / epochs)) + 1e-5
        order = rng.permutation(n)
        for i in range(0, n, size):
            idx = order[i : i + size]
            x, grad = batch_fn(idx)
            z = net.forward(x, drop)
            net.step(grad(z) / len(idx), rate, decay)
        if ep == epochs - 1 or ep % 10 == 9:
            print(f"  epoch {ep+1:3d}  {score_fn()}", flush=True)


def split(rows):
    val = np.array([held_out(r["path"]) for r in rows])
    return (np.ones(len(rows), bool) if FINAL else ~val), val


# ---------------------------------------------------------------- tempo

def tempo(rows):
    rows = [r for r in rows if r["bpm"] and r["cand"] and r["sec"] > 0.8 and re.search(r"loop|groove|beat|fill|bpm", r["path"], re.I)
            and not re.search(r"one.?shot|riser|impact|downlift|uplift|sweep|crash|ambien|\bfx\b", r["path"], re.I)]
    n, m = len(rows), max(len(r["cand"]) for r in rows)
    f = len(rows[0]["cand"][0][1])
    x, mask, hit = np.zeros((n, m, f), "f4"), np.zeros((n, m), bool), np.zeros((n, m), bool)
    bpms = np.zeros((n, m))
    for i, r in enumerate(rows):
        for j, (b, v) in enumerate(r["cand"]):
            x[i, j], mask[i, j], bpms[i, j] = v, True, b
            hit[i, j] = abs(b / r["bpm"] - 1) < 0.012
    tr, va = split(rows)
    ok = hit.any(1)
    print(f"tempo: {n} loops, true tempo among candidates {ok.mean():.3f}; train {tr.sum()} val {va.sum()}")
    t = np.flatnonzero(tr & ok)
    # Even out over-represented house tempos so the prior stays broad.
    q = np.array([round(np.log2(rows[i]["bpm"] / 60) * 12) for i in t])
    count = np.bincount(q)
    wt = (1 / np.sqrt(count[q])); wt /= wt.mean()
    net = Mlp([f, 40, 20, 1])
    net.fit_scale(x[t][mask[t]])

    def logits(xx, mm, drop=0.0):
        z = net.forward(xx.reshape(-1, f), drop).reshape(mm.shape)
        return np.where(mm, z, -1e9)

    def batch(idx):
        i = t[idx]
        def grad(z):
            z = np.where(mask[i], z.reshape(len(i), m), -1e9)
            p = softmax(z)
            q = np.where(hit[i], p, 0); q /= np.maximum(q.sum(1, keepdims=True), 1e-9)
            return ((p - q) * wt[idx][:, None]).reshape(-1, 1).astype("f4")
        return x[i].reshape(-1, f), grad

    def score():
        z = logits(x[va], mask[va])
        best = bpms[va][np.arange(va.sum()), z.argmax(1)]
        true = np.array([r["bpm"] for r, v in zip(rows, va) if v])
        rel = best / true
        a1 = np.abs(rel - 1) < 0.01
        a2 = np.min([np.abs(rel / k - 1) for k in (0.5, 1, 2, 1 / 3, 3)], 0) < 0.01
        conf = softmax(z).max(1)
        return f"exact {a1.mean():.3f}  octave-tolerant {a2.mean():.3f}  exact when sure(>.8, {np.mean(conf>.8):.2f}) {a1[conf>.8].mean():.3f}"

    train(net, len(t), batch, score, 40)
    net.save("tempo.bin")


# ---------------------------------------------------------------- key

DRUMS = r"drum|hat|clap|kick|snare|perc|crash|cymbal|shaker|\btop|noise|riser|impact|downlift|uplift|sweep|fill|\bfx\b|sfx|tom[ _s]|ride|fx[ _]"


def rotations(chroma):
    """(n, 84) to (n, 12, 84): the view from each possible tonic."""
    c = chroma.reshape(len(chroma), 7, 12)
    return np.stack([np.roll(c, -k, 2).reshape(len(c), 84) for k in range(12)], 1)


def key(rows, songs):
    keep = [r for r in rows if r["root"] is not None and r["tonalness"] > 0.15 and not re.search(DRUMS, inside(r["path"]).split("/", 1)[-1], re.I)]
    loops = [r for r in keep if r["sec"] > 1.5 and (r["mode"] is not None or r["bpm"])]
    x = rotations(np.array([r["chroma"] for r in loops], "f4"))
    root = np.array([r["root"] for r in loops])
    mode = np.array([-1 if r["mode"] is None else r["mode"] for r in loops])
    tr, va = split(loops)
    va &= mode >= 0
    t = np.flatnonzero(tr)
    print(f"key: {len(loops)} loops, train {tr.sum()} val {va.sum()}")
    net = Mlp([84, 64, 2])
    net.fit_scale(x[t].reshape(-1, 84))

    # Songs stack many parts in one key. Averaging the chroma of several loops,
    # turned to a common tonic, stands in for them.
    known = [t[mode[t] == m] for m in (0, 1)]
    flat = x.reshape(len(x), 12, 84)
    # Loop packs lean heavily minor; songs do not. Train even, then let the engine
    # put the lean back for loops (LOOP_MINOR_LEAN in verdict.rs).
    major_weight = min(len(known[1]) / max(len(known[0]), 1), 8.0)
    lean = 0.5 * np.log(major_weight)
    print(f"  major {len(known[0])}, minor {len(known[1])}, loop lean {lean:.2f}")

    def stacked(n):
        m = rng.integers(0, 2, n)
        out = np.zeros((n, 84), "f4")
        for a in range(n):
            pick = rng.choice(known[m[a]], rng.integers(2, 9))
            out[a] = (flat[pick, root[pick]] * rng.random((len(pick), 1))).sum(0)
        c = out.reshape(n, 7, 12)
        c /= np.maximum(c.sum(2, keepdims=True), 1e-9)
        r = rng.integers(0, 12, n)
        c = np.stack([np.roll(c[a], r[a], 1) for a in range(n)])
        return rotations(c), r, m

    def batch(idx):
        i = t[idx]
        extra, er, em = stacked(len(i) // 2)
        roots, modes = np.concatenate([root[i], er]), np.concatenate([mode[i], em])
        xs = np.concatenate([x[i], extra])
        def grad(z):
            z = z.reshape(len(xs), 24)
            p = softmax(z).reshape(-1, 12, 2)
            q = np.zeros_like(p)
            for a, (rt, md) in enumerate(zip(roots, modes)):
                if md >= 0:
                    q[a, rt, md] = 1
                else:
                    q[a, rt] = p[a, rt] / max(p[a, rt].sum(), 1e-9)
            w = np.select([modes == 0, modes == 1], [major_weight, 1.0], 0.3)
            w[len(i):] = 1.0
            w = w[:, None, None]
            return ((p - q) * w).reshape(-1, 2).astype("f4")
        return xs.reshape(-1, 84), grad

    def predict(xx, lean=0.0):
        return softmax(net.forward(xx.reshape(-1, 84)).reshape(len(xx), 24) + np.tile([0, lean], 12))

    def score():
        p = predict(x[va], lean); g = p.argmax(1); conf = p.max(1)
        r, m = g // 2, g % 2
        s = mirex(r, m, root[va], mode[va])
        out = f"exact {np.mean(s==1):.3f}  mirex {s.mean():.3f}  sure(>.7, {np.mean(conf>.7):.2f}) {np.mean(s[conf>.7]==1):.3f}"
        if songs:
            p = predict(songs[0]); g = p.argmax(1)
            s = mirex(g // 2, g % 2, songs[1], songs[2])
            out += f"  | songs exact {np.mean(s==1):.2f} mirex {s.mean():.2f} (n={len(s)})"
        return out

    train(net, len(t), batch, score, 40, drop=0.25, decay=1e-3)
    net.save("key.bin")

    shots = [r for r in keep if r["mode"] is None and r["sec"] < 6 and not r["bpm"]]
    x = rotations(np.array([r["chroma"] for r in shots], "f4"))
    root = np.array([r["root"] for r in shots])
    tr, va = split(shots)
    t = np.flatnonzero(tr)
    print(f"root: {len(shots)} one-shots, train {tr.sum()} val {va.sum()}")
    net = Mlp([84, 32, 1])
    net.fit_scale(x[t].reshape(-1, 84))

    def batch(idx):
        i = t[idx]
        def grad(z):
            p = softmax(z.reshape(len(i), 12))
            p[np.arange(len(i)), root[i]] -= 1
            return p.reshape(-1, 1).astype("f4")
        return x[i].reshape(-1, 84), grad

    def score():
        p = softmax(net.forward(x[va].reshape(-1, 84)).reshape(-1, 12))
        ok = p.argmax(1) == root[va]; c = p.max(1)
        return f"exact {ok.mean():.3f}  sure(>.7, {np.mean(c>.7):.2f}) {ok[c>.7].mean():.3f}"

    train(net, len(t), batch, score, 40, drop=0.2, decay=1e-3)
    net.save("root.bin")


def mirex(r, m, tr, tm):
    """1 exact, .5 fifth, .3 relative, .2 parallel."""
    d = (r - tr) % 12
    s = np.zeros(len(r))
    s[(d == 0) & (m == tm)] = 1
    s[((d == 7) | (d == 5)) & (m == tm)] = 0.5
    s[((tm == 0) & (m == 1) & (d == 9)) | ((tm == 1) & (m == 0) & (d == 3))] = 0.3
    s[(d == 0) & (m != tm)] = 0.2
    return s


# ---------------------------------------------------------------- type

TYPES = ["Kick", "Snare", "Clap", "Hat", "Cymbal", "Tom", "Percussion", "Bass", "Synth", "Pad", "Keys", "Guitar",
         "Orchestral", "Vocal", "FX", "Drums", "Mix"]
RULES = [
    ("Drums", r"drum.?loop|full.?drum|drumloop|top.?loop|breakbeat|amen|drum.?break|percussion.?loop|perc.?loop|hihat.?loop|hat.?loop|drum.?fill|beat.?loop"),
    ("Mix", r"full.?mix|construction.*full|demo\b|fullmix|songstarter.*full"),
    ("Kick", r"kick|bass.?drum|\bbd\b"), ("Snare", r"snare|\bsnr|rimshot"), ("Clap", r"clap|snap"),
    ("Hat", r"hi.?hat|\bhats?\b|\bhh\b|closed.?hat|open.?hat"), ("Cymbal", r"crash|cymbal|\brides?\b|splash"),
    ("Tom", r"\btoms?\b"),
    ("FX", r"riser|downlift|uplift|impact|sweep|\bs?fx\b|foley|noise|whoosh|transition|build.?up|reverse|boom\b|glitch"),
    ("Percussion", r"perc|conga|bongo|shaker|tamb|cowbell|rim\b|clave|woodblock|triangle|agogo"),
    ("Vocal", r"vocal|\bvox\b|acapella|voc(al|oder)|chant|choir|shout|adlib|\bvoice"),
    ("Bass", r"808|bass|\bsub\b|reese"), ("Guitar", r"guitar|\bgtr\b|ukulele|banjo"),
    ("Keys", r"piano|\bkeys?\b(?! ?[A-G]\b)|rhodes|organ\b|\bep\b|marimba|\bbells?\b"),
    ("Orchestral", r"string|violin|cello|brass|horn|trumpet|flute|orchestr|\bsax"),
    ("Pad", r"\bpads?\b|ambien|atmos|drone|texture"),
    ("Synth", r"synth|lead|pluck|\barp|chord|melody|stab"),
]
RULES = [(TYPES.index(n), re.compile(p)) for n, p in RULES]


def label(path):
    parts = inside(path).lower().replace("_", " ").rsplit("/", 3)
    for text in reversed(parts[1:]):  # file name first, then its folders
        text = re.sub(r"(slap house|future bass|bass house|drum kit)", "", text)
        for i, p in RULES:
            if p.search(text):
                return i
    return None


def kind(rows, songs):
    rows = [r for r in rows if r["sec"] < 60]
    lab = [label(r["path"]) for r in rows]
    rows, lab = zip(*[(r, l) for r, l in zip(rows, lab) if l is not None])
    packs = len(rows)
    rows, lab = list(rows) + songs, np.array(list(lab) + [TYPES.index("Mix")] * len(songs))
    x = np.array([r["timbre"] for r in rows], "f4")
    tr, va = split(rows)
    for i, r in enumerate(rows[packs:], packs):  # songs: split by file
        va[i] = zlib.crc32(r["path"].encode()) % 5 == 0
        tr[i] = FINAL or not va[i]
    t = np.flatnonzero(tr)
    count = np.bincount(lab[t], minlength=len(TYPES))
    print("type:", {n: int(c) for n, c in zip(TYPES, count)}, "val", va.sum())
    w = (1 / np.sqrt(np.maximum(count, 1)))[lab]; w /= w[t].mean()
    net = Mlp([x.shape[1], 96, 48, len(TYPES)])
    net.fit_scale(x[t])

    def batch(idx):
        i = t[idx]
        def grad(z):
            p = softmax(z)
            q = np.full_like(p, 0.05 / len(TYPES)); q[np.arange(len(i)), lab[i]] += 0.95
            return ((p - q) * w[i][:, None]).astype("f4")
        return x[i] + rng.normal(0, 0.05, x[i].shape).astype("f4") / net.scale, grad

    def score():
        p = softmax(net.forward(x[va])); g = p.argmax(1); c = p.max(1)
        ok = g == lab[va]
        score.detail = {n: (round(float(ok[lab[va] == i].mean()), 2) if (lab[va] == i).any() else None) for i, n in enumerate(TYPES)}
        score.conf = np.array([[((lab[va] == a) & (g == b)).sum() for b in range(len(TYPES))] for a in range(len(TYPES))])
        return f"accuracy {ok.mean():.3f}  sure(>.7, {np.mean(c>.7):.2f}) {ok[c>.7].mean():.3f}"

    train(net, len(t), batch, score, 40, drop=0.25, decay=3e-4)
    print(" ", score.detail)
    if args.confusion:
        for n, row in zip(TYPES, score.conf):
            print(f"  {n:11s}", " ".join(f"{v:4d}" for v in row))
    net.save("type.bin")

    # Loop or one-shot, from what the names say.
    form = np.array([1 if re.search(r"loop|groove", r["path"].rsplit("/", 1)[-1], re.I) or (r["bpm"] and r["sec"] > 3 and l == 15) else
                     0 if re.search(r"shot|\bhit|kick|snare|clap|stab", "/".join(r["path"].rsplit("/", 2)[1:]), re.I) and r["sec"] < 8 else -1
                     for r, l in zip(rows, lab)])
    t = np.flatnonzero(tr & (form >= 0)); v = va & (form >= 0)
    print(f"form: loops {np.sum(form==1)}, one-shots {np.sum(form==0)}")
    net = Mlp([x.shape[1], 24, 2]); net.fit_scale(x[t])

    def batch(idx):
        i = t[idx]
        def grad(z):
            p = softmax(z); p[np.arange(len(i)), form[i]] -= 1
            return p.astype("f4")
        return x[i], grad

    train(net, len(t), batch, lambda: f"accuracy {np.mean(net.forward(x[v]).argmax(1) == form[v]):.3f}", 20, drop=0.2, decay=1e-3)
    net.save("form.bin")


NOTES = {"C": 0, "C#": 1, "D": 2, "D#": 3, "E": 4, "F": 5, "F#": 6, "G": 7, "G#": 8, "A": 9, "A#": 10, "B": 11}


def reference():
    rows = load("ref.ndjson")
    ref = [l.rstrip("\n").split("|") for l in open(Path(__file__).parent / "songs_reference.txt", encoding="utf-8") if l[0] != "#"]
    xs, r, m = [], [], []
    for name, _, k in ref:
        hit = [q for q in rows if name in q["path"]]
        if k != "-" and hit:
            xs.append(hit[0]["chroma"]); r.append(NOTES[k.rstrip("m")]); m.append(int(k.endswith("m")))
    return (rotations(np.array(xs, "f4")), np.array(r), np.array(m)) if xs else None


if __name__ == "__main__":
    samples, songs = load("samples.ndjson"), load("songs.ndjson")
    print(len(samples), "samples", len(songs), "songs")
    if not samples:
        sys.exit(f"{DATA / 'samples.ndjson'} is missing or empty")
    if not all(inside(r["path"]) != r["path"].replace("\\", "/") for r in samples[:100]):
        sys.exit(f"The paths in samples.ndjson do not begin with {ROOT}")
    if len({held_out(p) for p in {pack(r["path"]) for r in samples}}) < 2:
        sys.exit("Need more packs to hold some out for validation. Check --root and --depth, or add sounds.")
    OUT.mkdir(parents=True, exist_ok=True)
    if not ONLY or "tempo" in ONLY: tempo(samples)
    if not ONLY or "key" in ONLY: key(samples, reference())
    if not ONLY or "type" in ONLY: kind(samples, songs)
