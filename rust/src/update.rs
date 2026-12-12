//! Moves a tool's executable to its newest GitHub release: reads the latest release,
//! picks this platform's asset (`NAME-<os>-<arch>`, `.exe` on Windows), checks its
//! SHA-256 against the asset's GitHub digest or the release's `SHA256SUMS`, and
//! replaces the running executable. The Go `update` package's contract.

use crate::{Error, Result, err};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Largest executable a download may be.
pub const MAX_SIZE: u64 = 256 << 20;

/// Where a tool's releases are: `owner/repo` on GitHub. token, if set, is sent for a
/// private repository; api empty means `MCPKIT_RELEASE_API` or `https://api.github.com`.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub repo: String,
    pub token: String,
    pub api: String,
}

/// One file of a release; url is the API URL, which serves the bytes with
/// `Accept: application/octet-stream`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Asset {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub digest: Option<String>,
}

/// A GitHub release.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Release {
    #[serde(rename = "tag_name")]
    pub tag: String,
    #[serde(rename = "html_url", default)]
    pub page: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    /// The release's version: its tag without the leading v.
    pub fn version(&self) -> &str {
        self.tag.strip_prefix('v').unwrap_or(&self.tag)
    }

    /// The file named name, or an error that names the platform.
    pub fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets.iter().find(|a| a.name == name).ok_or_else(|| {
            Error(format!(
                "release {} has no {name} for {}/{}",
                self.tag,
                go_os(),
                go_arch()
            ))
        })
    }
}

/// The OS as mcpkit's build profiles (and Go) name it.
fn go_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    }
}

/// The architecture as mcpkit's build profiles (and Go) name it.
fn go_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        arch => arch,
    }
}

/// The release file of name for this platform.
pub fn asset_name(name: &str) -> String {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    format!("{name}-{}-{}{ext}", go_os(), go_arch())
}

/// GH_TOKEN, else GITHUB_TOKEN.
pub fn token_from_env() -> String {
    std::env::var("GH_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .or_else(|| std::env::var("GITHUB_TOKEN").ok())
        .unwrap_or_default()
}

impl Source {
    fn api(&self) -> String {
        let api = if !self.api.is_empty() {
            self.api.clone()
        } else {
            std::env::var("MCPKIT_RELEASE_API").unwrap_or_else(|_| "https://api.github.com".into())
        };
        api.trim_end_matches('/').to_string()
    }

    fn get(&self, url: &str, accept: &str, limit: u64) -> Result<Vec<u8>> {
        // ureq drops the Authorization header on a redirect, such as to the asset's storage.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .into();
        let mut req = agent
            .get(url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "mcpkit-update");
        if !self.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.token));
        }
        let mut resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(404)) if self.token.is_empty() => {
                return err(format!(
                    "{url}: not found (a private repository needs GH_TOKEN)"
                ));
            }
            Err(e) => return err(format!("{url}: {e}")),
        };
        let mut b = Vec::new();
        resp.body_mut()
            .with_config()
            .limit(limit + 1)
            .reader()
            .take(limit + 1)
            .read_to_end(&mut b)
            .map_err(|e| Error(format!("{url}: {e}")))?;
        if b.len() as u64 > limit {
            return err(format!("{url}: larger than {limit} bytes"));
        }
        Ok(b)
    }

    /// The newest release of the source.
    pub fn latest(&self) -> Result<Release> {
        let url = format!("{}/repos/{}/releases/latest", self.api(), self.repo);
        let b = self.get(&url, "application/vnd.github+json", 4 << 20)?;
        let r: Release = serde_json::from_slice(&b)
            .map_err(|e| Error(format!("release of {}: {e}", self.repo)))?;
        if r.tag.is_empty() {
            return err(format!("release of {} has no tag", self.repo));
        }
        Ok(r)
    }

    /// The asset's bytes, checked against its GitHub digest, else the release's
    /// SHA256SUMS; one of the two must be there.
    pub fn download(&self, r: &Release, a: &Asset) -> Result<Vec<u8>> {
        let want = match a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
            Some(d) => d.to_string(),
            None => match r.asset("SHA256SUMS") {
                Ok(sums) => sum_of(
                    &self.get(&sums.url, "application/octet-stream", 1 << 20)?,
                    &a.name,
                ),
                Err(_) => String::new(),
            },
        };
        if want.is_empty() {
            return err(format!("release {} has no checksum for {}", r.tag, a.name));
        }
        let b = self.get(&a.url, "application/octet-stream", MAX_SIZE)?;
        let got = hex(&Sha256::digest(&b));
        if got != want.to_lowercase() {
            return err(format!(
                "checksum mismatch for {}: got {got}, want {want}",
                a.name
            ));
        }
        Ok(b)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// name's hash in a SHA256SUMS file (`HASH  NAME` or `HASH *NAME` lines).
fn sum_of(sums: &[u8], name: &str) -> String {
    String::from_utf8_lossy(sums)
        .lines()
        .find_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            (f.len() == 2 && f[1].trim_start_matches('*') == name).then(|| f[0].to_string())
        })
        .unwrap_or_default()
}

/// Whether version a is newer than b (numeric dotted versions, an optional leading v;
/// anything after - or + is ignored). A version that does not parse, such as "dev", is
/// older than every release.
pub fn newer(a: &str, b: &str) -> bool {
    match (parse(a), parse(b)) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(pa), Some(pb)) => {
            for i in 0..pa.len().max(pb.len()) {
                let (x, y) = (
                    pa.get(i).copied().unwrap_or(0),
                    pb.get(i).copied().unwrap_or(0),
                );
                if x != y {
                    return x > y;
                }
            }
            false
        }
    }
}

fn parse(v: &str) -> Option<Vec<u64>> {
    let v = v.strip_prefix('v').unwrap_or(v);
    let v = v.split(['-', '+']).next().unwrap_or("");
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// The running executable, symlinks resolved.
pub fn executable() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    // Windows canonical paths carry the \\?\ prefix; a plain path reads better and works the same.
    Ok(match exe.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if !plain.starts_with("UNC") => PathBuf::from(plain),
        _ => exe,
    })
}

/// Puts data in place of the executable exe: writes a file beside it and renames it
/// over exe, which is safe while exe runs. Windows cannot replace a running executable,
/// so there exe is first renamed to exe.old (removed by the next replace).
pub fn replace(exe: &Path, data: &[u8]) -> Result<()> {
    let dir = exe.parent().ok_or_else(|| Error("no folder".into()))?;
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.update-{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, data) {
        return err(format!(
            "can't write to {} ({e}): copy the new version over {} by hand",
            dir.display(),
            exe.display()
        ));
    }
    let done = (|| -> std::io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        if cfg!(windows) {
            let old = exe.with_file_name(format!("{name}.old"));
            let _ = std::fs::remove_file(&old);
            if exe.exists() {
                std::fs::rename(exe, &old)?;
            }
        }
        std::fs::rename(&tmp, exe)
    })();
    let _ = std::fs::remove_file(&tmp);
    done.map_err(Error::from)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    /// Serves "o/r" at tag with these files on a local port; returns its URL.
    pub fn serve(tag: &str, files: Vec<(String, Vec<u8>)>, digest: bool) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tag, url) = (tag.to_string(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let body = if path == "/repos/o/r/releases/latest" {
                    let assets: Vec<serde_json::Value> = files
                        .iter()
                        .map(|(n, b)| {
                            let mut a =
                                serde_json::json!({"name": n, "url": format!("{url}/assets/{n}")});
                            if digest {
                                a["digest"] = format!("sha256:{}", hex(&Sha256::digest(b))).into();
                            }
                            a
                        })
                        .collect();
                    Some(serde_json::to_vec(&serde_json::json!({"tag_name": tag, "html_url": "https://example.test", "assets": assets})).unwrap())
                } else {
                    path.strip_prefix("/assets/")
                        .and_then(|n| files.iter().find(|(f, _)| f == n))
                        .map(|(_, b)| b.clone())
                };
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        base
    }

    #[test]
    fn newer_versions() {
        for (a, b, want) in [
            ("1.2.0", "1.1.9", true),
            ("v1.10.0", "1.9.0", true),
            ("1.2", "1.2.0", false),
            ("1.2.0", "1.3.0", false),
            ("1.0.0", "dev", true),
            ("dev", "1.0.0", false),
            ("2.0.0-rc1", "1.9.9", true),
        ] {
            assert_eq!(newer(a, b), want, "{a} {b}");
        }
    }

    #[test]
    fn download_checks_the_sum() {
        let name = asset_name("demo");
        let bin = b"new build".to_vec();
        let src = Source {
            repo: "o/r".into(),
            api: serve("v2.0.0", vec![(name.clone(), bin.clone())], true),
            ..Default::default()
        };
        let rel = src.latest().unwrap();
        assert_eq!(rel.version(), "2.0.0");
        assert_eq!(src.download(&rel, rel.asset(&name).unwrap()).unwrap(), bin);
        assert!(rel.asset("other").unwrap_err().0.contains(go_os()));
        let sums = format!("{}  {name}\n", hex(&Sha256::digest(&bin))).into_bytes();
        let src = Source {
            api: serve(
                "v2.0.0",
                vec![(name.clone(), bin.clone()), ("SHA256SUMS".into(), sums)],
                false,
            ),
            ..src
        };
        let rel = src.latest().unwrap();
        assert_eq!(src.download(&rel, rel.asset(&name).unwrap()).unwrap(), bin);
        let bad = format!("{}  {name}\n", "0".repeat(64)).into_bytes();
        let src = Source {
            api: serve(
                "v2.0.0",
                vec![(name.clone(), bin), ("SHA256SUMS".into(), bad)],
                false,
            ),
            ..src
        };
        let rel = src.latest().unwrap();
        let e = src.download(&rel, rel.asset(&name).unwrap()).unwrap_err();
        assert!(e.0.contains("checksum mismatch"), "{e}");
        let missing = Source {
            repo: "nobody/none".into(),
            ..src
        };
        assert!(missing.latest().unwrap_err().0.contains("GH_TOKEN"));
    }

    #[test]
    fn replace_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("demo");
        std::fs::write(&exe, "old").unwrap();
        replace(&exe, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
                0o755
            );
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}
