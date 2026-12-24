# Needle

Needle listens to your samples, loops and songs, and tells you their key, tempo, type and character. Point it at a folder. It works through the files in the background, and you can search, sort and audition while it does.

It is one small native program for Windows, macOS and Linux. It runs offline, has no account, and only ever opens your audio for reading.

## What it finds

- **Tempo**, to a fraction of a BPM, with half and double time one click away
- **Key** in sharps, flats, Camelot or Open Key, and the **root note** of one-shots and 808s
- **Type**: kick, snare, clap, hat, cymbal, tom, percussion, bass, synth, pad, keys, guitar, orchestral, vocal, FX, drum loop, full mix
- **Loudness** (LUFS), true peak, stereo width, tuning offset
- **Character**: energy, dance, mood, brightness, punch, tonality

If a name already says "Bass Loop 128 BPM F#m", Needle uses that. It still listens, and tells you when the key or tempo clearly disagrees. You can turn this off in Settings.

## Using it

Drop folders on the window, or press **Add folder**.

| To do this | Do that |
|---|---|
| Audition | Click a sound, or use the arrow keys |
| Play or pause | Space |
| Search | Ctrl/Cmd F. Try `kick`, `Am 128`, `8A`, `120-126` |
| Find sounds that fit | **Goes with this**: matching keys within 6% of the tempo |
| Find sounds like this one | **Similar sounds** |
| Move a sound to your DAW | Drag it out (Windows, macOS), or Ctrl/Cmd C and paste |
| Clear every filter | Esc |

Results are cached, so a folder is only analysed once. Changed files are noticed on the next start.

## Accuracy

No detector is always right. Needle shows how sure it is ("certain", "likely", "best guess"), and leaves a value out when the audio does not support one.

Loops and one-shots were scored on whole sample packs the models never saw, using the tempo and key in the file names as the reference. Some of those labels are themselves wrong.

| Test | Result |
|---|---|
| Loop tempo, 1,591 loops | 86% exact; 94% when confident (84% of loops) |
| Loop key, 571 loops | 64% exact, MIREX score 0.75. Most misses are solo vocals, a fifth away |
| One-shot root note, 141 sounds | 87% exact |
| Sound type, 3,556 sounds | 67%; 91% when confident (38% of sounds) |
| Loop or one-shot | 97% |
| Song tempo, 86 well-known songs | 79 exact, 83 allowing half or double time |
| Song key, 46 well-known songs | 38 exact, 43 exact or harmonically compatible |

The song references are commonly published values, listed in [training/songs_reference.txt](training/songs_reference.txt). That set was also used to guide development, so treat it as a sanity check rather than an independent benchmark.

## Command line

```
needle-cli ~/Samples                     # table
needle-cli --csv ~/Samples > list.csv    # spreadsheet
needle-cli --json --audio-only loop.wav  # ignore what the name says
```

## Building

Needs Rust 1.95 or newer. On Linux also `libasound2-dev` (Debian, Ubuntu) or `alsa-lib` (Arch).

```
cargo build --release
```

The programs are `target/release/needle` and `target/release/needle-cli`.

## How it is put together

| Folder | Purpose |
|---|---|
| `crates/core` | The analysis engine. No interface, no storage; use it as a library |
| `crates/library` | Folder scanning, background workers, result cache, export |
| `crates/app` | The desktop app |
| `crates/cli` | The command-line tool |
| `training` | Scripts that produce the models in `crates/core/models` |

Decoding streams through the meters and a resampler into two spectral front ends: one for rhythm and timbre, one for pitch. Each proposes candidates, and small neural networks (131 KB in total) pick between them.

To add a measurement, compute it in `Engine::describe`, carry it through `Evidence`, and expose it on `Analysis`. Raise `ENGINE_VERSION` in `crates/library` so cached results are redone.

To retrain:

```
python training/make_lists.py paths.txt /path/to/samples list.txt
cargo run --release -p needle-core --example dump -- 8 < list.txt > training/data/samples.ndjson
python training/train.py training/data crates/core/models          # scores on held-out packs
python training/train.py training/data crates/core/models --final  # refit on everything
```

## Licence

MIT. The bundled fonts, Fira Sans and Roboto Condensed, are under the [SIL Open Font License](crates/app/assets/OFL.txt).
