# Training

Needle's five small models are trained on ordinary sample packs. The labels come from the packs themselves: a file called `Bass Loop 128 F#m.wav` in a folder called `Bass Loops` states its tempo, key and type. The sounds used for the shipped models are commercial and cannot be shared, so your numbers will differ from ours, but the steps are the same.

You need Python 3.9 or later with NumPy, Rust, and a folder with your packs in it, one folder per pack. More packs from more makers matter more than more files. We used about 19,000 sounds; a few thousand give usable models.

## Steps

Run these from the top of the repository.

```
mkdir -p training/data
python training/make_lists.py ~/Samples training/data/list.txt
cargo run --release -p needle-core --example dump -- 8 < training/data/list.txt > training/data/samples.ndjson
python training/train.py training/data models --root ~/Samples
```

`dump` measures each file, here with 8 threads. This is the slow part, and only has to be done again when the measurements in `crates/core` change. `train.py` then keeps about one pack in five aside, trains on the rest, and prints how it does on the packs it never saw.

When the scores look right, train on everything and put the models where the engine picks them up:

```
python training/train.py training/data crates/core/models --root ~/Samples --final
cargo test --release
```

Raise `ENGINE_VERSION` in `crates/library/src/lib.rs` afterwards, so that cached results are redone.

If your packs are sorted into folders by maker or genre, say how deep they lie, so that sounds from one pack never end up on both sides of the split: `--depth 2` for `Maker/Pack`, and `--deeper "Folder"` for any folder that goes one level further than the rest. The same seed and data give the same models.

## Songs

These two files are optional, and are made with `dump` as well, from lists of paths you write yourself:

| File | Used for |
|---|---|
| `training/data/songs.ndjson` | Whole songs, any you have. Teaches the type model what a full mix sounds like. We used 700 |
| `training/data/ref.ndjson` | The songs in `songs_reference.txt`. Prints how the key model does on them; never trained on |

`songs_reference.txt` lists 86 well-known songs with their published tempo and key. To score the whole engine on those you own, name the files `Artist - Title` and run:

```
cargo run --release -p needle-core --example score -- training/songs_reference.txt < my_songs.txt
```

## The models

| File | Chooses | From |
|---|---|---|
| `tempo.bin` | One of the tempo candidates | How well the rhythm fits each of them |
| `key.bin` | One of 24 keys | Pitch-class profiles, seen from each possible tonic |
| `root.bin` | The root note of a one-shot | The same |
| `type.bin` | One of 17 types | Timbre |
| `form.bin` | Loop or one-shot | Timbre |

`misses.py` takes the same arguments as `train.py` and lists the packs with the most mistakes, which is a good way to find wrong labels.
