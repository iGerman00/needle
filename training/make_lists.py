"""Choose the files to measure for training.

    python make_lists.py FOLDER list.txt

FOLDER holds your sample packs, one folder each. Copies with the same name are
skipped, and names that state a tempo or key are preferred, since that is what the
models learn from.
"""
import argparse, os, random, re

args = argparse.ArgumentParser(description="Choose the files to measure for training.")
args.add_argument("folder")
args.add_argument("out")
args.add_argument("--labelled", type=int, default=10500, help="most files with a tempo or key in the name")
args.add_argument("--others", type=int, default=8500, help="most files without")
args = args.parse_args()

KINDS = (".wav", ".aif", ".aiff", ".flac", ".mp3", ".ogg", ".m4a")
STATED = r"\d{2,3} ?bpm|[_ -][A-G](#|b)?(m|min|maj|minor|major)?[_ .\-)][^/]*$|_1[0-7]\d_"
root = os.path.abspath(args.folder)
random.seed(7)
seen, labelled, others = set(), [], []
for folder, inner, files in os.walk(root):
    inner[:] = sorted(d for d in inner if d != "__MACOSX" and not d.startswith("."))
    for name in sorted(files):
        if name.startswith(".") or not name.lower().endswith(KINDS):
            continue
        # "Kick 01" is a different sound in every pack; longer names are copies.
        if name.lower() in seen and not re.fullmatch(r"[A-Za-z ]+\d*\.\w+", name):
            continue
        seen.add(name.lower())
        path = os.path.join(folder, name)
        (labelled if re.search(STATED, os.path.relpath(path, root).replace("\\", "/"), re.I) else others).append(path)
random.shuffle(labelled)
random.shuffle(others)
pick = sorted(labelled[: args.labelled] + others[: args.others])  # neighbours on disk read faster
print(f"{len(labelled)} state a tempo or key, {len(others)} do not; chose {len(pick)}")
with open(args.out, "w", encoding="utf-8", errors="surrogateescape", newline="\n") as f:
    f.writelines(p + "\n" for p in pick)
