# GitMastardy

A fast, native Git client for Windows, macOS and Linux, written in Rust with [egui](https://github.com/emilk/egui).

## Features

- Commit graph of every branch, remote and tag, with stashes shown in place
- Stage, unstage and commit, down to single hunks
- File viewer with hunk, inline and side-by-side diffs, editing of the working copy, blame and file history
- Branches, tags, merge, rebase, cherry-pick, revert, reset, stash
- Pull requests on GitHub, GitLab and Forgejo: list, read, review (also line by line), CI checks, check out, create, merge and close
- Fetch, pull and push with progress and cancel
- Undo and redo of branch moves
- Commit search, repository tabs and a built-in terminal

## Requirements

`git` must be installed and on your `PATH`. GitMastardy runs it for every operation.

Pull requests also need `curl` (part of Windows, macOS and most Linux systems) and a login, which GitMastardy asks git's credential helper for (Git for Windows comes with one, Git Credential Manager). SSH keys only work for git itself. If you sign in with an access token, it needs the `repo` scope on GitHub, `api` on GitLab, or read and write for `repository` and `issue` on Forgejo.

## Download

Builds for Windows, macOS and Linux are attached to each [release](https://github.com/mastardy/gitmastardy/releases).

## Build from source

```sh
cargo build --release
```

The binary is at `target/release/gitmastardy` (`gitmastardy.exe` on Windows). Run the tests with `cargo test`.

On Linux you may need the X11/Wayland development packages that eframe uses (for example `libxkbcommon-dev` and `libgl1-mesa-dev`).

## License

MIT, see [LICENSE](LICENSE). The bundled [Phosphor](https://phosphoricons.com) icon font has its own license in `assets/phosphor-LICENSE.txt`. The [Forgejo logo](https://codeberg.org/forgejo/forgejo/src/branch/forgejo/assets/logo.svg) is by Caesar Schinas, CC BY-SA 4.0.
