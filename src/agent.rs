//! Host agent: unix-socket JSON-lines protocol, allowlisted typed ops only.
//! No shell strings anywhere: process backend spawns the binary directly,
//! systemd backend calls systemctl/journalctl with fixed argv.
use crate::common::*;
use crate::pack::{extract_zip, is_zip, Pack};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentRequest {
    pub op: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub spec: Option<AppSpec>,
    #[serde(default)] pub version: Option<String>,
    #[serde(default)] pub staging_path: Option<String>,
    #[serde(default)] pub env: BTreeMap<String, String>,
    #[serde(default)] pub lines: Option<usize>,
    #[serde(default)] pub pack: Option<Pack>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentResponse {
    pub ok: bool,
    #[serde(default)] pub error: Option<String>,
    #[serde(default)] pub state: Option<String>, // running | stopped | unknown
    #[serde(default)] pub pid: Option<i64>,
    #[serde(default)] pub message: Option<String>,
    #[serde(default)] pub logs: Option<String>,
    #[serde(default)] pub disk_bytes: Option<u64>,
    #[serde(default)] pub disk_breakdown: Option<std::collections::BTreeMap<String, u64>>,
}
impl AgentResponse {
    fn ok() -> Self { Self { ok: true, ..Default::default() } }
    fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, error: Some(msg.into()), ..Default::default() }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Backend { Process, Systemd }

pub struct Agent {
    layout: Layout,
    backend: Backend,
    unit_dir: PathBuf,
    children: Mutex<HashMap<String, Child>>,
    /// Per-app mutexes so concurrent requests cannot interleave start/stop/deploy.
    op_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Short-lived disk usage cache: (sampled_at, total, breakdown), keyed by app.
    disk_cache: Mutex<HashMap<String, (Instant, u64, std::collections::BTreeMap<String, u64>)>>,
}

/// Client side (used by the panel).
pub fn agent_call(socket: &std::path::Path, req: &AgentRequest) -> Result<AgentResponse, String> {
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| format!("agent unreachable at {}: {e}", socket.display()))?;
    // Dependency installs can take many minutes; keep other ops short so a
    // hung agent cannot hold list/status/log requests for 15 minutes.
    let read_timeout = if req.op == "install_release" { 3600 } else { 60 };
    stream.set_read_timeout(Some(Duration::from_secs(read_timeout))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = String::new();
    BufReader::new(stream).read_line(&mut buf).map_err(|e| e.to_string())?;
    serde_json::from_str(&buf).map_err(|e| format!("bad agent response: {e}"))
}

fn peer_allowed(stream: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void, &mut len)
    };
    if rc != 0 { return false; }
    let euid = unsafe { libc::geteuid() };
    if cred.uid == 0 || cred.uid == euid { return true; }
    let user = std::env::var("BINDOCK_SOCKET_USER").unwrap_or_else(|_| "bindock".into());
    lookup_uid(&user).map(|u| u == cred.uid).unwrap_or(false)
}

fn socket_owner_setup(sock: &Path) {
    let user = std::env::var("BINDOCK_SOCKET_USER").unwrap_or_else(|_| "bindock".into());
    let group = std::env::var("BINDOCK_SOCKET_GROUP").unwrap_or_else(|_| user.clone());
    // Only root can chown. In local/dev runs both processes are the same user.
    if unsafe { libc::geteuid() } == 0 {
        if let Some((uid, primary_gid)) = lookup_user(&user) {
            let gid = lookup_gid(&group).unwrap_or(primary_gid);
            if let Err(e) = chown_path(sock, uid, gid) {
                eprintln!("warn: cannot chown agent socket to {user}:{group}: {e}");
            }
        }
    }
}

pub fn run_agent(layout: Layout, backend: Backend, unit_dir: PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(&layout.home).map_err(|e| e.to_string())?;
    let sock = layout.socket();
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o660));
    socket_owner_setup(&sock);
    eprintln!("bindock agent listening on {} (backend={})", sock.display(),
        if backend == Backend::Process { "process" } else { "systemd" });
    let agent = Arc::new(Agent {
        layout, backend, unit_dir,
        children: Mutex::new(HashMap::new()),
        op_locks: Mutex::new(HashMap::new()),
        disk_cache: Mutex::new(HashMap::new()),
    });
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let agent = agent.clone();
                std::thread::spawn(move || handle_conn(&agent, stream));
            }
            Err(e) => eprintln!("agent accept error: {e}"),
        }
    }
    Ok(())
}

fn handle_conn(agent: &Agent, stream: UnixStream) {
    if !peer_allowed(&stream) {
        return;
    }
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    let resp = match reader.read_line(&mut line) {
        Ok(_) => match serde_json::from_str::<AgentRequest>(&line) {
            Ok(req) => agent.dispatch(&req),
            Err(e) => AgentResponse::err(format!("bad request: {e}")),
        },
        Err(e) => AgentResponse::err(e.to_string()),
    };
    let mut out = stream;
    let _ = writeln!(out, "{}", serde_json::to_string(&resp).unwrap());
}

fn proc_start_ticks(pid: i64) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit(") ").next()?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // field 22 overall = index 19 after comm/state split (fields start at state=3)
    fields.get(19)?.parse().ok()
}

fn chown_recursive(path: &Path, uid: u32, gid: u32) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() { return Ok(()); }
    chown_path(path, uid, gid).map_err(|e| format!("chown {}: {e}", path.display()))?;
    if meta.is_dir() {
        for entry in std::fs::read_dir(path).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            chown_recursive(&entry.path(), uid, gid)?;
        }
    }
    Ok(())
}

fn tail_file(path: &Path, lines: usize) -> String {
    let Ok(mut f) = std::fs::File::open(path) else { return String::new(); };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let max_bytes: u64 = 512 * 1024;
    let start = len.saturating_sub(max_bytes);
    if f.seek(SeekFrom::Start(start)).is_err() { return String::new(); }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() { return String::new(); }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        if let Some(pos) = text.find('\n') {
            text = text[pos + 1..].to_string();
        }
    }
    let all: Vec<&str> = text.lines().collect();
    let from = all.len().saturating_sub(lines);
    all[from..].join("\n")
}

fn drain_capped<R: Read + Send + 'static>(mut r: R, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut data: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    if data.len() > cap * 2 {
                        let drop_n = data.len() - cap;
                        data.drain(..drop_n);
                    }
                }
                Err(_) => break,
            }
        }
        if data.len() > cap {
            let drop_n = data.len() - cap;
            data.drain(..drop_n);
        }
        data
    })
}

fn tail_lines(bytes: &[u8], n: usize) -> String {
    String::from_utf8_lossy(bytes).lines().rev().take(n).collect::<Vec<_>>()
        .into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// Normalize a pip requirement name for comparison with `pip list --format=freeze`.
fn normalize_pip_name(name: &str) -> String {
    let base = name.split_once('[').map(|(n, _)| n).unwrap_or(name);
    base.chars().map(|c| {
        if c == '_' || c == '.' { '-' } else { c.to_ascii_lowercase() }
    }).collect()
}

/// Allocated disk bytes under a path (blocks*512), not following symlinks.
fn dir_size(path: &Path, budget: &mut usize) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if *budget == 0 { return 0; }
    *budget -= 1;
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.file_type().is_symlink() { return 0; }
    if meta.is_file() { return meta.blocks() * 512; }
    if meta.is_dir() {
        let mut total = meta.blocks() * 512;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                total += dir_size(&entry.path(), budget);
            }
        }
        return total;
    }
    0
}

impl Agent {
    fn app_lock(&self, name: &str) -> Arc<Mutex<()>> {
        self.op_locks.lock().unwrap()
            .entry(name.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn dispatch(&self, req: &AgentRequest) -> AgentResponse {
        let name = if !req.name.is_empty() { req.name.clone() }
                   else if let Some(s) = &req.spec { s.name.clone() } else { String::new() };
        if !valid_name(&name) {
            return AgentResponse::err(format!("invalid app name: {name:?}"));
        }
        let mutating = matches!(req.op.as_str(),
            "install_release" | "activate" | "start" | "stop" | "restart" | "remove");
        if mutating {
            let lock = self.app_lock(&name);
            let _guard = lock.lock().unwrap();
            self.dispatch_unlocked(req, &name)
        } else {
            self.dispatch_unlocked(req, &name)
        }
    }

    fn dispatch_unlocked(&self, req: &AgentRequest, name: &str) -> AgentResponse {
        match req.op.as_str() {
            "install_release" => self.install_release(req, name),
            "activate" => self.activate(req, name),
            "start" => self.start(req, name),
            "stop" => self.stop(name),
            "restart" => {
                let stopped = self.stop(name);
                if !stopped.ok { stopped } else { self.start(req, name) }
            }
            "status" => self.status(name),
            "logs" => self.logs(name, req.lines.unwrap_or(100)),
            "remove" => self.remove(name),
            other => AgentResponse::err(format!("op not allowed: {other}")),
        }
    }

    /// Older BinDock stored env at apps/<name>/env; the new layout uses
    /// env.vars for env and apps/<name>/env as the per-app venv directory.
    /// Migrate the legacy regular file before create_dir_all("env").
    fn migrate_legacy_env(&self, name: &str) -> Result<(), String> {
        let app_dir = self.layout.app_dir(name);
        let legacy = app_dir.join("env");
        let env_file = self.layout.env_file(name);
        let Ok(meta) = std::fs::symlink_metadata(&legacy) else { return Ok(()); };
        if !meta.is_file() { return Ok(()); }
        if env_file.exists() {
            let backup = app_dir.join("env.legacy");
            std::fs::rename(&legacy, &backup)
                .map_err(|e| format!("migrate legacy env file: {e}"))?;
        } else {
            std::fs::rename(&legacy, &env_file)
                .map_err(|e| format!("migrate legacy env file: {e}"))?;
            let _ = std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn ensure_dirs(&self, name: &str) -> Result<(), String> {
        let app_dir = self.layout.app_dir(name);
        self.migrate_legacy_env(name)?;
        if self.backend == Backend::Systemd {
            // App users need traversal (not listing) through home/apps.
            let _ = std::fs::set_permissions(&self.layout.home, std::fs::Permissions::from_mode(0o711));
            let _ = std::fs::set_permissions(self.layout.home.join("apps"), std::fs::Permissions::from_mode(0o711));
        }
        for d in [&app_dir, &self.layout.data_dir(name), &app_dir.join("logs"),
                  &app_dir.join("run"), &self.layout.releases_dir(name),
                  &self.layout.env_dir(name), &self.layout.env_dir(name).join("bin")] {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // Traversal-only for app user (no listing); the app binary and data are
        // under these directories.
        let _ = std::fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o711));
        let _ = std::fs::set_permissions(self.layout.releases_dir(name), std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::set_permissions(self.layout.data_dir(name), std::fs::Permissions::from_mode(0o750));
        Ok(())
    }

    fn check_spec(&self, req: &AgentRequest, name: &str) -> Result<(), String> {
        if let Some(spec) = &req.spec {
            if spec.name != name {
                return Err("spec name does not match request name".into());
            }
            validate_spec(spec)?;
        }
        if self.backend == Backend::Systemd && req.spec.is_none() {
            return Err("systemd backend needs spec".into());
        }
        Ok(())
    }

    fn systemd_identity(&self, name: &str) -> Result<(u32, u32), String> {
        let user = app_user(name);
        let uid = match lookup_uid(&user) {
            Some(uid) => uid,
            None => {
                let out = Command::new("useradd")
                    .arg("--system").arg("--user-group").arg("--no-create-home")
                    .arg("--home-dir").arg("/nonexistent")
                    .arg("--shell").arg("/usr/sbin/nologin")
                    .arg(&user)
                    .output()
                    .map_err(|e| format!("useradd: {e}"))?;
                if !out.status.success() && lookup_uid(&user).is_none() {
                    // Group may already exist without the user.
                    let out2 = Command::new("useradd")
                        .arg("--system").arg("--no-create-home")
                        .arg("--home-dir").arg("/nonexistent")
                        .arg("--shell").arg("/usr/sbin/nologin")
                        .arg("--gid").arg(&user).arg(&user)
                        .output()
                        .map_err(|e| format!("useradd: {e}"))?;
                    if !out2.status.success() && lookup_uid(&user).is_none() {
                        return Err(format!("cannot create system user {user}: {}",
                            String::from_utf8_lossy(&out2.stderr).trim()));
                    }
                }
                lookup_uid(&user).ok_or_else(|| format!("cannot resolve user {user}"))?
            }
        };
        let gid = lookup_gid(&user).unwrap_or(uid);
        let data = self.layout.data_dir(name);
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o750));
        chown_recursive(&data, uid, gid)?;
        Ok((uid, gid))
    }

    fn write_env(&self, name: &str, env: &BTreeMap<String, String>) -> Result<(), String> {
        let mut text = String::new();
        for (k, v) in env {
            if !valid_env_key(k) || !valid_env_value(v) {
                return Err(format!("invalid env entry {k}"));
            }
            text.push_str(&format!("{k}=\"{}\"\n", v.replace('\\', "\\\\").replace('"', "\\\"")));
        }
        write_0600(&self.layout.env_file(name), text.as_bytes()).map_err(|e| e.to_string())
    }

    fn swap_current(&self, name: &str, version: &str) -> Result<(), String> {
        let target = self.layout.releases_dir(name).join(version);
        if !target.join("app").exists() {
            return Err(format!("release {version} of {name} not installed"));
        }
        let link = self.layout.current_link(name);
        let tmp = self.layout.app_dir(name).join("current.tmp");
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(&target, &tmp).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &link).map_err(|e| e.to_string())
    }

    fn current_version(&self, name: &str) -> String {
        std::fs::read_link(self.layout.current_link(name))
            .ok().and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default()
    }

    fn install_release(&self, req: &AgentRequest, name: &str) -> AgentResponse {
        let (Some(version), Some(staging_raw)) = (&req.version, &req.staging_path) else {
            return AgentResponse::err("install_release needs version and staging_path");
        };
        if !valid_version(version) {
            return AgentResponse::err(format!("invalid version: {version:?}"));
        }
        if let Err(e) = self.check_spec(req, name) { return AgentResponse::err(e); }
        // Staging must be a regular file under <home>/staging after canonicalization
        // (no lexical ".." bypass and no symlink escape).
        let staging = PathBuf::from(staging_raw);
        let meta = match std::fs::symlink_metadata(&staging) {
            Ok(m) => m,
            Err(_) => return AgentResponse::err("staging file not found under bindock staging dir"),
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            return AgentResponse::err("staging must be a regular file, not a symlink");
        }
        let staging_root = match std::fs::canonicalize(self.layout.staging()) {
            Ok(p) => p,
            Err(e) => return AgentResponse::err(format!("staging dir unavailable: {e}")),
        };
        let staging = match std::fs::canonicalize(&staging) {
            Ok(p) => p,
            Err(e) => return AgentResponse::err(format!("staging file unavailable: {e}")),
        };
        if !staging.starts_with(&staging_root) {
            return AgentResponse::err("staging file must live in bindock staging dir");
        }
        let work = (|| -> Result<String, String> {
            self.ensure_dirs(name)?;
            let dest_dir = self.layout.releases_dir(name).join(version);
            let dest_app = dest_dir.join("app");
            if dest_app.exists() {
                return Err(format!("release {version} of {name} already exists (versions are immutable)"));
            }
            let body = std::fs::read(&staging).map_err(|e| e.to_string())?;
            let mut note = format!("installed {name} {version}");
            if is_zip(&body) {
                // Extract to a temp dir first; only rename into place when whole.
                let tmp_dir = self.layout.releases_dir(name).join(format!(".tmp-{version}"));
                let _ = std::fs::remove_dir_all(&tmp_dir);
                let info = extract_zip(&body, &tmp_dir)?;
                // Defense in depth: also check embedded manifest name in the agent.
                if let Some(manifest_text) = &info.manifest {
                    let m = match crate::manifest::parse_manifest(manifest_text) {
                        Ok(m) => m,
                        Err(e) => {
                            let _ = std::fs::remove_dir_all(&tmp_dir);
                            return Err(e);
                        }
                    };
                    if m.name != name {
                        let _ = std::fs::remove_dir_all(&tmp_dir);
                        return Err(format!("zip bindock.toml name {:?} does not match app {name:?}", m.name));
                    }
                }
                // Panel-parsed pack must match the pack inside the zip, and any
                // non-empty pack (apt/pip/check) requires an explicit plan from panel.
                let zip_pack = info.pack.clone().unwrap_or_default();
                match &req.pack {
                    Some(req_pack) => {
                        if *req_pack != zip_pack {
                            let _ = std::fs::remove_dir_all(&tmp_dir);
                            return Err("pack mismatch between panel plan and zip pack.toml".into());
                        }
                    }
                    None if !zip_pack.is_empty() => {
                        let _ = std::fs::remove_dir_all(&tmp_dir);
                        return Err("zip pack.toml requires an explicit pack plan".into());
                    }
                    None => {}
                }
                if !zip_pack.is_empty() {
                    match self.install_deps(name, &zip_pack) {
                        Ok(dep_note) => note = format!("{note}; {dep_note}"),
                        Err(e) => {
                            let _ = std::fs::remove_dir_all(&tmp_dir);
                            return Err(e);
                        }
                    }
                }
                if dest_app.exists() {
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                    return Err(format!("release {version} of {name} already exists"));
                }
                std::fs::rename(&tmp_dir, &dest_dir).map_err(|e| e.to_string())?;
            } else {
                std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
                let tmp = dest_dir.join("app.tmp");
                let _ = std::fs::remove_file(&tmp);
                std::fs::copy(&staging, &tmp).map_err(|e| e.to_string())?;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| e.to_string())?;
                if dest_app.exists() {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("release {version} of {name} already exists"));
                }
                std::fs::rename(&tmp, &dest_app).map_err(|e| e.to_string())?;
            }
            self.write_env(name, &req.env)?;
            if self.backend == Backend::Systemd {
                if let Some(spec) = &req.spec { self.write_unit(spec, version)?; }
            }
            self.swap_current(name, version)?;
            self.invalidate_disk_cache(name);
            Ok(note)
        })();
        match work {
            Ok(note) => { let mut r = AgentResponse::ok();
                        r.message = Some(note); r }
            Err(e) => AgentResponse::err(e),
        }
    }

    fn cached_disk_usage(&self, name: &str) -> (u64, std::collections::BTreeMap<String, u64>) {
        if let Some((t, total, breakdown)) = self.disk_cache.lock().unwrap().get(name) {
            if t.elapsed() < Duration::from_secs(30) {
                return (*total, breakdown.clone());
            }
        }
        let mut budget = 200_000usize;
        let mut breakdown = std::collections::BTreeMap::new();
        let mut total = 0u64;
        for part in ["releases", "env", "data", "logs"] {
            let size = dir_size(&self.layout.app_dir(name).join(part), &mut budget);
            breakdown.insert(part.to_string(), size);
            total += size;
        }
        self.disk_cache.lock().unwrap().insert(
            name.to_string(), (Instant::now(), total, breakdown.clone()));
        (total, breakdown)
    }

    fn invalidate_disk_cache(&self, name: &str) {
        self.disk_cache.lock().unwrap().remove(name);
    }


    /// Run a fixed-argv command with a timeout; returns stdout on success.
    /// stdout/stderr are drained continuously on threads so large output cannot
    /// deadlock the child. The command runs in its own process group and the
    /// whole group is killed on timeout or after the command exits (so check
    /// commands/pip cannot leave background processes behind).
    fn run_timeout(&self, argv: &[String], cwd: &Path, envs: &[(&str, String)],
                   as_app_user: Option<&str>, timeout_secs: u64) -> Result<String, String> {
        if argv.is_empty() { return Err("pack: empty command".into()); }
        let (prog, args): (String, Vec<String>) = match as_app_user {
            Some(user) if unsafe { libc::geteuid() } == 0 => {
                let mut a = vec!["-u".to_string(), user.to_string(), "--".to_string()];
                a.extend(argv.iter().cloned());
                ("/usr/sbin/runuser".to_string(), a)
            }
            _ => (argv[0].clone(), argv[1..].to_vec()),
        };
        let mut cmd = Command::new(&prog);
        cmd.args(&args).current_dir(cwd)
            .env_clear()
            .env("PATH", format!("{}:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
                cwd.join("env/bin").display()))
            .env("HOME", cwd.join("data"))
            .env("DEBIAN_FRONTEND", "noninteractive")
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, v) in envs { cmd.env(k, v); }
        // Dep installs may need the host's egress proxy; pass only proxy vars.
        for k in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY", "no_proxy", "NO_PROXY"] {
            if let Ok(v) = std::env::var(k) { cmd.env(k, v); }
        }
        unsafe {
            cmd.pre_exec(|| {
                // New session + process group so timeout can kill grandchildren too.
                libc::setsid();
                Ok::<(), std::io::Error>(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
        let pid = child.id() as i32;
        let out_handle = child.stdout.take().map(|r| drain_capped(r, 64 * 1024));
        let err_handle = child.stderr.take().map(|r| drain_capped(r, 64 * 1024));
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None => {
                    if Instant::now() >= deadline {
                        unsafe { libc::kill(-pid, libc::SIGKILL); }
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = out_handle.map(|h| h.join());
                        let _ = err_handle.map(|h| h.join());
                        return Err(format!("{} timed out after {timeout_secs}s", argv[0]));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };
        // Kill any leftover background children in the command's process group.
        unsafe { libc::kill(-pid, libc::SIGKILL); }
        let stdout = out_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        let stderr = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        if status.success() {
            Ok(String::from_utf8_lossy(&stdout).into_owned())
        } else {
            Err(format!("{} failed: {}", argv.join(" "), tail_lines(&stderr, 5).trim()))
        }
    }

    fn apt_installed(&self, app_dir: &Path, pkg: &str) -> bool {
        self.run_timeout(
            &["dpkg-query".into(), "-W".into(), "-f=${Status}".into(), pkg.to_string()],
            app_dir, &[], None, 5)
            .map(|out| out.contains("install ok installed")).unwrap_or(false)
    }

    fn deps_intact(&self, name: &str, pack: &Pack, as_user: Option<&str>) -> bool {
        let app_dir = self.layout.app_dir(name);
        for pkg in &pack.apt {
            if !self.apt_installed(&app_dir, pkg) { return false; }
        }
        if !pack.pip.is_empty() {
            let env_dir = self.layout.env_dir(name);
            let pip = env_dir.join("bin/pip");
            if !pip.exists() || !env_dir.join("bin/python").exists() { return false; }
            let argv = vec![
                pip.to_string_lossy().into_owned(),
                "list".into(), "--format=freeze".into(), "--disable-pip-version-check".into(),
            ];
            let Ok(out) = self.run_timeout(&argv, &app_dir, &[], as_user, 60) else { return false; };
            let mut installed: HashMap<String, String> = HashMap::new();
            for line in out.lines() {
                let line = line.trim();
                if let Some((n, v)) = line.split_once("==") {
                    installed.insert(normalize_pip_name(n), v.trim().to_string());
                }
            }
            for req in &pack.pip {
                let Some((n, v)) = req.split_once("==") else { return false; };
                let Some(inst) = installed.get(&normalize_pip_name(n)) else { return false; };
                if !inst.eq_ignore_ascii_case(v) { return false; }
            }
        }
        true
    }

    /// Install pack dependencies: apt system-wide (skip installed), pip into
    /// the per-app env venv. Idempotent via pack hash stored under run/, but we
    /// also verify the environment is intact before skipping.
    fn install_deps(&self, name: &str, pack: &Pack) -> Result<String, String> {
        pack.validate()?;
        self.ensure_dirs(name)?;
        let app_dir = self.layout.app_dir(name);
        let env_dir = self.layout.env_dir(name);
        let hash_file = self.layout.pack_hash_file(name);
        let hash = pack.hash();
        let mut as_user_owned: Option<String> = None;
        let mut ids: Option<(u32, u32)> = None;
        // Systemd always runs deps as the app user. Process backend is dev/test,
        // but if the agent happens to run as root we still drop to the app user.
        if self.backend == Backend::Systemd
            || (self.backend == Backend::Process && unsafe { libc::geteuid() } == 0) {
            let (uid, gid) = self.systemd_identity(name)?;
            ids = Some((uid, gid));
            as_user_owned = Some(app_user(name));
        }
        let as_user = as_user_owned.as_deref();
        let hash_match = std::fs::read_to_string(&hash_file)
            .map(|h| h.trim() == hash).unwrap_or(false);
        if hash_match && self.deps_intact(name, pack, as_user) {
            self.run_checks(name, pack, as_user)?;
            return Ok("deps up to date (pack unchanged)".into());
        }
        // Pack changed or env is missing/damaged: rebuild the per-app env dir
        // from scratch so removed pip packages cannot linger.
        if env_dir.exists() {
            std::fs::remove_dir_all(&env_dir).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(env_dir.join("bin")).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(&env_dir, std::fs::Permissions::from_mode(0o755));
        if let Some((uid, gid)) = ids {
            chown_recursive(&env_dir, uid, gid)?;
        }
        let mut notes: Vec<String> = vec![];
        // --- apt (system-wide, only missing packages) ---
        if !pack.apt.is_empty() {
            let mut missing: Vec<String> = vec![];
            for pkg in &pack.apt {
                if !self.apt_installed(&app_dir, pkg) { missing.push(pkg.clone()); }
            }
            if missing.is_empty() {
                notes.push(format!("apt already present: {}", pack.apt.join(", ")));
            } else {
                if unsafe { libc::geteuid() } != 0 {
                    return Err(format!("apt packages missing ({}) and agent is not root",
                                       missing.join(", ")));
                }
                self.run_timeout(&["apt-get".into(), "update".into(), "-qq".into()],
                                 &app_dir, &[], None, 300)?;
                let mut argv = vec!["apt-get".to_string(), "install".to_string(),
                                    "-y".to_string(), "-qq".to_string(),
                                    "--no-install-recommends".to_string()];
                argv.extend(missing.iter().cloned());
                self.run_timeout(&argv, &app_dir, &[], None, 600)?;
                notes.push(format!("apt installed: {}", missing.join(", ")));
            }
        }
        // --- pip into per-app venv ---
        if !pack.pip.is_empty() {
            let venv_python = env_dir.join("bin/python");
            if !venv_python.exists() {
                self.run_timeout(
                    &["python3".into(), "-m".into(), "venv".into(),
                      env_dir.to_string_lossy().into_owned()],
                    &app_dir, &[], as_user, 300)
                    .map_err(|e| format!("venv create failed (python3-venv installed?): {e}"))?;
            }
            let mut argv = vec![env_dir.join("bin/pip").to_string_lossy().into_owned(),
                                "install".to_string(), "--no-cache-dir".to_string(),
                                "--disable-pip-version-check".to_string()];
            argv.extend(pack.pip.iter().cloned());
            self.run_timeout(&argv, &app_dir, &[], as_user, 600)?;
            notes.push(format!("pip installed into env venv: {}", pack.pip.join(", ")));
        }
        self.run_checks(name, pack, as_user)?;
        write_0600(&hash_file, hash.as_bytes()).map_err(|e| e.to_string())?;
        if notes.is_empty() { notes.push("no deps to install".into()); }
        Ok(notes.join("; "))
    }

    fn run_checks(&self, name: &str, pack: &Pack, as_user: Option<&str>) -> Result<(), String> {
        let app_dir = self.layout.app_dir(name);
        for cmd in &pack.check {
            // Resolve bare program name: env/bin first, then system PATH dirs.
            let mut argv = cmd.clone();
            let in_env = self.layout.env_dir(name).join("bin").join(&cmd[0]);
            if in_env.exists() {
                argv[0] = in_env.to_string_lossy().into_owned();
            }
            self.run_timeout(&argv, &app_dir, &[], as_user, 60)
                .map_err(|e| format!("pack check failed: {e}"))?;
        }
        Ok(())
    }

    fn activate(&self, req: &AgentRequest, name: &str) -> AgentResponse {
        let Some(version) = &req.version else {
            return AgentResponse::err("activate needs version");
        };
        if !valid_version(version) {
            return AgentResponse::err("invalid version");
        }
        if let Err(e) = self.check_spec(req, name) { return AgentResponse::err(e); }
        let work = (|| -> Result<(), String> {
            self.ensure_dirs(name)?;
            self.write_env(name, &req.env)?;
            if self.backend == Backend::Systemd {
                if let Some(spec) = &req.spec { self.write_unit(spec, version)?; }
            }
            self.swap_current(name, version)?;
            Ok(())
        })();
        match work { Ok(()) => AgentResponse::ok(), Err(e) => AgentResponse::err(e) }
    }

    // --- systemd backend ---
    fn write_unit(&self, spec: &AppSpec, version: &str) -> Result<(), String> {
        validate_spec(spec)?;
        self.systemd_identity(&spec.name)?;
        std::fs::create_dir_all(&self.unit_dir).map_err(|e| e.to_string())?;
        let path = self.unit_dir.join(format!("bindock-{}.service", spec.name));
        std::fs::write(&path, systemd_unit(spec, &self.layout, version)).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
        self.systemctl(&["daemon-reload"])?;
        self.systemctl(&["enable", &format!("bindock-{}.service", spec.name)])?;
        Ok(())
    }
    fn systemctl(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new("systemctl").args(args).output()
            .map_err(|e| format!("systemctl: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(format!("systemctl {} failed: {}", args.join(" "),
                        String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    fn start(&self, req: &AgentRequest, name: &str) -> AgentResponse {
        let Some(spec) = &req.spec else { return AgentResponse::err("start needs spec"); };
        if let Err(e) = self.check_spec(req, name) { return AgentResponse::err(e); }
        if let Err(e) = self.ensure_dirs(name).and_then(|_| self.write_env(name, &req.env)) {
            return AgentResponse::err(e);
        }
        if !self.layout.current_link(name).join("app").exists() {
            return AgentResponse::err(format!("{name} has no deployed release yet"));
        }
        match self.backend {
            Backend::Systemd => {
                let version = self.current_version(name);
                if let Err(e) = self.write_unit(spec, &version) { return AgentResponse::err(e); }
                match self.systemctl(&["start", &format!("bindock-{name}.service")]) {
                    Ok(_) => self.status(name),
                    Err(e) => AgentResponse::err(e),
                }
            }
            Backend::Process => {
                if self.status(name).state.as_deref() == Some("running") {
                    return self.status(name);
                }
                let version = self.current_version(name);
                let log_path = self.layout.log_file(name);
                // Simple size-based rotation so logs cannot fill the disk.
                if let Ok(md) = std::fs::metadata(&log_path) {
                    if md.len() > 10 * 1024 * 1024 {
                        let _ = std::fs::rename(&log_path, log_path.with_extension("log.1"));
                    }
                }
                let log = match std::fs::OpenOptions::new().create(true).append(true)
                    .open(&log_path) {
                    Ok(f) => f, Err(e) => return AgentResponse::err(e.to_string()),
                };
                let log_err = match log.try_clone() { Ok(f) => f, Err(e) => return AgentResponse::err(e.to_string()) };
                let mut cmd = Command::new(self.layout.current_link(name).join("app"));
                cmd.args(&spec.args)
                    .current_dir(self.layout.data_dir(name))
                    .env_clear()
                    .env("PATH", format!("{}:/usr/local/bin:/usr/bin:/bin",
                        self.layout.env_dir(name).join("bin").display()))
                    .env("VIRTUAL_ENV", self.layout.env_dir(name))
                    .env("BINDOCK_ENV_DIR", self.layout.env_dir(name))
                    .env("BINDOCK_FILES_DIR", self.layout.current_link(name).join("files"))
                    .env("PORT", spec.port.to_string())
                    .env("HOST", "127.0.0.1")
                    .env("DATA_DIR", self.layout.data_dir(name))
                    .env("APP_NAME", name)
                    .env("BINDOCK_VERSION", &version)
                    .envs(req.env.iter())
                    .stdin(Stdio::null()).stdout(log).stderr(log_err);
                match cmd.spawn() {
                    Ok(child) => {
                        let pid = child.id() as i64;
                        let ticks = proc_start_ticks(pid).unwrap_or(0);
                        let _ = std::fs::write(self.layout.pid_file(name), format!("{pid} {ticks}"));
                        self.children.lock().unwrap().insert(name.to_string(), child);
                        let mut r = AgentResponse::ok();
                        r.state = Some("running".into()); r.pid = Some(pid); r
                    }
                    Err(e) => AgentResponse::err(format!("spawn failed: {e}")),
                }
            }
        }
    }

    fn pid_of(&self, name: &str) -> Option<(i64, Option<u64>)> {
        let text = std::fs::read_to_string(self.layout.pid_file(name)).ok()?;
        let mut parts = text.split_whitespace();
        let pid: i64 = parts.next()?.parse().ok()?;
        let ticks: Option<u64> = parts.next().and_then(|s| s.parse().ok());
        Some((pid, ticks))
    }

    /// PID from pid file only if /proc still refers to the same process
    /// (compare process start time to avoid PID reuse after agent restart).
    fn live_pid(&self, name: &str) -> Option<i64> {
        let (pid, saved_ticks) = self.pid_of(name)?;
        if !PathBuf::from(format!("/proc/{pid}")).exists() { return None; }
        if let Some(saved) = saved_ticks {
            if saved != 0 {
                if let Some(cur) = proc_start_ticks(pid) {
                    if cur != saved { return None; }
                }
            }
        }
        Some(pid)
    }

    fn status(&self, name: &str) -> AgentResponse {
        let mut r = AgentResponse::ok();
        {
            let (total, breakdown) = self.cached_disk_usage(name);
            r.disk_bytes = Some(total);
            r.disk_breakdown = Some(breakdown);
        }
        match self.backend {
            Backend::Systemd => {
                let unit = format!("bindock-{name}.service");
                match self.systemctl(&["is-active", &unit]) {
                    Ok(s) if s == "active" => {
                        r.state = Some("running".into());
                        if let Ok(out) = self.systemctl(&["show", "-p", "MainPID", "--value", &unit]) {
                            r.pid = out.parse().ok().filter(|p| *p > 0);
                        }
                    }
                    Ok(_) => r.state = Some("stopped".into()),
                    Err(_) => {
                        // is-active exits non-zero for inactive/failed; distinguish via show
                        match self.systemctl(&["show", "-p", "ActiveState", "--value", &unit]) {
                            Ok(s) if s == "inactive" || s == "failed" => r.state = Some("stopped".into()),
                            _ => r.state = Some("unknown".into()),
                        }
                    }
                }
            }
            Backend::Process => {
                // reap if we own the child
                {
                    let mut children = self.children.lock().unwrap();
                    if let Some(child) = children.get_mut(name) {
                        match child.try_wait() {
                            Ok(Some(_)) => {
                                children.remove(name);
                                let _ = std::fs::remove_file(self.layout.pid_file(name));
                            }
                            Ok(None) => {
                                r.state = Some("running".into());
                                r.pid = Some(child.id() as i64);
                                return r;
                            }
                            Err(_) => { r.state = Some("unknown".into()); return r; }
                        }
                    }
                }
                match self.live_pid(name) {
                    Some(pid) => {
                        r.state = Some("running".into()); r.pid = Some(pid);
                    }
                    None => {
                        let _ = std::fs::remove_file(self.layout.pid_file(name));
                        r.state = Some("stopped".into());
                    }
                }
            }
        }
        r
    }

    fn stop(&self, name: &str) -> AgentResponse {
        match self.backend {
            Backend::Systemd => {
                let unit = format!("bindock-{name}.service");
                if !self.unit_dir.join(&unit).exists() {
                    let mut r = AgentResponse::ok();
                    r.state = Some("stopped".into());
                    return r;
                }
                match self.systemctl(&["stop", &unit]) {
                    Ok(_) => self.status(name),
                    Err(e) => AgentResponse::err(e),
                }
            }
            Backend::Process => {
                if let Some(pid) = self.live_pid(name) {
                    unsafe { libc::kill(pid as i32, libc::SIGTERM); }
                    let mut exited = false;
                    for _ in 0..50 {
                        {
                            let mut children = self.children.lock().unwrap();
                            if let Some(child) = children.get_mut(name) {
                                if let Ok(Some(_)) = child.try_wait() {
                                    children.remove(name);
                                    exited = true;
                                    break;
                                }
                            }
                        }
                        if self.live_pid(name).is_none() { break; }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if !exited {
                        if let Some(pid) = self.live_pid(name) {
                            unsafe { libc::kill(pid as i32, libc::SIGKILL); }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
                let mut children = self.children.lock().unwrap();
                if let Some(mut child) = children.remove(name) { let _ = child.wait(); }
                drop(children);
                let _ = std::fs::remove_file(self.layout.pid_file(name));
                self.status(name)
            }
        }
    }

    fn logs(&self, name: &str, lines: usize) -> AgentResponse {
        let lines = lines.min(2000);
        let text = match self.backend {
            Backend::Systemd => {
                match Command::new("journalctl")
                    .args(["-u", &format!("bindock-{name}.service"), "-n", &lines.to_string(),
                           "--no-pager", "-o", "short-iso"])
                    .output() {
                    Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
                    Err(e) => return AgentResponse::err(e.to_string()),
                }
            }
            Backend::Process => tail_file(&self.layout.log_file(name), lines),
        };
        let mut r = AgentResponse::ok();
        r.logs = Some(text);
        r
    }

    fn remove(&self, name: &str) -> AgentResponse {
        let stop = self.stop(name);
        if !stop.ok {
            return AgentResponse::err(format!("stop before remove failed: {}",
                stop.error.unwrap_or_default()));
        }
        if self.backend == Backend::Systemd {
            let unit = format!("bindock-{name}.service");
            let _ = self.systemctl(&["disable", &unit]);
            let _ = std::fs::remove_file(self.unit_dir.join(&unit));
            let _ = self.systemctl(&["daemon-reload"]);
        }
        // name is slug-validated, so this path cannot escape apps/
        self.invalidate_disk_cache(name);
        match std::fs::remove_dir_all(self.layout.app_dir(name)) {
            Ok(()) => AgentResponse::ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AgentResponse::ok(),
            Err(e) => AgentResponse::err(e.to_string()),
        }
    }
}
