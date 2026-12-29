<a href="https://weond.com"><img align="right" src="https://weond.com/brand/badge/runs-on-weond-dark.svg" alt="Runs on Weond"></a>

# RepoDrop

Type a GitHub repository name. Get its files.

```console
$ octocat/Spoon-Knife
Reading octocat/Spoon-Knife...
Downloading 3 files (0.0 MiB, up to 8 at once)...
✓ Download complete
Saved to /home/you/projects/Spoon-Knife
```

RepoDrop downloads files directly from GitHub into your current directory. It doesn't run Git or download an archive. Useful when you want to read some code, try an example, or start from a template without keeping its history.

## Install

On Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/itsvarp/repodrop/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/itsvarp/repodrop/main/install.ps1 | iex
```

The installer downloads the binary, checks its SHA-256 checksum and sets up your shell. It also prepares the other supported shells, even if you haven't installed them yet. Open a new terminal and type `owner/repo`.

You don't need to edit a profile, add a PATH entry, or run a `source` command. Switching from Bash to Zsh, Fish, Nushell or PowerShell uses the hooks already installed for your account.

Prefer to inspect the installer first? Read [install.sh](install.sh) or [install.ps1](install.ps1). Binaries and checksums are on the [releases page](https://github.com/itsvarp/repodrop/releases).

## Use it

```sh
itsvarp/repodrop
```

This creates `./repodrop`. An existing directory is left alone. RepoDrop takes the default branch at one commit, so files stay consistent even if the repository changes during the download.

The shortcut applies to a single, unquoted `owner/repo` line. Local paths keep their normal behavior. Quoted arguments, pipelines and commands with additional arguments pass through to your shell.

For scripts, use the command directly:

```sh
repodrop octocat/Spoon-Knife
```

Downloads run up to eight files at a time. Files appear in the destination after the download completes. Nothing in the repository is executed.

## Shell support

| Shell | Integration |
| --- | --- |
| Bash 4+ | Readline, interactive and login shells |
| Zsh 5.9+ | ZLE |
| Fish 3.6+ | Interactive key bindings |
| Nushell 0.117+ | Reedline |
| PowerShell 7+ | PSReadLine, all-hosts user profile |

The terminal application doesn't matter. These hooks work in terminals such as Windows Terminal, iTerm2, Ghostty and the VS Code terminal when they run a supported shell.

An already-running shell cannot receive new startup settings from a child installer; open a new tab once after installation. New shells then load the right integration themselves. Starting a shell with profiles disabled also disables the shortcut.

There is no universal hook for every shell. POSIX `sh`, Dash, cmd.exe and shells outside this table can use `repodrop owner/repo`, but don't get the bare-name shortcut. Custom Enter bindings and plugins that replace key bindings after startup can take precedence. See [shell integration](docs/shells.md) for file locations and details.

## What gets downloaded

Regular files, including executable scripts, come from the selected commit. Git history and `.git` metadata aren't included. Submodules are skipped with a message; Git LFS objects may remain pointer files. Repositories containing symbolic links are rejected.

Only public repositories are supported. If GitHub's API rate limit stops a download, try later or provide a `GITHUB_TOKEN` environment variable. The token is sent only to the API, not to the raw file host.

A file can be up to 512 MiB and a repository up to 2 GiB, with at most 100,000 tree entries. Incomplete file lists and interrupted downloads fail rather than silently leaving out files. Lots of small files still mean lots of HTTP requests; parallel downloads aren't always faster than an archive.

## Update or remove

Run the installer again to update. It replaces its own settings and backs up changed profiles without adding duplicate blocks.

```sh
repodrop uninstall
```

This removes the installed binary and shell integration. Your other settings and profile backups stay in place. On Windows, the running executable may need to be deleted after it exits.

## Build from source

With Rust and Cargo installed, run this from the source directory:

```sh
sh install.sh --source
```

This builds the binary and runs the same automatic setup. A plain `cargo build` has no effect on your shell configuration.

For development:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
uv run --no-project --with pexpect python tests/test_shell.py
```

The Rust tests cover downloads against a local HTTP server and installation in temporary directories. The terminal tests install once in an isolated home directory, open each available shell, try the shortcut and switch between shells. They also check that ordinary commands and local paths keep working. Missing shells are reported as skipped; CI requires Bash, Zsh and Fish.

Bug reports are welcome in [issues](https://github.com/itsvarp/repodrop/issues). Include your OS, shell version, the repository you tried and the error output. Don't include tokens.

[MIT](LICENSE)
