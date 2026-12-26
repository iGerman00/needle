<p align="center"><img src="docs/icon.png" width="96" alt=""></p>
<h1 align="center">Needle</h1>
<p align="center">Finds the key, BPM and type of your samples, loops and songs.</p>
<p align="center">
  <a href="https://github.com/iGerman00/needle/releases/latest"><img src="https://img.shields.io/github/v/release/iGerman00/needle?color=f3be57&label=release" alt="Latest release"></a>
  <a href="https://github.com/iGerman00/needle/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/iGerman00/needle/build.yml?branch=main" alt="Build status"></a>
  <img src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-484c4d" alt="Windows, macOS and Linux">
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/licence-MIT-9ad07e" alt="MIT licence"></a>
</p>

![The Needle window: a list of sounds with their key, BPM, length and loudness](docs/window.webp)

Add a folder and Needle analyses it in the background. Search it, sort it, play it, and drag what you like into your DAW. Your sounds never leave your computer, and Needle never changes what is in the files. It only renames them if you ask. It works offline (except optional auto-updates)

**Download: [needle.igerman.cc](https://needle.igerman.cc)**

## Shortcuts

| | |
|---|---|
| Play or pause | Space |
| Play from the start | Shift Space |
| Search, for example `kick`, `Am 128` or `120-126` | Ctrl/Cmd F |
| Copy sounds, to paste into a DAW | Ctrl/Cmd C |
| Rename the file, or add key and tempo to the names of several | F2 |
| Undo renaming, until you quit | Ctrl/Cmd Z |
| Remove from the library (the file stays) | Delete |
| Clear every filter | Esc |
| Close the window on a Mac | Cmd W |

Click a key, tempo or type to correct it.

To match keys, settings can name every key as minor or as major, so that relative keys look the same. Pitch to a key, under the Key button, shows how many semitones each sound is from it.

Closing the window keeps Needle in the tray. Settings can change that, or send it there when minimized too.

## Accuracy

| Tested on | Right |
|---|---|
| Tempo of 1,591 loops | 86% |
| Key of 571 loops | 64% |
| Root note of 141 one-shots | 87% |
| Type of 3,556 sounds | 67%, or 91% when Needle is confident |
| Tempo of 86 songs | 79 exact, 4 more at half or double time |
| Key of 46 songs | 38 exact, 5 more in a compatible key |

Loops and one-shots come from sample packs the models were not trained on, checked against the key and tempo in their file names. The [songs](training/songs_reference.txt) were also used during development, so expect a little less on others.

[bench](bench) compares Needle with librosa, Essentia and Beat This! on a public set of electronic music.

## Command line

```
needle-cli ~/Samples                    # table
needle-cli --csv ~/Samples > list.csv   # or --json
```

## Building

Needs Rust 1.95 or newer, and on Linux the ALSA headers (`libasound2-dev` or `alsa-lib`).

```
cargo build --release
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains the code, and [training](training/README.md) how to train the models on your own sounds.

## Licence

[MIT](LICENSE-MIT). The bundled fonts are under the [SIL Open Font License](crates/app/assets/OFL.txt).
