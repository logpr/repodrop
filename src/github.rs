use crate::{preserve_executable, Repository};
use anyhow::{bail, ensure, Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::{
    blocking::{Client, Response},
    StatusCode, Url,
};
use serde::{de::DeserializeOwned, Deserialize};
use std::{
    collections::HashSet,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};

const WORKERS: usize = 8;
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;
const MAX_METADATA: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
struct Commit {
    sha: String,
    commit: CommitDetails,
}
#[derive(Deserialize)]
struct CommitDetails {
    tree: TreeRef,
}
#[derive(Deserialize)]
struct TreeRef {
    sha: String,
}
#[derive(Deserialize)]
struct Tree {
    tree: Vec<Entry>,
    truncated: bool,
}
#[derive(Deserialize)]
struct Entry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    size: Option<u64>,
}
struct DownloadFile {
    path: PathBuf,
    size: u64,
    executable: bool,
}
struct Manifest {
    files: Vec<DownloadFile>,
    total: u64,
    submodules: usize,
}

fn safe_path(value: &str) -> Result<PathBuf> {
    ensure!(!value.is_empty(), "empty repository path");
    for part in value.split('/') {
        ensure!(
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains(['\\', ':'])
                && !part.chars().any(char::is_control),
            "unsafe repository path: {value:?}"
        );
    }
    Ok(PathBuf::from(value))
}

fn manifest(tree: Tree) -> Result<Manifest> {
    // Never report success after receiving only part of a repository.
    ensure!(
        !tree.truncated,
        "GitHub truncated the file list; repository is too large for a complete direct download"
    );
    ensure!(
        tree.tree.len() <= MAX_ENTRIES,
        "repository exceeds the 100,000 entry limit"
    );
    let mut result = Manifest {
        files: Vec::new(),
        total: 0,
        submodules: 0,
    };
    let mut paths = HashSet::new();
    for entry in tree.tree {
        let path = safe_path(&entry.path)?;
        ensure!(
            paths.insert(path.clone()),
            "duplicate repository path: {:?}",
            entry.path
        );
        match (entry.kind.as_str(), entry.mode.as_str()) {
            ("tree", "040000") => (),
            ("commit", "160000") => result.submodules += 1,
            ("blob", "100644" | "100755") => {
                let size = entry.size.context("missing file size in GitHub response")?;
                ensure!(
                    size <= MAX_FILE,
                    "file exceeds the 512 MiB limit: {:?}",
                    entry.path
                );
                result.total = result
                    .total
                    .checked_add(size)
                    .context("repository size overflow")?;
                ensure!(
                    result.total <= MAX_TOTAL,
                    "repository exceeds the 2 GiB limit"
                );
                result.files.push(DownloadFile {
                    path,
                    size,
                    executable: entry.mode == "100755",
                });
            }
            _ => bail!(
                "unsupported repository entry (symlink or special file): {:?}",
                entry.path
            ),
        }
    }
    ensure!(!result.files.is_empty(), "repository has no regular files");
    let files: HashSet<_> = result.files.iter().map(|file| &file.path).collect();
    for path in &paths {
        for parent in path.ancestors().skip(1) {
            ensure!(
                !files.contains(&parent.to_path_buf()),
                "file/directory path conflict: {}",
                path.display()
            );
        }
    }
    Ok(result)
}

struct GitHub {
    client: Client,
    api: Url,
    raw: Url,
    token: Option<String>,
}

impl GitHub {
    fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent(concat!("repodrop/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .timeout(Duration::from_secs(120))
                .pool_max_idle_per_host(WORKERS)
                .build()?,
            api: Url::parse("https://api.github.com/")?,
            raw: Url::parse("https://raw.githubusercontent.com/")?,
            token: env::var("GITHUB_TOKEN")
                .ok()
                .filter(|value| !value.is_empty()),
        })
    }

    fn get(&self, url: Url, api: bool) -> Result<Response> {
        for attempt in 0..3 {
            let mut request = self.client.get(url.clone());
            if api {
                request = request
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28");
                // The token is sent only to the API, never to the raw file host.
                if let Some(token) = &self.token {
                    request = request.bearer_auth(token);
                }
            }
            match request.send() {
                Ok(response) => {
                    let status = response.status();
                    if status.is_success() {
                        return Ok(response);
                    }
                    if status == StatusCode::TOO_MANY_REQUESTS
                        || (status == StatusCode::FORBIDDEN
                            && response
                                .headers()
                                .get("x-ratelimit-remaining")
                                .is_some_and(|v| v == "0"))
                    {
                        bail!("GitHub rate limit reached; try again later or set GITHUB_TOKEN for API requests");
                    }
                    if !status.is_server_error() || attempt == 2 {
                        bail!(
                            "GitHub returned {status} for {url}; check repository access and name"
                        );
                    }
                }
                Err(error) => {
                    if attempt == 2 || !(error.is_connect() || error.is_timeout()) {
                        return Err(error).context("could not download from GitHub");
                    }
                }
            }
            thread::sleep(Duration::from_millis(250 * (1 << attempt)));
        }
        unreachable!()
    }

    fn json<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let mut response = self.get(url, true)?.take(MAX_METADATA + 1);
        let mut bytes = Vec::new();
        response
            .read_to_end(&mut bytes)
            .context("could not read GitHub metadata")?;
        ensure!(
            bytes.len() as u64 <= MAX_METADATA,
            "GitHub metadata exceeds the 32 MiB limit"
        );
        serde_json::from_slice(&bytes).context("invalid GitHub metadata")
    }

    fn snapshot(&self, repo: &Repository<'_>) -> Result<(String, Manifest)> {
        // Omitting sha selects the default branch; raw URLs then use this immutable commit.
        let commits: Vec<Commit> = self.json(self.api.join(&format!(
            "repos/{}/{}/commits?per_page=1",
            repo.owner, repo.name
        ))?)?;
        let commit = commits.first().context("repository has no commits")?;
        for sha in [&commit.sha, &commit.commit.tree.sha] {
            ensure!(
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|c| c.is_ascii_hexdigit()),
                "invalid commit/tree SHA from GitHub"
            );
        }
        let tree: Tree = self.json(self.api.join(&format!(
            "repos/{}/{}/git/trees/{}?recursive=1",
            repo.owner, repo.name, commit.commit.tree.sha
        ))?)?;
        Ok((commit.sha.clone(), manifest(tree)?))
    }

    fn raw_url(&self, repo: &Repository<'_>, commit: &str, path: &Path) -> Result<Url> {
        let mut url = self.raw.clone();
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid raw URL"))?
            .pop_if_empty()
            .extend([repo.owner, repo.name, commit])
            .extend(
                path.iter()
                    .map(|part| part.to_str().expect("validated UTF-8 path")),
            );
        Ok(url)
    }

    fn file(
        &self,
        repo: &Repository<'_>,
        commit: &str,
        file: &DownloadFile,
        destination: &Path,
    ) -> Result<()> {
        let url = self.raw_url(repo, commit, &file.path)?;
        let mut response = self.get(url, false)?.take(file.size + 1);
        let path = destination.join(&file.path);
        let mut output = crate::create_new(&path)?;
        let mut copied = 0;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let count = response
                .read(&mut buffer)
                .context("file download interrupted")?;
            if count == 0 {
                break;
            }
            copied += count as u64;
            ensure!(copied <= file.size, "file exceeds its declared size");
            output.write_all(&buffer[..count])?;
        }
        ensure!(
            copied == file.size,
            "incomplete file: expected {} bytes, got {copied}",
            file.size
        );
        output.flush()?;
        preserve_executable(&path, if file.executable { 0o755 } else { 0o644 })
    }

    fn files(
        &self,
        repo: &Repository<'_>,
        commit: &str,
        manifest: &Manifest,
        destination: &Path,
        progress: &ProgressBar,
    ) -> Result<()> {
        // Prepare all directories before workers write files; no symlinks are admitted.
        for file in &manifest.files {
            fs::create_dir_all(
                destination
                    .join(&file.path)
                    .parent()
                    .context("invalid file path")?,
            )?;
        }
        let next = AtomicUsize::new(0);
        let cancelled = AtomicBool::new(false);
        let error = Mutex::new(None);
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..WORKERS.min(manifest.files.len()) {
                handles.push(scope.spawn(|| {
                    while !cancelled.load(Ordering::Relaxed) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(file) = manifest.files.get(index) else {
                            break;
                        };
                        if let Err(failure) = self.file(repo, commit, file, destination) {
                            cancelled.store(true, Ordering::Relaxed);
                            let mut first = error.lock().unwrap();
                            if first.is_none() {
                                *first = Some(failure.context(format!(
                                    "could not download {}",
                                    file.path.display()
                                )));
                            }
                            break;
                        }
                        progress.inc(1);
                    }
                }));
            }
            for handle in handles {
                if handle.join().is_err() {
                    cancelled.store(true, Ordering::Relaxed);
                    let mut first = error.lock().unwrap();
                    if first.is_none() {
                        *first = Some(anyhow::anyhow!("download worker failed"));
                    }
                }
            }
        });
        if let Some(error) = error.into_inner().unwrap() {
            return Err(error);
        }
        Ok(())
    }
}

pub(crate) fn download(repo: &Repository<'_>, destination: &Path) -> Result<()> {
    let github = GitHub::new()?;
    let (commit, manifest) = github.snapshot(repo)?;
    println!(
        "Downloading {} files ({:.1} MiB, up to {WORKERS} at once)...",
        manifest.files.len(),
        manifest.total as f64 / 1_048_576.0
    );
    if manifest.submodules > 0 {
        eprintln!(
            "Skipping {} submodule(s); their external contents are not included.",
            manifest.submodules
        );
    }
    let progress = ProgressBar::new(manifest.files.len() as u64);
    progress.set_style(ProgressStyle::with_template(
        "{spinner} {wide_bar} {pos}/{len} files [{elapsed_precise}]",
    )?);
    progress.enable_steady_tick(Duration::from_millis(100));
    let result = github.files(repo, &commit, &manifest, destination, &progress);
    progress.finish_and_clear();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{net::TcpListener, sync::Arc, time::Instant};

    fn entry(path: &str, size: u64) -> Entry {
        Entry {
            path: path.into(),
            kind: "blob".into(),
            mode: "100644".into(),
            size: Some(size),
        }
    }
    fn tree(entries: Vec<Entry>) -> Tree {
        Tree {
            tree: entries,
            truncated: false,
        }
    }

    // Each request is handled independently, so tests exercise real simultaneous HTTP reads.
    fn mock_server(
        count: usize,
        handler: impl Fn(&str) -> (u16, Vec<u8>) + Send + Sync + 'static,
    ) -> (GitHub, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let handler = Arc::new(handler);
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut requests = Vec::new();
            while requests.len() < count {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        let handler = handler.clone();
                        requests.push(thread::spawn(move || {
                            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                            let mut request = Vec::new();
                            let mut byte = [0];
                            while !request.ends_with(b"\r\n\r\n") {
                                socket.read_exact(&mut byte).unwrap();
                                request.push(byte[0]);
                                assert!(request.len() < 16384);
                            }
                            let (status, body) = handler(std::str::from_utf8(&request).unwrap());
                            write!(socket, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                            socket.write_all(&body).unwrap();
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "missing mock HTTP requests");
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            for request in requests {
                request.join().unwrap();
            }
        });
        (
            GitHub {
                client: Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(5))
                    .build()
                    .unwrap(),
                api: base.clone(),
                raw: base,
                token: Some("test-token".into()),
            },
            handle,
        )
    }

    #[test]
    fn rejects_unsafe_paths_and_preserves_valid_names() {
        for path in [
            "",
            "/etc/passwd",
            "../escape",
            "src/../../escape",
            "a//b",
            "a/./b",
            "a/",
            ".GIT/config",
            "a\\b",
            "C:/file",
            "a\0b",
            "a\nb",
        ] {
            assert!(safe_path(path).is_err(), "{path:?}");
        }
        assert_eq!(
            safe_path("src/ü #?%20.txt").unwrap(),
            PathBuf::from("src/ü #?%20.txt")
        );
    }

    #[test]
    fn rejects_partial_unsafe_or_oversized_manifests() {
        assert!(manifest(Tree {
            tree: vec![entry("file", 1)],
            truncated: true
        })
        .is_err());
        assert!(manifest(tree(vec![])).is_err());
        assert!(manifest(tree(vec![entry("a", 1), entry("a", 1)])).is_err());
        assert!(manifest(tree(vec![entry("a", 1), entry("a/b", 1)])).is_err());
        assert!(manifest(tree(vec![entry("big", MAX_FILE + 1)])).is_err());
        assert!(manifest(tree(
            (0..5).map(|i| entry(&i.to_string(), MAX_FILE)).collect()
        ))
        .is_err());
        let mut link = entry("link", 10);
        link.mode = "120000".into();
        assert!(manifest(tree(vec![link])).is_err());
    }

    #[test]
    fn downloads_one_snapshot_in_parallel_without_archives_or_raw_credentials() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let seen_peak = peak.clone();
        let (github, server) = mock_server(14, move |request| {
            let path = request.split_whitespace().nth(1).unwrap();
            if path == "/repos/owner/repo/commits?per_page=1" {
                assert!(request.contains("authorization: Bearer test-token"));
                return (
                    200,
                    json!([{"sha": "a".repeat(40), "commit": {"tree": {"sha": "b".repeat(40)}}}])
                        .to_string()
                        .into_bytes(),
                );
            }
            if path == format!("/repos/owner/repo/git/trees/{}?recursive=1", "b".repeat(40)) {
                let mut entries = vec![json!({"path": "src", "mode": "040000", "type": "tree"})];
                entries.extend((0..12).map(|i| json!({"path": format!("src/{i}"), "mode": if i == 0 {"100755"} else {"100644"}, "type": "blob", "size": if i == 1 {0} else {4}})));
                return (
                    200,
                    json!({"truncated": false, "tree": entries})
                        .to_string()
                        .into_bytes(),
                );
            }
            assert!(
                path.starts_with(&format!("/owner/repo/{}/src/", "a".repeat(40))),
                "unexpected endpoint: {path}"
            );
            assert!(!request.contains("authorization:"));
            let current = active.fetch_add(1, Ordering::SeqCst) + 1;
            seen_peak.fetch_max(current, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(40));
            active.fetch_sub(1, Ordering::SeqCst);
            (
                200,
                if path.ends_with("/1") {
                    vec![]
                } else {
                    vec![0, 255, 13, 10]
                },
            )
        });
        let root = tempfile::tempdir().unwrap();
        crate::fetch_into("owner/repo", root.path(), |repo, output| {
            let (commit, manifest) = github.snapshot(repo)?;
            github.files(repo, &commit, &manifest, output, &ProgressBar::hidden())
        })
        .unwrap();
        server.join().unwrap();
        assert!((2..=WORKERS).contains(&peak.load(Ordering::SeqCst)));
        for i in 0..12 {
            assert_eq!(
                fs::read(root.path().join(format!("repo/src/{i}"))).unwrap(),
                if i == 1 { vec![] } else { vec![0, 255, 13, 10] }
            );
        }
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.path().join("repo/src/0"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
            assert_eq!(
                fs::metadata(root.path().join("repo/src/2"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
        }
    }

    #[test]
    fn encodes_raw_paths_as_segments() {
        let github = GitHub::new().unwrap();
        let repo = crate::parse_repo("owner/repo").unwrap();
        let url = github
            .raw_url(&repo, &"a".repeat(40), Path::new("src/ü #?%20.txt"))
            .unwrap();
        assert!(url.as_str().ends_with("/src/%C3%BC%20%23%3F%2520.txt"));
        assert!(url.query().is_none() && url.fragment().is_none());
    }

    #[test]
    fn failed_downloads_remove_staging_and_never_publish() {
        for body in [vec![1, 2], vec![1, 2, 3, 4], vec![]] {
            let (github, server) = mock_server(1, move |_| (200, body.clone()));
            let root = tempfile::tempdir().unwrap();
            let result = crate::fetch_into("owner/repo", root.path(), |repo, output| {
                let manifest = manifest(tree(vec![entry("file", 3)]))?;
                github.files(
                    repo,
                    &"a".repeat(40),
                    &manifest,
                    output,
                    &ProgressBar::hidden(),
                )
            });
            assert!(result.is_err());
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
            server.join().unwrap();
        }
    }

    #[test]
    fn existing_destination_prevents_any_download() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("repo")).unwrap();
        fs::write(root.path().join("repo/keep"), b"keep").unwrap();
        assert!(crate::fetch_into("owner/repo", root.path(), |_, _| panic!(
            "must not download"
        ))
        .is_err());
        assert_eq!(fs::read(root.path().join("repo/keep")).unwrap(), b"keep");
    }

    #[test]
    fn retries_server_errors_but_reports_missing_files_and_rate_limits() {
        let attempts = AtomicUsize::new(0);
        let (github, server) = mock_server(3, move |_| {
            if attempts.fetch_add(1, Ordering::SeqCst) < 2 {
                (503, vec![])
            } else {
                (200, b"ok".to_vec())
            }
        });
        assert_eq!(
            github
                .get(github.raw.clone(), false)
                .unwrap()
                .text()
                .unwrap(),
            "ok"
        );
        server.join().unwrap();
        for status in [404, 429] {
            let (github, server) = mock_server(1, move |_| (status, vec![]));
            let error = github
                .get(github.raw.clone(), false)
                .unwrap_err()
                .to_string();
            assert!(error.contains(if status == 429 { "rate limit" } else { "404" }));
            server.join().unwrap();
        }
    }
}
