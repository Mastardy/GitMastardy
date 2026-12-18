# GitMastardy

A fast, native Git client for Windows, macOS and Linux, written in Rust with [egui](https://github.com/emilk/egui).

## Features

- Commit graph of every branch, remote and tag, with stashes shown in place
- Stage, unstage and commit, down to single hunks
- File viewer with hunk, inline and side-by-side diffs, editing of the working copy, blame and file history
- Branches, tags, merge, rebase, cherry-pick, revert, reset, stash
- Fetch, pull and push with progress and cancel
- Undo and redo of branch moves
- Commit search, repository tabs and a built-in terminal

## Requirements

`git` must be installed and on your `PATH`. GitMastardy runs it for every operation.

## Download

Builds for Windows, macOS and Linux are attached to each [release](https://github.com/mastardy/gitmastardy/releases).

## Build from source

```sh
cargo build --release
```

The binary is at `target/release/gitmastardy` (`gitmastardy.exe` on Windows). Run the tests with `cargo test`.

On Linux you may need the X11/Wayland development packages that eframe uses (for example `libxkbcommon-dev` and `libgl1-mesa-dev`).

## License

MIT, see [LICENSE](LICENSE). The bundled [Phosphor](https://phosphoricons.com) icon font has its own license in `assets/phosphor-LICENSE.txt`.
