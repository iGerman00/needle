# Needle

Needle listens to your samples, loops and songs, and tells you their key, tempo, type and character. Point it at a folder. It works through the files in the background, and you can search, sort and audition while it does.

**[needle.igerman.cc](https://needle.igerman.cc)** has downloads and a demo you can play.

It is one small native program for Windows, macOS and Linux. It runs offline, has no account, and only ever opens your audio for reading.

## What it finds

- **Tempo**, to a fraction of a BPM, with half and double time one click away
- **Key** in sharps, flats, Camelot or Open Key, and the **root note** of one-shots and 808s
- **Type**: kick, snare, clap, hat, cymbal, tom, percussion, bass, synth, pad, keys, guitar, orchestral, vocal, FX, drum loop, full mix
- **Loudness** (LUFS), true peak, stereo width, tuning offset
- **Character**: energy, dance, mood, brightness, punch, tonality

If a name already says "Bass Loop 128 BPM F#m", Needle uses that. It still listens, and tells you when the key or tempo clearly disagrees. The same goes for a key and tempo written inside the file. You can turn this off with **Trust names and tags** in Settings.

**Tags** are read from ID3, Vorbis comments, MP4, APE and RIFF INFO, also where they sit inside a WAV or AIFF. Title, artist, album, genre, year, label, composer, comment and cover appear on a card at the bottom of the right-hand panel. Click an artist, album, genre or label to find everything that shares it; the search box looks through tags too. Tempo is also taken from ACID loop chunks, where whole bars at that tempo fit the length of the file.

## Using it

Needle has two tabs.

**Library** is for sounds you own. Drop folders or files on the window, or press **Add folder**.

**Check** is for a quick look. Drop files in, or open them with Needle from your file manager. You get key, tempo and character without adding anything: Needle writes nothing down and forgets the files when it closes. **Add to library** keeps the ones you like.

| To do this | Do that |
|---|---|
| Audition | Click a sound, or use the arrow keys |
| Play or pause | Space |
| Play from the start | Shift Space |
| Search | Ctrl/Cmd F. Try `kick`, `Am 128`, `8A`, `120-126` |
| Find sounds that fit | **Goes with this**: matching keys within 6% of the tempo |
| Find sounds like this one | **Similar sounds** |
| Move sounds to your DAW | Drag them out of the list, or Ctrl/Cmd C and paste |
| Pick several | Ctrl/Cmd or Shift click, Ctrl/Cmd A |
| Correct a reading | Click the key, tempo or type beside the waveform |
| Remove sounds from the library | Delete or Backspace, or right-click. Enter confirms |
| Switch tabs | Ctrl/Cmd 1 and 2 |
| Clear every filter | Esc |

### Calling it up

Turn on **Call up with Ctrl+Alt+N** in Settings. The key brings Needle to the front with the cursor in the search box; pressing it again, or Esc, puts it away. The button beside Settings switches to a small window that fits next to a DAW.

The tray icon (menu bar on macOS) does the same with a click; its menu can also open files to check, or quit. To have the icon keep Needle ready after you close the window, turn on **Keep running when closed**. Wayland has no way to hide a window, so that setting is not offered there.

On KDE the key also starts Needle when it is closed. On Windows, macOS and other X11 desktops it works while Needle is running. On other Wayland desktops, bind a key to the command `needle` in the system settings: a second start calls up the first window.

### Corrections and where things are kept

Click a key, tempo or type to set it yourself. Tempo can be tapped. With several sounds picked, all of them are corrected. A correction outranks everything Needle hears or reads, and can be undone.

| | Linux | macOS | Windows |
|---|---|---|---|
| Corrections | `~/.local/share/Needle/corrections.json` | `~/Library/Application Support/Needle/corrections.json` | `%APPDATA%\Needle\corrections.json` |
| Results | `~/.cache/Needle/results.redb` | `~/Library/Caches/Needle/results.redb` | `%LOCALAPPDATA%\Needle\results.redb` |

Results are a cache, so a folder is only analysed once, and deleting the file costs nothing but time. Corrections cannot be recomputed: back that file up. They follow a file that is moved, by its name and size. Your audio files are never changed.

Removing a sound never touches the file either. Needle remembers it in `removed.json`, beside the corrections, so that scanning its folder again does not bring it back. To undo that, right-click the folder and choose **Bring back removed sounds**, or add the file again.

## Accuracy

No detector is always right. Needle shows how sure it is ("certain", "likely", "best guess"), and leaves a value out when the audio does not support one.

Where no key is clear, press **Guess** to see the nearest one with a question mark, or turn on **Guess unclear keys** in Settings to see them everywhere. Clicking the key lists the three closest, and picking one sets it. The × beside a guess drops it, and **No key** in the same panel marks a sound as having none, so it is never guessed again. Take guesses as a starting point: in a spot check of 67 unclear loops, "rough guess" was right for 10 of 16 and "long shot" for 10 of 51. Filters and **Goes with this** ignore guesses.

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
needle-cli --guess ~/Samples             # "Am?" where no key is clear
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
| `docs` | The website, served by GitHub Pages |
| `training` | Scripts that produce the models in `crates/core/models` |

Decoding streams through the meters and a resampler into two spectral front ends: one for rhythm and timbre, one for pitch. Each proposes candidates, and small neural networks (131 KB in total) pick between them.

To add a measurement, compute it in `Engine::describe`, carry it through `Evidence`, and expose it on `Analysis`. Raise `ENGINE_VERSION` in `crates/library` so cached results are redone.

To train the models on your own sounds, see [training/README.md](training/README.md).

## Releasing

The website links to the newest GitHub release, so every release needs files with exactly these names: `Needle-windows-x64.zip`, `Needle-macos.dmg` and `Needle-linux-x64.tar.gz`.

## Licence

MIT. The bundled fonts, Fira Sans and Roboto Condensed, are under the [SIL Open Font License](crates/app/assets/OFL.txt).
