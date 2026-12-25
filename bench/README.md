# Benchmark

Needle next to [Essentia](https://essentia.upf.edu), [Beat This!](https://github.com/CPJKU/beat_this) and [librosa](https://librosa.org) on GiantSteps, a public collection of two-minute previews of electronic music with known [tempos](https://github.com/GiantSteps/giantsteps-tempo-dataset) and [keys](https://github.com/GiantSteps/giantsteps-key-dataset). Needle and Beat This! were not trained on it.

| | Tempo right, of 661 | or half, double | Key right, of 604 | or compatible |
|---|---|---|---|---|
| Needle 1.1.0 | **90.0%** | **98.5%** | 58.9% | 74.8% |
| Beat This! `final0` | 85.9% | 95.2% | | |
| Essentia `RhythmExtractor2013`, `KeyExtractor` | 59.9% | 82.9% | **61.1%** | **78.1%** |
| Essentia `PercivalBpmEstimator`, `KeyExtractor` with `edma` | 50.2% | 89.6% | 57.6% | 72.2% |
| librosa `beat_track`, chroma with Krumhansl profiles | 36.5% | 52.2% | 44.5% | 60.6% |

The lead of Essentia over Needle in keys is small enough to be chance. Every single answer is in [giantsteps.csv](giantsteps.csv).

## Where the tempo lead comes from

Needle nearly always answers between 94 and 188 BPM. That suits dance music, and so this test. Slow tracks mostly come out at double their tempo:

| True tempo | Tracks | Needle | Beat This! |
|---|---|---|---|
| Under 100 BPM | 60 | 15% | 73% |
| 100 to 150 | 419 | 99% | 89% |
| 150 and up | 182 | 95% | 84% |

Moving the answers of each detector into the one octave that suits it best takes that advantage away. Needle then scores 90%, Beat This! 87%, Essentia 82% (`PercivalBpmEstimator`) and librosa 48%. Much of the distance to Essentia is the choice between half and double, and not a better ear for the beat.

## Run it yourself

You need Python 3.12, ffmpeg, and Needle built with `cargo build --release`. Run these in this folder.

```
pip install -r requirements.txt
python bench.py get     # 1,225 previews, about 1.8 GB
python bench.py run
```

Beat This! takes most of the time, about 15 minutes with 12 processes. `--engines librosa essentia` leaves it out. `--list my.txt` tests your own sounds instead, with a line like `/path/to/loop.wav|128|F#m` for each, and `-` for what you do not know.

## How it is scored

- A tempo is right within 4%. Tempos come from the second, corrected edition, without the tracks it marks as having none.
- A key is right if note and mode match. Compatible also allows a fifth up or down, and the relative major or minor.
- Needle ignores names and tags here, and has to guess where it would normally leave the key empty, because the others always answer.
- Beat This! finds beats and not a tempo. Its tempo here is the mean gap between beats, without the uneven ones.
- librosa has no key detector, so this uses the common recipe of comparing its chroma to key profiles.
- All run with their default settings. Essentia's neural models, such as TempoCNN, are separate downloads and not included.
