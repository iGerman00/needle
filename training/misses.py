"""Where do the held-out misses come from? Takes the same arguments as train.py:

    python misses.py DATA MODELS --root FOLDER

Only means something for models trained without --final.
"""
import collections, struct
import numpy as np
from train import DRUMS, NOTES, OUT, Mlp, held_out, inside, load, pack, re, rotations, softmax

samples = load("samples.ndjson")


def net(name):
    b = (OUT / name).read_bytes(); n = struct.unpack_from("<I", b)[0]
    s = struct.unpack_from(f"<{n+1}I", b, 4); v = np.frombuffer(b, "<f4", offset=4 * (n + 2)); at = 0
    def take(k):
        nonlocal at
        at += k; return v[at - k:at]
    m = Mlp(s); m.mean, m.scale = take(s[0]), take(s[0])
    for i in range(n):
        m.w[i] = take(s[i] * s[i + 1]).reshape(s[i + 1], s[i]); m.b[i] = take(s[i + 1])
    return m


t = net("tempo.bin"); tot, bad, ex = collections.Counter(), collections.Counter(), collections.defaultdict(list)
for r in samples:
    if held_out(r["path"]) and r["bpm"] and r["cand"] and r["sec"] > 0.8 and "loop" in r["path"].lower():
        z = t.forward(np.array([c[1] for c in r["cand"]], "f4"))[:, 0]; b = r["cand"][int(z.argmax())][0]
        p = pack(r["path"]); tot[p] += 1
        if abs(b / r["bpm"] - 1) > 0.01:
            bad[p] += 1; ex[p].append((r["path"].rsplit("/", 1)[1][:70], r["bpm"], round(b, 1), round(r["sec"], 2), round(float(softmax(z).max()), 2)))
print("TEMPO")
for p, n in bad.most_common(9):
    print(n, tot[p], p)
    for e in ex[p][:5]: print("    ", e)
k = net("key.bin"); tot, bad, ex = collections.Counter(), collections.Counter(), collections.defaultdict(list)
rows = [r for r in samples if held_out(r["path"]) and r["mode"] is not None and r["sec"] > 1.5 and r["tonalness"] > .15 and not re.search(DRUMS, inside(r["path"]).split("/", 1)[-1], re.I)]
p24 = softmax(k.forward(rotations(np.array([r["chroma"] for r in rows], "f4")).reshape(-1, 84)).reshape(-1, 24) + np.tile([0, .9], 12))
N = list(NOTES)
rel = collections.Counter()
for r, q in zip(rows, p24):
    g = int(q.argmax()); p = pack(r["path"]); tot[p] += 1
    if (g // 2, g % 2) != (r["root"], r["mode"]):
        rel[((g // 2 - r["root"]) % 12, "Mm"[r["mode"]] + ">" + "Mm"[g % 2])] += 1
        bad[p] += 1; ex[p].append((r["path"].rsplit("/", 1)[1][:70], N[r["root"]] + "Mm"[r["mode"]], N[g // 2] + "Mm"[g % 2], round(float(q.max()), 2)))
print("KEY", rel.most_common(12))
for p, n in bad.most_common(9):
    print(n, tot[p], p)
    for e in ex[p][:5]: print("    ", e)
