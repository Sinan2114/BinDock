//! Shared types and helpers: validation, crypto, unit generation, paths.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, Key, KeyInit, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_MIN: u16 = 10100;
pub const PORT_MAX: u16 = 10999;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSpec {
    pub name: String,
    pub port: u16,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_health")]
    pub health_path: String,
    #[serde(default = "default_mem")]
    pub memory_mb: u32,
    #[serde(default = "default_cpu")]
    pub cpu_percent: u32,
    #[serde(default = "default_public")]
    pub public_mode: String, // private | domain | port
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub backup_paths: Vec<String>,
}
fn default_health() -> String { "/health".into() }
fn default_mem() -> u32 { 256 }
fn default_cpu() -> u32 { 50 }
fn default_public() -> String { "private".into() }

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.chars().next().map(|c| c.is_ascii_lowercase()).unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.ends_with('-')
        && !name.contains("--")
}

pub fn valid_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
        && !v.contains("..")
}

pub fn valid_env_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64
        && k.chars().next().map(|c| c.is_ascii_uppercase() || c == '_').unwrap_or(false)
        && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

pub fn valid_env_value(v: &str) -> bool {
    !v.chars().any(|c| c == '\n' || c == '\r' || c == '\0')
}

pub fn valid_health_path(p: &str) -> bool {
    p.starts_with('/') && p.len() <= 512
        && !p.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn valid_domain(d: &str) -> bool {
    if d.is_empty() || d.len() > 253 || !d.is_ascii() { return false; }
    if d.starts_with('.') || d.ends_with('.') || d.contains("..") { return false; }
    d.split('.').all(|label| {
        !label.is_empty() && label.len() <= 63
            && !label.starts_with('-') && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

pub fn valid_arg(a: &str) -> bool {
    a.len() <= 4096 && !a.chars().any(|c| c.is_control())
}

pub fn valid_backup_path(p: &str) -> bool {
    if p.is_empty() || p.len() > 1024 || p.chars().any(|c| c.is_control()) { return false; }
    let path = Path::new(p);
    !path.is_absolute() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Validate every field of an AppSpec. Must be called by both panel and agent
/// (the agent never trusts the panel's validation).
pub fn validate_spec(spec: &AppSpec) -> Result<(), String> {
    if !valid_name(&spec.name) {
        return Err("name must be a slug: a-z, 0-9, '-'".into());
    }
    if !(PORT_MIN..=PORT_MAX).contains(&spec.port) {
        return Err(format!("port must be {PORT_MIN}-{PORT_MAX}"));
    }
    if spec.args.len() > 64 || spec.args.iter().any(|a| !valid_arg(a)) {
        return Err("args must be <=64 entries without control characters".into());
    }
    if !valid_health_path(&spec.health_path) {
        return Err("health_path must start with / and contain no whitespace/control chars".into());
    }
    if spec.memory_mb == 0 || spec.memory_mb > 65536
        || spec.cpu_percent == 0 || spec.cpu_percent > 400 {
        return Err("memory_mb/cpu_percent out of range".into());
    }
    if !["private", "domain", "port"].contains(&spec.public_mode.as_str()) {
        return Err("public_mode must be private|domain|port".into());
    }
    if let Some(d) = &spec.domain {
        if !valid_domain(d) {
            return Err("invalid domain".into());
        }
    }
    if spec.backup_paths.len() > 64 || spec.backup_paths.iter().any(|p| !valid_backup_path(p)) {
        return Err("backup_paths must be relative to DATA_DIR".into());
    }
    Ok(())
}

/// Quote one argument for a systemd ExecStart line. Rejecting control chars is
/// done by validate_spec; this additionally escapes unit specifiers/vars.
pub fn systemd_quote_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c if c.is_control() => { /* dropped; validate_spec rejects these */ }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Deterministic system user name for an app (<= 32 chars on Linux).
pub fn app_user(name: &str) -> String {
    let full = format!("app-{name}");
    if full.len() <= 32 { return full; }
    let short: String = name.chars().take(17).collect();
    format!("app-{short}-{}", &sha256_hex(name.as_bytes())[..8])
}

/// First free port in [PORT_MIN, PORT_MAX], skipping `used`.
pub fn next_port(used: &HashSet<u16>) -> Option<u16> {
    (PORT_MIN..=PORT_MAX).find(|p| !used.contains(p))
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Minimal UTC timestamp "2026-12-24T07:30:00Z" from unix secs (no chrono dep).
pub fn fmt_ts(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .expect("/dev/urandom");
    buf
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn new_token(prefix: &str) -> String {
    format!("{prefix}_{}", hex(&random_bytes(24)))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// Constant-time-ish equality for equal-length hex hashes.
pub fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() { return false; }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) { diff |= x ^ y; }
    diff == 0
}

/// Token scopes, ordered: read < deploy < admin. `access` is for app gateway tokens only.
pub fn scope_allows(granted: &str, required: &str) -> bool {
    let rank = |s: &str| match s { "read" => 1, "deploy" => 2, "admin" => 3, _ => 0 };
    rank(granted) >= rank(required) && rank(required) > 0
}

// --- secret encryption (ChaCha20-Poly1305, master key file) ---
pub fn encrypt_secret(master_key: &[u8; 32], plaintext: &str) -> String {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(master_key));
    let nonce_bytes = random_bytes(12);
    let ct = cipher.encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
        .expect("encrypt");
    format!("v1:{}:{}", B64.encode(&nonce_bytes), B64.encode(ct))
}

pub fn decrypt_secret(master_key: &[u8; 32], stored: &str) -> Option<String> {
    let mut parts = stored.splitn(3, ':');
    if parts.next()? != "v1" { return None; }
    let nonce = B64.decode(parts.next()?).ok()?;
    let ct = B64.decode(parts.next()?).ok()?;
    if nonce.len() != 12 || ct.len() < 16 { return None; }
    let cipher = ChaCha20Poly1305::new(Key::from_slice(master_key));
    let pt = cipher.decrypt(Nonce::from_slice(&nonce), ct.as_ref()).ok()?;
    String::from_utf8(pt).ok()
}

// --- filesystem layout ---
#[derive(Clone, Debug)]
pub struct Layout { pub home: PathBuf }
impl Layout {
    pub fn new(home: PathBuf) -> Self { Self { home } }
    pub fn db(&self) -> PathBuf { self.home.join("panel.db") }
    pub fn master_key(&self) -> PathBuf { self.home.join("master.key") }
    pub fn admin_token_file(&self) -> PathBuf { self.home.join("admin-token.txt") }
    pub fn socket(&self) -> PathBuf { self.home.join("agent.sock") }
    pub fn staging(&self) -> PathBuf { self.home.join("staging") }
    pub fn app_dir(&self, name: &str) -> PathBuf { self.home.join("apps").join(name) }
    pub fn releases_dir(&self, name: &str) -> PathBuf { self.app_dir(name).join("releases") }
    pub fn release_bin(&self, name: &str, version: &str) -> PathBuf {
        self.releases_dir(name).join(version).join("app")
    }
    pub fn current_link(&self, name: &str) -> PathBuf { self.app_dir(name).join("current") }
    pub fn data_dir(&self, name: &str) -> PathBuf { self.app_dir(name).join("data") }
    pub fn env_file(&self, name: &str) -> PathBuf { self.app_dir(name).join("env.vars") }
    /// Per-app sandbox env prefix (venv-style): pip/npm/binary deps live here.
    pub fn env_dir(&self, name: &str) -> PathBuf { self.app_dir(name).join("env") }
    /// Root-owned pack hash marker (kept outside the app-writable env dir).
    pub fn pack_hash_file(&self, name: &str) -> PathBuf { self.app_dir(name).join("run").join("pack.hash") }
    pub fn log_file(&self, name: &str) -> PathBuf { self.app_dir(name).join("logs").join("app.log") }
    pub fn pid_file(&self, name: &str) -> PathBuf { self.app_dir(name).join("run").join("pid") }
}

pub fn write_0600(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let mut f = std::fs::OpenOptions::new()
        .write(true).create(true).truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    f.write_all(contents)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))
}

pub fn lookup_uid(user: &str) -> Option<u32> {
    let c = CString::new(user).ok()?;
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwnam_r(c.as_ptr(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result)
    };
    if rc == 0 && !result.is_null() { Some(pwd.pw_uid) } else { None }
}

/// Returns (uid, primary gid) of a user.
pub fn lookup_user(user: &str) -> Option<(u32, u32)> {
    let c = CString::new(user).ok()?;
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwnam_r(c.as_ptr(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result)
    };
    if rc == 0 && !result.is_null() { Some((pwd.pw_uid, pwd.pw_gid)) } else { None }
}

pub fn lookup_gid(group: &str) -> Option<u32> {
    let c = CString::new(group).ok()?;
    let mut grp: libc::group = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut result: *mut libc::group = std::ptr::null_mut();
    let rc = unsafe {
        libc::getgrnam_r(c.as_ptr(), &mut grp, buf.as_mut_ptr(), buf.len(), &mut result)
    };
    if rc == 0 && !result.is_null() { Some(grp.gr_gid) } else { None }
}

pub fn chown_path(path: &Path, uid: u32, gid: u32) -> std::io::Result<()> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let rc = unsafe { libc::chown(c.as_ptr(), uid, gid) };
    if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// Generate the hardened systemd unit for an app. Pure function (unit-tested).
pub fn systemd_unit(spec: &AppSpec, layout: &Layout, version: &str) -> String {
    let name = &spec.name;
    let run_user = app_user(name);
    let version = if valid_version(version) { version } else { "dev" };
    let exec = layout.current_link(name).join("app");
    let args = if spec.args.is_empty() {
        String::new()
    } else {
        format!(" {}", spec.args.iter().map(|a| systemd_quote_arg(a)).collect::<Vec<_>>().join(" "))
    };
    format!(
"[Unit]
Description=BinDock app {name}
After=network.target

[Service]
Type=simple
User={run_user}
Group={run_user}
WorkingDirectory={data}
ExecStart={exec}{args}
Environment=PORT={port}
Environment=HOST=127.0.0.1
Environment=APP_NAME={name}
Environment=DATA_DIR={data}
Environment=HOME={data}
Environment=BINDOCK_VERSION={version}
Environment=PATH={envdir}/bin:/usr/local/bin:/usr/bin:/bin
Environment=VIRTUAL_ENV={envdir}
Environment=BINDOCK_ENV_DIR={envdir}
Environment=BINDOCK_FILES_DIR={files}
EnvironmentFile={env}
Restart=on-failure
RestartSec=2
MemoryMax={mem}M
CPUQuota={cpu}%
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ReadWritePaths={data}
LimitNOFILE=4096

[Install]
WantedBy=multi-user.target
",
        data = layout.data_dir(name).display(),
        exec = exec.display(),
        env = layout.env_file(name).display(),
        envdir = layout.env_dir(name).display(),
        files = layout.current_link(name).join("files").display(),
        port = spec.port,
        mem = spec.memory_mb,
        cpu = spec.cpu_percent,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_name("fb-ultra"));
        assert!(valid_name("a"));
        assert!(valid_name("app2"));
        assert!(!valid_name(""));
        assert!(!valid_name("-app"));
        assert!(!valid_name("app-"));
        assert!(!valid_name("App"));
        assert!(!valid_name("app_name"));
        assert!(!valid_name("../etc"));
        assert!(!valid_name("a--b"));
    }

    #[test]
    fn versions() {
        assert!(valid_version("v1.2.3"));
        assert!(valid_version("2026-12-24_a"));
        assert!(!valid_version("../x"));
        assert!(!valid_version("a/b"));
        assert!(!valid_version(""));
    }

    #[test]
    fn ports() {
        let used: HashSet<u16> = [10100, 10101, 10103].into_iter().collect();
        assert_eq!(next_port(&used), Some(10102));
        let full: HashSet<u16> = (PORT_MIN..=PORT_MAX).collect();
        assert_eq!(next_port(&full), None);
        assert_eq!(next_port(&HashSet::new()), Some(PORT_MIN));
    }

    #[test]
    fn scopes() {
        assert!(scope_allows("admin", "read"));
        assert!(scope_allows("deploy", "read"));
        assert!(scope_allows("deploy", "deploy"));
        assert!(!scope_allows("read", "deploy"));
        assert!(!scope_allows("access", "read"));
        assert!(!scope_allows("admin", "access"));
    }

    #[test]
    fn secret_roundtrip() {
        let key = [7u8; 32];
        let stored = encrypt_secret(&key, "cookie=abc; token=xyz");
        assert!(!stored.contains("abc"));
        assert_eq!(decrypt_secret(&key, &stored).unwrap(), "cookie=abc; token=xyz");
        assert!(decrypt_secret(&[9u8; 32], &stored).is_none());
        assert!(decrypt_secret(&key, "garbage").is_none());
        // malformed nonce length must not panic
        assert!(decrypt_secret(&key, "v1:AAAA:AAAAAAAAAAAAAAAAAAAAAA==").is_none());
    }

    fn demo_spec(args: Vec<String>) -> AppSpec {
        AppSpec {
            name: "demo".into(), port: 10110, args,
            health_path: "/health".into(), memory_mb: 128, cpu_percent: 25,
            public_mode: "private".into(), domain: None, backup_paths: vec![],
        }
    }

    #[test]
    fn unit_is_hardened() {
        let spec = demo_spec(vec!["serve".into()]);
        let unit = systemd_unit(&spec, &Layout::new(PathBuf::from("/var/lib/bindock")), "v1.2.3");
        for needle in ["User=app-demo", "MemoryMax=128M", "CPUQuota=25%",
                       "ProtectSystem=strict", "PrivateTmp=true", "NoNewPrivileges=true",
                       "Restart=on-failure", "Environment=PORT=10110",
                       "Environment=HOST=127.0.0.1",
                       "Environment=DATA_DIR=/var/lib/bindock/apps/demo/data",
                       "Environment=BINDOCK_VERSION=v1.2.3",
                       "ExecStart=/var/lib/bindock/apps/demo/current/app \"serve\""] {
            assert!(unit.contains(needle), "missing {needle} in:\n{unit}");
        }
    }

    #[test]
    fn unit_escapes_args_and_rejects_injection() {
        let spec = demo_spec(vec!["a b".into(), "x\nUser=root".into()]);
        assert!(validate_spec(&spec).is_err());
        // quoting escapes spaces, %, $ and quotes
        assert_eq!(systemd_quote_arg("a b"), "\"a b\"");
        assert_eq!(systemd_quote_arg("%h$\"\\"), "\"%%h$$\\\"\\\\\"");
        let ok = demo_spec(vec!["--name=my app".into(), "50%".into()]);
        assert!(validate_spec(&ok).is_ok());
        let unit = systemd_unit(&ok, &Layout::new(PathBuf::from("/srv/bindock")), "v1");
        assert!(unit.contains("ExecStart=/srv/bindock/apps/demo/current/app \"--name=my app\" \"50%%\""));
    }

    #[test]
    fn validation_helpers() {
        assert!(valid_health_path("/health"));
        assert!(!valid_health_path("/health\r\nX: y"));
        assert!(!valid_health_path("health"));
        assert!(valid_domain("app.example.com"));
        assert!(!valid_domain("bad domain"));
        assert!(!valid_domain("-bad.example"));
        assert!(valid_env_value("hello world"));
        assert!(!valid_env_value("a\nb"));
        assert!(valid_backup_path("uploads"));
        assert!(!valid_backup_path("../etc"));
        assert!(!valid_backup_path("/etc"));
        assert!(app_user("demo").len() <= 32);
        let long = "a".repeat(40);
        assert!(app_user(&long).len() <= 32);
        assert!(valid_name(&long));
    }

    #[test]
    fn timestamps() {
        assert_eq!(fmt_ts(0), "1970-01-01T00:00:00Z");
        assert_eq!(fmt_ts(1_767_225_600), "2026-01-01T00:00:00Z");
    }
}
