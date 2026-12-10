//! The client catalog: loading (network, cache, bundle), validation and config paths.

use crate::sys::{cache_dir, exists, goos, is_local, join_slash};
use crate::{Result, err};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SOURCE: &str = "https://raw.githubusercontent.com/superkeyor/mcpkit/main/";
const LIMIT: usize = 2 << 20;

/// Where one MCP client keeps its servers, and how to detect it.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Client {
    pub label: String,
    pub path: String,
    pub key: String,
    pub format: String,
    pub shape: String,
    pub review: String,
    #[serde(rename = "override")]
    pub override_: String,
    pub resolver: String,
    pub bins: Vec<String>,
    pub mac_apps: Vec<String>,
    pub extensions: Vec<String>,
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    pub platforms: BTreeMap<String, BTreeMap<String, Client>>,
}

#[derive(Deserialize)]
struct RawCatalog {
    schema: i64,
    upstream: String,
    platforms: BTreeMap<String, BTreeMap<String, Client>>,
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

pub fn valid_name(id: &str) -> bool {
    valid_id(id)
}

fn valid_profile(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

/// Go's filepath.Clean on a slash path equals the path itself.
fn clean_slash(p: &str) -> bool {
    !p.split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
}

pub fn check_catalog(data: &[u8]) -> Result<Catalog> {
    if data.len() > LIMIT {
        return err("invalid client catalog");
    }
    let raw: RawCatalog =
        serde_json::from_slice(data).map_err(|_| crate::Error("invalid client catalog".into()))?;
    if raw.schema != 1 || raw.upstream.is_empty() {
        return err("invalid client catalog");
    }
    let platforms = raw.platforms;
    for platform in ["darwin", "linux", "windows"] {
        let Some(entries) = platforms.get(platform).filter(|e| !e.is_empty()) else {
            return err(format!("missing {platform} catalog"));
        };
        for (id, v) in entries {
            if !valid_id(id) || v.label.is_empty() || v.label.contains(['\r', '\n', '\x1b']) {
                return err("invalid client name");
            }
            if !v.review.is_empty() {
                continue;
            }
            if !is_local(&v.path) || v.path.contains(['\\', ':', '\0']) || !clean_slash(&v.path) {
                return err(format!("invalid destination for {id}"));
            }
        }
    }
    Ok(Catalog { platforms })
}

fn ext(path: &str) -> &str {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.rfind('.').map_or("", |i| &base[i..])
}

/// Whether this port's writers handle the client's format, key, shape and resolver.
pub fn supported(v: &Client) -> bool {
    let e = ext(&v.path);
    let format_ok = (v.format == "json" && (e == ".json" || e == ".jsonc"))
        || (v.format == "toml" && e == ".toml")
        || (v.format == "yaml-1.1" && e == ".yaml");
    v.review.is_empty()
        && format_ok
        && matches!(
            v.key.as_str(),
            "mcpServers" | "servers" | "mcp_servers" | "mcp"
        )
        && matches!(
            v.shape.as_str(),
            "standard" | "kimi" | "opencode" | "copilot"
        )
        && matches!(v.resolver.as_str(), "" | "hermes" | "opencode")
}

/// GET url. ureq tries one address and has no fallback between address families, so a
/// network with broken IPv6 would stall: try IPv4 first, then any family.
fn fetch(url: &str) -> Result<Vec<u8>> {
    let agent = |family| -> ureq::Agent {
        ureq::Agent::config_builder()
            .ip_family(family)
            .timeout_connect(Some(Duration::from_millis(1500)))
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into()
    };
    let mut resp = agent(ureq::config::IpFamily::Ipv4Only)
        .get(url)
        .call()
        .or_else(|_| agent(ureq::config::IpFamily::Any).get(url).call())
        .map_err(|e| crate::Error(e.to_string()))?;
    let mut b = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|e| crate::Error(e.to_string()))?;
    if b.len() > LIMIT {
        return err("catalog too large");
    }
    Ok(b)
}

/// MCPKIT_SOURCE overrides the catalog URL prefix, for tests.
fn source() -> String {
    std::env::var("MCPKIT_SOURCE").unwrap_or_else(|_| SOURCE.into())
}

fn latest() -> Result<Vec<u8>> {
    let src = source();
    #[derive(Deserialize)]
    struct Manifest {
        sha256: String,
    }
    let m: Manifest = serde_json::from_slice(&fetch(&format!("{src}latest.json"))?)
        .map_err(|e| crate::Error(e.to_string()))?;
    if m.sha256.len() != 64 || !m.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
        return err("invalid snapshot checksum");
    }
    let b = fetch(&format!("{src}snapshots/{}.json", m.sha256))?;
    if hex(&Sha256::digest(&b)) != m.sha256.to_ascii_lowercase() {
        return err("snapshot checksum mismatch");
    }
    check_catalog(&b)?;
    Ok(b)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn load(bundle: &[u8], offline: bool, notice: &mut dyn Write) -> Result<Catalog> {
    let cache = cache_dir().map(|d| d.join("mcpkit").join("clients-v1.json"));
    if !offline {
        let _ = writeln!(
            notice,
            "Checking GitHub for an updated list of supported apps…"
        );
        if let Ok(b) = latest() {
            if let Some(cache) = &cache {
                let _ = atomic_file(cache, &b, 0o600);
            }
            return check_catalog(&b);
        }
        let _ = writeln!(notice, "Using the offline list.");
    }
    if let Some(cache) = &cache
        && let Ok(b) = std::fs::read(cache)
        && let Ok(c) = check_catalog(&b)
    {
        return Ok(c);
    }
    check_catalog(bundle)
}

/// Write b to path through a synced temporary file in the same folder, then rename.
pub fn atomic_file(path: &Path, b: &[u8], mode: u32) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    create_private_dir(dir)?;
    let mut tmp = tempfile_in(dir)?;
    let result = (|| -> std::io::Result<()> {
        set_mode(&tmp.0, mode)?;
        tmp.1.write_all(b)?;
        tmp.1.sync_all()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp.0);
        return Err(e.into());
    }
    drop(tmp.1);
    std::fs::rename(&tmp.0, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp.0);
    })?;
    Ok(())
}

fn tempfile_in(dir: &Path) -> Result<(PathBuf, std::fs::File)> {
    let pid = std::process::id();
    for n in 0..1000u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let p = dir.join(format!(".mcp-{pid}-{nanos}-{n}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    err("could not create a temporary file")
}

pub fn create_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    Ok(())
}

#[allow(unused_variables)]
fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode & 0o777))?;
    }
    Ok(())
}

fn abs_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The config file of client c for the user whose home is home.
pub fn destination(home: &Path, c: &Client) -> Result<PathBuf> {
    let mut p = join_slash(home, &c.path);
    if goos() == "linux"
        && (c.path.starts_with(".config/Code/") || c.path.starts_with(".config/Claude/"))
        && let Some(xdg) = abs_env("XDG_CONFIG_HOME")
    {
        p = join_slash(&xdg, c.path.trim_start_matches(".config/"));
    }
    if goos() == "windows" {
        for (prefix, env) in [
            ("AppData/Roaming/", "APPDATA"),
            ("AppData/Local/", "LOCALAPPDATA"),
        ] {
            if let Some(rest) = c.path.strip_prefix(prefix)
                && let Some(root) = abs_env(env)
            {
                p = join_slash(&root, rest);
            }
        }
    }
    if !c.override_.is_empty() {
        if !matches!(
            c.override_.as_str(),
            "CODEX_HOME" | "GROK_HOME" | "HERMES_HOME" | "KIMI_CODE_HOME" | "COPILOT_HOME"
        ) {
            return err("unknown config directory override");
        }
        if let Ok(root) = std::env::var(&c.override_)
            && !root.is_empty()
        {
            let sep = std::path::MAIN_SEPARATOR.to_string();
            let root = root.replacen("~/", &format!("{}{sep}", home.display()), 1);
            let root = PathBuf::from(root);
            if !root.is_absolute() {
                return err("config directory override must be absolute");
            }
            p = root.join(p.file_name().unwrap_or_default());
        }
    }
    if c.resolver == "opencode" {
        let s = p.to_string_lossy().to_string();
        if let Some(short) = s.strip_suffix('c')
            && !exists(&p)
            && exists(Path::new(short))
        {
            p = PathBuf::from(short);
        }
    }
    if c.resolver == "hermes" {
        let grand = p.parent().and_then(Path::parent).and_then(Path::file_name);
        if grand.is_none_or(|g| g != "profiles") {
            let dir = p.parent().unwrap_or(home).to_path_buf();
            let name = match std::fs::read_to_string(dir.join("active_profile")) {
                Ok(s) => s.trim().to_lowercase(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e.into()),
            };
            if !name.is_empty() && name != "default" {
                if !valid_profile(&name) {
                    return err("invalid active Hermes profile");
                }
                p = dir
                    .join("profiles")
                    .join(name)
                    .join(p.file_name().unwrap_or_default());
            }
        }
    }
    Ok(p)
}
