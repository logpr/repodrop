use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const BEGIN: &str = "# >>> repodrop >>>";
const END: &str = "# <<< repodrop <<<";
pub const SHELLS: &[(&str, &str)] = &[
    ("bash", include_str!("../shell/repodrop.bash")),
    ("zsh", include_str!("../shell/repodrop.zsh")),
    ("fish", include_str!("../shell/repodrop.fish")),
    ("nu", include_str!("../shell/repodrop.nu")),
    ("powershell", include_str!("../shell/repodrop.ps1")),
];

#[derive(Clone)]
struct Layout {
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
    zdot: PathBuf,
    nu: PathBuf,
    powershell: PathBuf,
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

impl Layout {
    fn discover() -> Result<Self> {
        let home = absolute_env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .context("could not find an absolute home directory")?;
        let config = absolute_env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let data = absolute_env("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local/share"))
            .join("repodrop");
        let zdot = absolute_env("ZDOTDIR").unwrap_or_else(|| home.clone());
        let nu = if cfg!(windows) {
            absolute_env("APPDATA")
                .unwrap_or_else(|| home.join("AppData/Roaming"))
                .join("nushell")
        } else if cfg!(target_os = "macos") && absolute_env("XDG_CONFIG_HOME").is_none() {
            home.join("Library/Application Support/nushell")
        } else {
            config.join("nushell")
        };
        let powershell = absolute_env("REPODROP_POWERSHELL_PROFILE").unwrap_or_else(|| {
            if cfg!(windows) {
                home.join("Documents/PowerShell/profile.ps1")
            } else {
                config.join("powershell/profile.ps1")
            }
        });
        Ok(Self {
            home,
            config,
            data,
            zdot,
            nu,
            powershell,
        })
    }
    fn binary(&self) -> PathBuf {
        self.home.join(".local/bin").join(if cfg!(windows) {
            "repodrop.exe"
        } else {
            "repodrop"
        })
    }
    fn state(&self) -> PathBuf {
        self.data.join("install.json")
    }

    fn profiles(&self) -> Vec<(PathBuf, &str)> {
        let mut profiles = vec![
            (self.home.join(".bashrc"), "bash"),
            (self.zdot.join(".zshrc"), "zsh"),
            (self.config.join("fish/conf.d/repodrop.fish"), "fish"),
            (self.nu.join("config.nu"), "nu"),
            (self.powershell.clone(), "powershell"),
        ];
        // Bash reads the first existing login file. Do not create a higher-priority
        // file that would hide the user's .profile environment.
        let login = [".bash_profile", ".bash_login", ".profile"]
            .into_iter()
            .map(|name| self.home.join(name))
            .find(|p| p.exists())
            .unwrap_or_else(|| self.home.join(".profile"));
        profiles.push((login, "bash-login"));
        if self.zdot != self.home {
            profiles.push((self.home.join(".zshrc"), "zsh"));
        }
        profiles
    }
}

#[derive(Serialize, Deserialize)]
struct State {
    profiles: Vec<PathBuf>,
    hooks: Vec<PathBuf>,
    binary: PathBuf,
}

fn quote_sh(value: &Path) -> Result<String> {
    let value = value.to_str().context("installation path must be UTF-8")?;
    ensure!(
        !value.contains(['\n', '\r', '\0']),
        "invalid installation path"
    );
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}
fn quote_ps(value: &Path) -> Result<String> {
    Ok(format!(
        "'{}'",
        value
            .to_str()
            .context("installation path must be UTF-8")?
            .replace('\'', "''")
    ))
}

fn hook_filename(shell: &str) -> String {
    format!("init.{}", if shell == "powershell" { "ps1" } else { shell })
}

fn hook(shell: &str, bin: &Path) -> Result<String> {
    let source = SHELLS
        .iter()
        .find(|(name, _)| *name == shell)
        .context("unknown shell")?
        .1;
    let prefix = match shell {
        "bash" | "zsh" => {
            let bin = quote_sh(bin)?;
            format!("case \"$PATH\" in {bin}|{bin}:*) ;; *) export PATH={bin}:\"$PATH\" ;; esac\n")
        }
        "fish" => {
            // Fish single quotes escape backslash and quote, unlike POSIX shells.
            let bin = format!(
                "'{}'",
                bin.to_str()
                    .context("invalid path")?
                    .replace('\\', "\\\\")
                    .replace('\'', "\\'")
            );
            format!("if test \"$PATH[1]\" != {bin}\n    set -gx PATH {bin} $PATH\nend\n")
        }
        "nu" => format!(
            "$env.PATH = ($env.PATH | prepend {} | uniq)\n",
            serde_json::to_string(bin)?
        ),
        "powershell" => {
            let bin = quote_ps(bin)?;
            format!("if (($env:PATH -split [IO.Path]::PathSeparator)[0] -ne {bin}) {{\n    $env:PATH = {bin} + [IO.Path]::PathSeparator + $env:PATH\n}}\n")
        }
        _ => unreachable!(),
    };
    Ok(format!(
        "# Generated by repodrop install.\n{prefix}\n{source}"
    ))
}

fn loader(shell: &str, path: &Path) -> Result<String> {
    Ok(match shell {
        "bash" | "zsh" => {
            let p = quote_sh(path)?;
            format!("[ ! -f {p} ] || . {p}")
        }
        "bash-login" => {
            let p = quote_sh(path)?;
            format!("if [ -n \"${{BASH_VERSION:-}}\" ]; then\n    case $- in *i*) [ ! -f {p} ] || . {p} ;; esac\nfi")
        }
        "fish" => {
            let p = path
                .to_str()
                .context("invalid path")?
                .replace('\\', "\\\\")
                .replace('\'', "\\'");
            format!("if test -f '{p}'\n    source '{p}'\nend")
        }
        "nu" => format!("source {}", serde_json::to_string(path)?),
        "powershell" => {
            let p = quote_ps(path)?;
            format!("if (Test-Path -LiteralPath {p}) {{ . {p} }}")
        }
        _ => unreachable!(),
    })
}

fn managed(text: &str, content: Option<&str>) -> Result<String> {
    let starts: Vec<_> = text.match_indices(BEGIN).collect();
    let ends: Vec<_> = text.match_indices(END).collect();
    ensure!(
        starts.len() == ends.len() && starts.len() <= 1,
        "malformed RepoDrop markers; configuration left untouched"
    );
    let block = content
        .map(|value| format!("{BEGIN}\n{value}\n{END}\n"))
        .unwrap_or_default();
    if let (Some((start, _)), Some((end, _))) = (starts.first(), ends.first()) {
        ensure!(start < end, "malformed RepoDrop markers");
        let mut stop = end + END.len();
        if text[stop..].starts_with("\r\n") {
            stop += 2;
        } else if text[stop..].starts_with('\n') {
            stop += 1;
        }
        Ok(format!("{}{block}{}", &text[..*start], &text[stop..]))
    } else if content.is_some() {
        let separator = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        Ok(format!("{text}{separator}{block}"))
    } else {
        Ok(text.into())
    }
}

struct Update {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
    backup: bool,
}
impl Update {
    fn new(path: PathBuf, after: Vec<u8>, backup: bool) -> Result<Self> {
        // Keep a user's dotfile symlink intact, updating its target atomically.
        let path = if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            fs::canonicalize(&path).context("configuration symlink has no target")?
        } else {
            path
        };
        let before = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()))
            }
        };
        Ok(Self {
            path,
            before,
            after,
            backup,
        })
    }
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("invalid installation path")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    if let Ok(metadata) = fs::metadata(path) {
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    temp.persist(path)
        .with_context(|| format!("could not update {}", path.display()))?;
    Ok(())
}
fn apply(updates: &[Update]) -> Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    for (index, update) in updates.iter().enumerate() {
        if update.before.as_deref() == Some(&update.after) {
            continue;
        }
        let result = (|| -> Result<()> {
            if update.backup {
                if let Some(before) = &update.before {
                    let backup = update.path.with_file_name(format!(
                        "{}.repodrop-backup-{stamp}",
                        update.path.file_name().unwrap().to_string_lossy()
                    ));
                    let mut file = crate::create_new(&backup)?;
                    file.write_all(before)?;
                }
            }
            atomic_write(&update.path, &update.after)
        })();
        if let Err(error) = result {
            for previous in updates[..index].iter().rev() {
                let restore = if let Some(bytes) = &previous.before {
                    atomic_write(&previous.path, bytes)
                } else {
                    fs::remove_file(&previous.path).map_err(Into::into)
                };
                if let Err(error) = restore {
                    eprintln!("Could not restore {}: {error}", previous.path.display());
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

fn install_at(layout: &Layout, executable: &Path) -> Result<()> {
    let mut updates = Vec::new();
    let mut state = State {
        profiles: Vec::new(),
        hooks: Vec::new(),
        binary: layout.binary(),
    };
    let bin = state.binary.parent().unwrap();
    for (shell, _) in SHELLS {
        let path = layout.data.join(hook_filename(shell));
        updates.push(Update::new(
            path.clone(),
            hook(shell, bin)?.into_bytes(),
            false,
        )?);
        state.hooks.push(path);
    }
    for (path, shell) in layout.profiles() {
        let existing = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()))
            }
        };
        let hook_shell = if shell == "bash-login" { "bash" } else { shell };
        let body = loader(shell, &layout.data.join(hook_filename(hook_shell)))?;
        updates.push(Update::new(
            path.clone(),
            managed(&existing, Some(&body))?.into_bytes(),
            true,
        )?);
        state.profiles.push(path);
    }
    // Preserve previously registered paths after a change of ZDOTDIR/profile location.
    if let Ok(bytes) = fs::read(layout.state()) {
        let old: State = serde_json::from_slice(&bytes).context("invalid installation state")?;
        for path in old.profiles {
            if !state.profiles.contains(&path) {
                state.profiles.push(path);
            }
        }
    }
    let same_binary = fs::canonicalize(executable).ok() == fs::canonicalize(&state.binary).ok();
    if !same_binary {
        updates.push(Update::new(
            state.binary.clone(),
            fs::read(executable)?,
            false,
        )?);
    }
    updates.push(Update::new(
        layout.state(),
        serde_json::to_vec_pretty(&state)?,
        false,
    )?);
    apply(&updates)?;
    crate::preserve_executable(&state.binary, 0o755)?;
    Ok(())
}

fn shell_name(value: &str) -> Option<&'static str> {
    let name = Path::new(value.trim())
        .file_name()?
        .to_str()?
        .trim_start_matches('-')
        .trim_end_matches(".exe");
    match name {
        "bash" => Some("bash"),
        "zsh" => Some("zsh"),
        "fish" => Some("fish"),
        "nu" => Some("nu"),
        "pwsh" | "powershell" => Some("powershell"),
        _ => None,
    }
}
fn detect_shell() -> String {
    if let Ok(value) = env::var("REPODROP_INSTALL_SHELL") {
        if let Some(name) = shell_name(&value) {
            return name.into();
        }
    }
    // SHELL is the login shell, which can differ from the currently running one.
    #[cfg(target_os = "linux")]
    {
        let mut pid = std::process::id();
        for _ in 0..12 {
            let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) else {
                break;
            };
            let Some(parent) = status
                .lines()
                .find_map(|line| line.strip_prefix("PPid:"))
                .and_then(|value| value.trim().parse::<u32>().ok())
            else {
                break;
            };
            if parent == 0 {
                break;
            }
            pid = parent;
            if let Ok(name) = fs::read_to_string(format!("/proc/{pid}/comm")) {
                if let Some(name) = shell_name(&name) {
                    return name.into();
                }
            }
        }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let mut pid = std::process::id();
        for _ in 0..12 {
            let Ok(output) = std::process::Command::new("ps")
                .args(["-o", "ppid=", "-o", "comm=", "-p", &pid.to_string()])
                .output()
            else {
                break;
            };
            let text = String::from_utf8_lossy(&output.stdout);
            let mut fields = text.split_whitespace();
            let Some(parent) = fields.next().and_then(|value| value.parse::<u32>().ok()) else {
                break;
            };
            if let Some(name) = fields.next().and_then(shell_name) {
                return name.into();
            }
            if parent == 0 {
                break;
            }
            pid = parent;
        }
    }
    env::var("SHELL")
        .ok()
        .and_then(|value| shell_name(&value).map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

pub fn install() -> Result<()> {
    let layout = Layout::discover()?;
    let shell = detect_shell();
    install_at(&layout, &env::current_exe()?)?;
    println!("Installed {}", layout.binary().display());
    println!("Current shell: {shell}");
    println!(
        "Ready for Bash, Zsh, Fish, Nushell and PowerShell, including shells installed later."
    );
    println!("Open a new terminal and type owner/repo. No source command or PATH changes needed.");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let layout = Layout::discover()?;
    let bytes = fs::read(layout.state()).context("no RepoDrop installation found")?;
    let state: State = serde_json::from_slice(&bytes)?;
    let mut updates = Vec::new();
    for path in state.profiles {
        if path.exists() {
            let text = fs::read_to_string(&path)?;
            updates.push(Update::new(path, managed(&text, None)?.into_bytes(), true)?);
        }
    }
    apply(&updates)?;
    for path in state.hooks {
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    // Windows cannot remove a running executable; keep it and explain the remaining file.
    if let Err(error) = fs::remove_file(&state.binary) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "Shell integration removed. Remove {} after this process exits: {error}",
                state.binary.display()
            );
        }
    }
    fs::remove_file(layout.state())?;
    println!(
        "RepoDrop removed. Your other shell settings and backups were kept. Open a new terminal."
    );
    Ok(())
}

pub fn script(shell: &str) -> Result<&'static str> {
    let name = if shell == "pwsh" { "powershell" } else { shell };
    SHELLS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, source)| *source)
        .context("supported shells: bash, zsh, fish, nu, powershell")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layout(home: &Path) -> Layout {
        Layout {
            home: home.into(),
            config: home.join("custom config"),
            data: home.join("data/repodrop"),
            zdot: home.join("zsh"),
            nu: home.join("nu"),
            powershell: home.join("ps/profile.ps1"),
        }
    }
    #[test]
    fn install_is_idempotent_and_prepares_absent_shells() {
        let temp = tempfile::tempdir().unwrap();
        let layout = layout(temp.path());
        fs::write(temp.path().join(".profile"), "export KEEP=yes\n").unwrap();
        fs::write(temp.path().join(".bashrc"), "# my settings\n").unwrap();
        let binary = temp.path().join("source");
        fs::write(&binary, b"binary").unwrap();
        install_at(&layout, &binary).unwrap();
        let first = fs::read(temp.path().join(".bashrc")).unwrap();
        install_at(&layout, &binary).unwrap();
        assert_eq!(first, fs::read(temp.path().join(".bashrc")).unwrap());
        for (profile, _) in layout.profiles() {
            assert!(profile.exists(), "{}", profile.display());
        }
        assert!(!temp.path().join(".bash_profile").exists());
        assert!(fs::read_to_string(temp.path().join(".profile"))
            .unwrap()
            .starts_with("export KEEP=yes\n"));
        assert_eq!(fs::read(layout.binary()).unwrap(), b"binary");
    }
    #[test]
    fn malformed_profiles_abort_before_any_changes() {
        let temp = tempfile::tempdir().unwrap();
        let layout = layout(temp.path());
        fs::write(temp.path().join(".bashrc"), BEGIN).unwrap();
        let binary = temp.path().join("source");
        fs::write(&binary, b"binary").unwrap();
        assert!(install_at(&layout, &binary).is_err());
        assert!(!layout.data.exists());
        assert!(!layout.binary().exists());
    }
    #[test]
    fn managed_blocks_keep_surrounding_settings() {
        let initial = "# custom\nexport KEEP=yes\n";
        let updated = managed(initial, Some("load something")).unwrap();
        assert_eq!(managed(&updated, None).unwrap(), initial);
        assert_eq!(managed(&updated, Some("load something")).unwrap(), updated);
        assert!(managed(&format!("{END}\n{BEGIN}"), None).is_err());
    }
    #[test]
    fn rollback_restores_earlier_files_on_write_failure() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("first");
        fs::write(&file, b"original").unwrap();
        let blocker = root.path().join("blocked");
        fs::write(&blocker, b"not a directory").unwrap();
        let updates = vec![
            Update::new(file.clone(), b"new".to_vec(), true).unwrap(),
            Update {
                path: blocker.join("child"),
                before: None,
                after: vec![],
                backup: false,
            },
        ];
        assert!(apply(&updates).is_err());
        assert_eq!(fs::read(file).unwrap(), b"original");
    }
    #[test]
    fn powershell_hook_uses_a_script_extension() {
        assert_eq!(hook_filename("powershell"), "init.ps1");
    }

    #[test]
    fn identifies_shell_paths() {
        assert_eq!(shell_name("/usr/bin/fish"), Some("fish"));
        assert_eq!(shell_name("-zsh\n"), Some("zsh"));
        assert_eq!(shell_name("pwsh.exe"), Some("powershell"));
        assert_eq!(shell_name("sh"), None);
    }
}
