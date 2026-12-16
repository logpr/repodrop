use anyhow::{anyhow, bail, ensure, Context, Result};
use std::{
    env, fs,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
};

mod github;
mod install;

#[derive(Debug, PartialEq, Eq)]
struct Repository<'a> {
    owner: &'a str,
    name: &'a str,
}

fn parse_repo(input: &str) -> Result<Repository<'_>> {
    let (owner, name) = input.split_once('/').context("expected owner/repo")?;
    let ascii_alnum = |c: u8| c.is_ascii_alphanumeric();
    ensure!(
        !owner.is_empty()
            && owner.len() <= 39
            && owner.as_bytes().first().copied().is_some_and(ascii_alnum)
            && owner.as_bytes().last().copied().is_some_and(ascii_alnum)
            && owner.bytes().all(|c| ascii_alnum(c) || c == b'-'),
        "invalid GitHub owner"
    );
    ensure!(
        !name.is_empty()
            && name.len() <= 100
            && !name.eq_ignore_ascii_case(".git")
            && name != "."
            && name != ".."
            && name
                .bytes()
                .all(|c| ascii_alnum(c) || matches!(c, b'.' | b'_' | b'-')),
        "invalid GitHub repository name"
    );
    Ok(Repository { owner, name })
}

fn create_new(path: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("could not create {}", path.display()))
}

#[cfg(unix)]
fn preserve_executable(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Never preserve setuid, setgid, ownership, or writable-by-everyone bits.
    let safe = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(safe))?;
    Ok(())
}

#[cfg(not(unix))]
fn preserve_executable(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

// The destination is reserved with create_dir (fails if it already exists).
// Copy with create_new rather than rename-overwrite, even for individual files.
fn publish_tree(source: &Path, destination: &Path) -> Result<()> {
    for item in fs::read_dir(source)? {
        let item = item?;
        let from = item.path();
        let to = destination.join(item.file_name());
        let kind = item.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&to)?;
            publish_tree(&from, &to)?;
        } else if kind.is_file() {
            // Staging is on the same filesystem: hard-link without a second data copy.
            // Filesystems without hard links retain the safe create-new copy fallback.
            if fs::hard_link(&from, &to).is_ok() {
                continue;
            }
            let mut input = File::open(&from)?;
            let mut output = create_new(&to)?;
            io::copy(&mut input, &mut output)?;
            output.flush()?;
            fs::set_permissions(&to, fs::metadata(&from)?.permissions())?;
        } else {
            bail!("unexpected staging entry");
        }
    }
    Ok(())
}

fn fetch(input: &str) -> Result<()> {
    fetch_into(input, &env::current_dir()?, github::download)
}

fn fetch_into(
    input: &str,
    current: &Path,
    transfer: impl FnOnce(&Repository<'_>, &Path) -> Result<()>,
) -> Result<()> {
    let repo = parse_repo(input)?;
    let destination = current.join(repo.name);
    match fs::symlink_metadata(&destination) {
        Ok(_) => bail!("destination already exists: {}", destination.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("could not check destination"),
    }

    let staging = tempfile::Builder::new()
        .prefix(".repodrop-")
        .tempdir_in(current)?;
    let payload = staging.path().join("payload");
    fs::create_dir(&payload)?;

    println!("Reading {}/{}...", repo.owner, repo.name);
    transfer(&repo, &payload)?;

    // No destination is created until every file has downloaded successfully.
    // Never merge into or replace an existing destination.
    fs::create_dir(&destination).context("could not reserve destination directory")?;
    if let Err(error) = publish_tree(&payload, &destination) {
        // Do not recursively delete a visible destination on failure; it could contain
        // unrelated files added by another process after it was created.
        return Err(error).with_context(|| {
            format!(
                "final publication failed; partial output may remain in {}",
                destination.display()
            )
        });
    }

    println!("✓ Download complete");
    println!("Saved to {}", destination.display());
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [verb, repo] if verb == "fetch" => fetch(repo),
        [verb] if verb == "install" => install::install(),
        [verb] if verb == "uninstall" => install::uninstall(),
        [repo] if repo.contains('/') => fetch(repo),
        [verb, shell] if verb == "shell" => {
            print!("{}", install::script(shell)?);
            Ok(())
        }
        [flag] if flag == "--version" || flag == "-V" => {
            println!("repodrop {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] => {
            help();
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => {
            help();
            Ok(())
        }
        _ => Err(anyhow!("invalid arguments. See repodrop --help")),
    }
}

fn help() {
    println!("repodrop — download a GitHub repository's files.\n\n  repodrop owner/repo\n  repodrop fetch owner/repo\n  repodrop install          Set up all supported shells for this user\n  repodrop uninstall        Remove the installation and shell hooks\n  repodrop shell <name>     Print a shell hook\n\nShells: bash, zsh, fish, nu, powershell.\nAfter installation, open a terminal and type owner/repo.");
}

fn main() {
    if let Err(error) = run() {
        eprintln!("repodrop: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_exact_repo_names() {
        assert_eq!(
            parse_repo("shadcn-ui/ui").unwrap(),
            Repository {
                owner: "shadcn-ui",
                name: "ui"
            }
        );
        assert!(parse_repo("foo/a.b_c-1").is_ok());
    }

    #[test]
    fn rejects_unsafe_repo_names() {
        for invalid in [
            "",
            "foo",
            "foo/..",
            "foo/.",
            "foo/.GIT",
            "./repo",
            "foo/bar/baz",
            "foo/repo;ls",
            "foo bar/repo",
            "-foo/repo",
            "foo/repo\\evil",
        ] {
            assert!(parse_repo(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn publishes_without_overwriting() {
        let stage = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        fs::create_dir(stage.path().join("src")).unwrap();
        fs::write(stage.path().join("src/main.txt"), b"hello").unwrap();
        publish_tree(stage.path(), destination.path()).unwrap();
        assert_eq!(
            fs::read(destination.path().join("src/main.txt")).unwrap(),
            b"hello"
        );
        assert!(publish_tree(stage.path(), destination.path()).is_err());
        let conflicting_stage = tempfile::tempdir().unwrap();
        fs::write(conflicting_stage.path().join("existing"), b"new").unwrap();
        fs::write(destination.path().join("existing"), b"original").unwrap();
        assert!(publish_tree(conflicting_stage.path(), destination.path()).is_err());
        assert_eq!(
            fs::read(destination.path().join("existing")).unwrap(),
            b"original"
        );
    }
}
