# Working on Needle

| Folder | Purpose |
|---|---|
| `crates/core` | The analysis engine, usable as a library |
| `crates/library` | Folder scanning, background workers, result cache, export |
| `crates/app` | The desktop app |
| `crates/cli` | The command-line tool |
| `crates/web` | The engine for the website's checker. After changing it, `crates/core` or the scripts in `docs`, run `packaging/web.sh` |
| `docs` | The website, served by GitHub Pages |
| `training` | Scripts that produce the models in `crates/core/models` |

Before sending a change:

```
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

To add a measurement, compute it in `Engine::describe`, carry it through `Evidence`, and expose it on `Analysis`. Raise `ENGINE_VERSION` in `crates/library` so cached results are redone.

## Where Needle keeps its files

| | Linux | macOS | Windows |
|---|---|---|---|
| Corrections and removed sounds | `~/.local/share/Needle` | `~/Library/Application Support/Needle` | `%APPDATA%\Needle` |
| Result cache, safe to delete | `~/.cache/Needle` | `~/Library/Caches/Needle` | `%LOCALAPPDATA%\Needle` |

## Releasing

The website links to the newest GitHub release, which needs files with exactly these names: `Needle-windows-x64.zip`, `Needle-macos.dmg` and `Needle-linux-x64.tar.gz`.

`packaging/dmg.py` builds the macOS one from `Needle.app`, on any system, with the backdrop and icon places people see when they open it. Sign the whole app first, if only ad hoc (`rcodesign sign Needle.app`, or `codesign --force --sign - Needle.app` on a Mac). Without that, macOS forgets which folders Needle may read and asks at every start.
