# Shell integration

RepoDrop works at the line editor, just before Enter submits a command. A line containing only a valid `owner/repo` becomes `repodrop fetch owner/repo`. The shell still handles quoting, history, pipelines and execution. Existing local paths, including broken symlinks, aren't rewritten.

A command-not-found handler alone isn't enough: several shells treat a word containing `/` as a path and bypass that handler.

## Installation

`repodrop install` detects the calling shell from its parent processes on Linux and macOS and falls back to the login shell. The PowerShell installer identifies its own host explicitly. Detection is informational: setup prepares all five supported shells, so choosing a different shell later doesn't require running setup again.

The executable goes in `~/.local/bin`. Generated hooks and installation records go in `$XDG_DATA_HOME/repodrop`, or `~/.local/share/repodrop` when unset. Each hook puts the installation directory on PATH for its shell.

| Shell | Startup file |
| --- | --- |
| Bash | `~/.bashrc` and the first existing Bash login profile |
| Zsh | `$ZDOTDIR/.zshrc`, or `~/.zshrc` |
| Fish | `$XDG_CONFIG_HOME/fish/conf.d/repodrop.fish` |
| Nushell | The platform's Nushell configuration directory, `config.nu` |
| PowerShell | The current user's all-hosts `profile.ps1` |

The default for `XDG_CONFIG_HOME` is `~/.config`. On macOS, Nushell uses `~/Library/Application Support/nushell` when XDG isn't set. On Windows, Nushell uses `%APPDATA%/nushell`, and the PowerShell installer reads the actual profile path from `$PROFILE.CurrentUserAllHosts`.

Bash reads `.bash_profile`, `.bash_login`, then `.profile`, stopping at the first file found. RepoDrop uses that existing file rather than creating a higher-priority file that could hide your login settings. If none exists, it creates `.profile`. The added block only loads in interactive Bash sessions.

Startup entries sit between `# >>> repodrop >>>` and `# <<< repodrop <<<`. Reinstalling replaces those entries in place. Existing files get timestamped `.repodrop-backup-*` copies before changes; symlinked dotfiles keep their symlinks. If a write fails during installation, earlier writes are rolled back.

Changing the location of your configuration files after installation, or starting a shell with a custom `--rcfile`/`--config` argument, bypasses the registered files. Run `repodrop install` again after moving profiles. Switching the shell itself doesn't need this.

## Key bindings

The shortcut binds Enter and Ctrl-J in the supported interactive editing modes. Bash and Zsh cover Emacs and Vi insert mode. Fish covers default and insert mode. Nushell covers Emacs and Vi modes. PowerShell uses PSReadLine and also registers its Vi insert binding when Vi mode is active at startup.

A later plugin can replace those bindings. RepoDrop doesn't run a background watcher or continuously overwrite user bindings. Shells launched with startup files disabled don't load the hook.

The transformed command may appear in history. No hook is intended for noninteractive scripts; use the explicit `repodrop owner/repo` command there.

## Removal

`repodrop uninstall` uses the installation record to remove its marked blocks and generated hooks. It keeps everything outside those blocks, including changes made after installation. Profile backups remain available next to the originals.

Unix permits deleting a running executable. Windows may keep it locked until the process exits; if removal fails, RepoDrop prints the file to remove. Open a new terminal after uninstalling to discard functions held by an existing shell.

## References

- [Bash startup files](https://www.gnu.org/software/bash/manual/html_node/Bash-Startup-Files.html)
- [Zsh startup files](https://zsh.sourceforge.io/Doc/Release/Files.html)
- [Fish bindings](https://fishshell.com/docs/current/cmds/bind.html)
- [Nushell line editor](https://www.nushell.sh/book/line_editor.html)
- [PowerShell profiles](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_profiles)
