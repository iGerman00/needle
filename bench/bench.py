"""Compares Needle with librosa, Essentia and Beat This! See README.md beside this file.

    python bench.py get                      download GiantSteps, about 1.8 GB
    python bench.py run [--list FILE]        run them all and print the scores
"""
import argparse, csv, hashlib, io, json, os, subprocess, sys, tarfile, time, urllib.request
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

# One thread per process, so that the libraries do not fight over the processor.
for name in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "NUMBA_NUM_THREADS"):
    os.environ[name] = "1"

HERE = Path(__file__).resolve().parent
NOTES = "C C# D D# E F F# G G# A A# B".split()
TONIC = {n: i for i, n in enumerate(NOTES)} | {"Db": 1, "Eb": 3, "Gb": 6, "Ab": 8, "Bb": 10}
SETS = {
    "key": ("GiantSteps/giantsteps-key-dataset", "6bcd492c825ac9b8597bc650a5f6fd18b6c43d2b"),
    "tempo": ("GiantSteps/giantsteps-tempo-dataset", "d51ab2422e76abacfaa86616a57054bc222ec9fd"),
}
AUDIO = "https://www.cp.jku.at/datasets/giantsteps/backup/"


# ------------------------------------------------------------ the test sounds

def get(data):
    wanted = {}
    for name, (repo, commit) in SETS.items():
        root = data / name
        if not root.exists():
            with urllib.request.urlopen(f"https://codeload.github.com/{repo}/tar.gz/{commit}") as r:
                tarfile.open(fileobj=io.BytesIO(r.read())).extractall(data, filter="data")
            (data / f"{repo.split('/')[1]}-{commit}").rename(root)
        wanted |= {f.stem + ".mp3": f.read_text().split()[0] for f in (root / "md5").glob("*.md5")}
    audio = data / "audio"
    audio.mkdir(exist_ok=True)

    def fetch(item):
        name, md5 = item
        path = audio / name
        if path.exists():
            return True
        for _ in range(3):
            try:
                with urllib.request.urlopen(AUDIO + name, timeout=60) as r:
                    body = r.read()
            except OSError:
                time.sleep(2)
                continue
            if hashlib.md5(body).hexdigest() == md5:
                path.write_bytes(body)
                return True
        return False

    missing = []
    with ThreadPoolExecutor(6) as pool:
        for i, (name, ok) in enumerate(zip(wanted, pool.map(fetch, wanted.items())), 1):
            missing += [] if ok else [name]
            print(f"\r{i} of {len(wanted)}", end="", flush=True)
    print(f"\n{len(missing)} missing or damaged", *missing[:20])


def giantsteps(data):
    sounds = defaultdict(lambda: {"bpm": None, "key": None})
    for f in (data / "key/annotations/key").glob("*.key"):
        tonic, mode = f.read_text().split()
        sounds[f.stem]["key"] = [TONIC[tonic], int(mode == "minor")]
    # The second edition of the tempos, which corrects the first. 0 stands for no steady tempo.
    for f in (data / "tempo/annotations_v2/tempo").glob("*.bpm"):
        sounds[f.stem]["bpm"] = float(f.read_text()) or None
    return [{"path": str(data / "audio" / f"{n}.mp3"), **s} for n, s in sorted(sounds.items())
            if (s["bpm"] or s["key"]) and (data / "audio" / f"{n}.mp3").exists()]


def key(text):
    text = (text or "").rstrip("?")
    return [TONIC[text.removesuffix("m")], int(text.endswith("m"))] if text.removesuffix("m") in TONIC else None


def listed(path):
    rows = [line.rstrip("\n").split("|") for line in open(path, encoding="utf-8") if line.strip() and line[0] != "#"]
    return [{"path": p, "bpm": None if b == "-" else float(b), "key": key(k)} for p, b, k in rows]


# ------------------------------------------------------------ the detectors

def decode(path):
    import numpy as np
    r = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", path, "-map", "0:a:0", "-ac", "1", "-ar", "44100", "-f", "f32le", "-"], capture_output=True, check=True)
    return np.frombuffer(r.stdout, "f4").copy()


def with_librosa(sound):
    import librosa
    import numpy as np
    y = librosa.resample(decode(sound["path"]), orig_sr=44100, target_sr=22050)
    out = {"bpm": {}, "key": {}}
    if sound["bpm"]:
        out["bpm"]["librosa beat_track"] = float(np.atleast_1d(librosa.beat.beat_track(y=y, sr=22050)[0])[0])
    if sound["key"]:
        # librosa has no key detector. This is the usual recipe: its chroma against the Krumhansl-Kessler profiles.
        major = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88]
        minor = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17]
        chroma = librosa.feature.chroma_cqt(y=y, sr=22050).mean(1)
        fits = [(float(np.corrcoef(np.roll(p, t), chroma)[0, 1]), t, m) for t in range(12) for m, p in enumerate((major, minor))]
        out["key"]["librosa chroma + Krumhansl"] = list(max(fits)[1:])
    return out


def with_essentia(sound):
    import essentia
    essentia.log.infoActive = essentia.log.warningActive = False
    import essentia.standard as es
    x = decode(sound["path"])
    out = {"bpm": {}, "key": {}}
    if sound["bpm"]:
        out["bpm"]["Essentia RhythmExtractor2013"] = float(es.RhythmExtractor2013(method="multifeature")(x)[0])
        out["bpm"]["Essentia PercivalBpmEstimator"] = float(es.PercivalBpmEstimator()(x))
    if sound["key"]:
        for profile in ("bgate", "edma"):  # the default, and the one made for electronic music
            tonic, mode, _ = es.KeyExtractor(profileType=profile)(x)
            out["key"][f"Essentia KeyExtractor {profile}"] = [TONIC[tonic], int(mode == "minor")]
    return out


def with_beat_this(sound):
    import numpy as np
    out = {"bpm": {}, "key": {}}
    if sound["bpm"]:
        global beats_of
        if "beats_of" not in globals():
            import torch
            from beat_this.inference import Audio2Beats
            torch.set_num_threads(1)
            beats_of = Audio2Beats(checkpoint_path="final0", device="cpu", dbn=False)
        gaps = np.diff(beats_of(decode(sound["path"]), 44100)[0])
        # It finds beats, on a grid of 20 ms. The mean of the steady gaps is finer than any one of them.
        steady = gaps[abs(gaps / np.median(gaps) - 1) < 0.1] if len(gaps) else gaps
        out["bpm"]["Beat This! final0"] = float(60 / steady.mean()) if len(steady) else None
    return out


def with_needle(sounds, program):
    # --audio-only: names and tags may hold the answer. --guess: the others always answer, so Needle must as well.
    r = subprocess.run([program, "--json", "--audio-only", "--guess", *[s["path"] for s in sounds]], capture_output=True, text=True, check=True)
    found = {j["path"]: j for j in map(json.loads, r.stdout.splitlines())}
    out = []
    for s in sounds:
        j = found.get(s["path"], {})
        out.append({"bpm": {"Needle": j.get("bpm")}, "key": {"Needle": key(j.get("key")) or key(j.get("key_guess"))}})
    return out


ENGINES = {"librosa": with_librosa, "essentia": with_essentia, "beat_this": with_beat_this}


def engine(name, sounds, jobs):
    detect = ENGINES[name]
    # librosa compiles itself on first use, and spoils its cache if several processes do so at once.
    first = {"path": sounds[0]["path"], "bpm": 1, "key": [0, 0]}
    detect(first)
    with ProcessPoolExecutor(jobs) as pool:
        return list(pool.map(detect, sounds, chunksize=4))


# ------------------------------------------------------------ the scores

def right(kind, said, truth):
    """(exact, near enough): half or double tempo, or a neighbour on the key wheel."""
    if not said:
        return False, False
    if kind == "bpm":
        fits = lambda times: abs(said / (truth * times) - 1) <= 0.04
        return fits(1), any(map(fits, (1, 2, 1 / 2, 3, 1 / 3)))
    (t, m), (tt, tm) = said, truth
    steps = (t - tt) % 12
    relative = steps == (3 if tm else 9) and m != tm
    return (t, m) == (tt, tm), (t, m) == (tt, tm) or m == tm and steps in (5, 7) or relative


def folded(pairs):
    """The score with every answer moved by octaves into one range, the best one for this detector.
    What remains is how well it hears the beat, without its choice between half and double."""
    def into(bpm, low):
        while bpm < low:
            bpm *= 2
        while bpm >= 2 * low:
            bpm /= 2
        return bpm
    return max(sum(bool(said) and right("bpm", into(said, low), truth)[0] for said, truth in pairs) for low in range(60, 125)) / len(pairs)


def show(sounds, answers):
    for kind, title, near in (("bpm", "Tempo, within 4%", "or half, double"), ("key", "Key", "or compatible")):
        rows = [(s, a[kind]) for s, a in zip(sounds, answers) if s[kind]]
        if not rows:
            continue
        print(f"\n{title}: {len(rows)} sounds\n{'':32}{'right':>8}{near:>18}{'one octave' if kind == 'bpm' else '':>14}")
        for name in rows[0][1]:
            marks = [right(kind, a.get(name), s[kind]) for s, a in rows]
            octave = f"{folded([(a.get(name), s[kind]) for s, a in rows]):14.1%}" if kind == "bpm" else ""
            print(f"{name:32}{sum(m[0] for m in marks) / len(rows):8.1%}{sum(m[1] for m in marks) / len(rows):18.1%}{octave}")


def save(path, sounds, answers):
    def text(kind, v):
        return "" if not v else f"{v:.2f}" if kind == "bpm" else NOTES[v[0]] + "m" * v[1]
    names = [(k, n) for k in ("bpm", "key") for n in dict.fromkeys(n for a in answers for n in a[k])]
    with open(path, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["sound", "true bpm", "true key", *[f"{n} ({k})" for k, n in names]])
        for s, a in zip(sounds, answers):
            w.writerow([Path(s["path"]).stem, text("bpm", s["bpm"]), text("key", s["key"]), *[text(k, a[k].get(n)) if s[k] else "" for k, n in names]])


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("do", choices=["get", "run", "engine"])
    ap.add_argument("name", nargs="?", help=argparse.SUPPRESS)
    ap.add_argument("--data", type=Path, default=HERE / "data", help="where GiantSteps is kept")
    ap.add_argument("--list", help="your own sounds instead, one 'path|tempo|key' a line, '-' for unknown")
    ap.add_argument("--needle", default=str(HERE.parent / "target/release/needle-cli"))
    ap.add_argument("--engines", nargs="*", choices=ENGINES, default=list(ENGINES), help="what to compare with, all by default")
    ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    ap.add_argument("--save", help="write every answer to this CSV file")
    args = ap.parse_args()
    args.data.mkdir(parents=True, exist_ok=True)
    if args.do == "get":
        get(args.data)
    elif args.do == "engine":
        json.dump(engine(args.name, json.load(sys.stdin), args.jobs), sys.stdout)
    else:
        sounds = listed(args.list) if args.list else giantsteps(args.data)
        if not sounds:
            sys.exit("No sounds. Run 'python bench.py get' first.")
        answers = with_needle(sounds, args.needle)
        for name in args.engines:  # in processes of their own, so they cannot upset each other
            print(f"{name}...", file=sys.stderr, flush=True)
            r = subprocess.run([sys.executable, __file__, "engine", name, "--jobs", str(args.jobs)], input=json.dumps(sounds), stdout=subprocess.PIPE, text=True, check=True)
            for a, b in zip(answers, json.loads(r.stdout.splitlines()[-1])):
                for kind in ("bpm", "key"):
                    a[kind] |= b[kind]
        show(sounds, answers)
        if args.save:
            save(args.save, sounds, answers)
