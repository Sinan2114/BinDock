//! Panel: axum web UI + REST API + MCP, SQLite desired state, talks to agent.
use crate::agent::{agent_call, AgentRequest, AgentResponse};
use crate::common::*;
use crate::db::{AppRow, Db};
use crate::pack::{inspect_zip, is_zip, Pack};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct PanelState {
    pub layout: Layout,
    pub db: Mutex<Db>,
    pub master_key: [u8; 32],
    /// Per-app mutexes to serialize deploy/rollback/start/stop/update/delete/env writes.
    pub app_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Short-lived cached host CPU sample to avoid sleeping 1s on every refresh.
    pub cpu_cache: Mutex<Option<(Instant, f64)>>,
    /// One-time login tickets for Open-app flow: ticket -> (app_name, expiry).
    pub open_tickets: Mutex<HashMap<String, (String, Instant)>>,
}
type Shared = Arc<PanelState>;
type ApiResult = Result<Response, Response>;

async fn lock_app(state: &Shared, name: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let lock = {
        let mut map = state.app_locks.lock().unwrap();
        map.entry(name.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    };
    lock.lock_owned().await
}

fn json_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "ok": false, "error": msg.into() }))).into_response()
}
fn json_ok(v: serde_json::Value) -> Response {
    (StatusCode::OK, Json(v)).into_response()
}

#[derive(Clone)]
struct Actor {
    name: String,
    scope: String,
    app_restriction: Option<String>,
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(t) = v.strip_prefix("Bearer ") { return Some(t.trim().to_string()); }
    }
    headers.get("x-bindock-token").and_then(|v| v.to_str().ok()).map(|s| s.trim().to_string())
}

fn cookie_token(headers: &HeaderMap, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    for v in headers.get_all("cookie").iter() {
        if let Ok(raw) = v.to_str() {
            for part in raw.split(';') {
                let part = part.trim();
                if let Some(val) = part.strip_prefix(&prefix) {
                    let val = val.trim();
                    if !val.is_empty() { return Some(val.to_string()); }
                }
            }
        }
    }
    None
}

fn authenticate(state: &Shared, headers: &HeaderMap) -> Option<Actor> {
    let token = bearer(headers)?;
    let hash = sha256_hex(token.as_bytes());
    let db = state.db.lock().unwrap();
    if let Ok(Some(admin_hash)) = db.meta_get("admin_token_hash") {
        if ct_eq(&hash, &admin_hash) {
            return Some(Actor { name: "admin".into(), scope: "admin".into(), app_restriction: None });
        }
    }
    let row = db.token_by_hash(&hash).ok()??;
    if row.revoked || row.kind != "api" { return None; }
    db.touch_token(row.id);
    Some(Actor { name: row.name, scope: row.scope, app_restriction: row.app_name })
}

fn require(state: &Shared, headers: &HeaderMap, scope: &str, app: Option<&str>)
    -> Result<Actor, Response>
{
    let actor = authenticate(state, headers)
        .ok_or_else(|| json_err(StatusCode::UNAUTHORIZED, "missing or invalid token"))?;
    if !scope_allows(&actor.scope, scope) {
        return Err(json_err(StatusCode::FORBIDDEN, format!("needs {scope} scope")));
    }
    if let (Some(restricted), Some(app)) = (&actor.app_restriction, app) {
        if restricted != app {
            return Err(json_err(StatusCode::FORBIDDEN, "token is scoped to another app"));
        }
    }
    Ok(actor)
}

async fn call_agent(state: &Shared, req: AgentRequest) -> Result<AgentResponse, String> {
    let socket = state.layout.socket();
    tokio::task::spawn_blocking(move || agent_call(&socket, &req))
        .await.map_err(|e| e.to_string())?
}

fn decrypted_env(state: &Shared, app: &str) -> Result<BTreeMap<String, String>, String> {
    let db = state.db.lock().unwrap();
    let mut out = BTreeMap::new();
    for (key, enc, _) in db.list_env(app)? {
        let value = decrypt_secret(&state.master_key, &enc)
            .ok_or_else(|| format!("cannot decrypt env {key} (master key changed?)"))?;
        out.insert(key, value);
    }
    Ok(out)
}

fn get_app_or_404(state: &Shared, name: &str) -> Result<AppRow, Response> {
    if !valid_name(name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    state.db.lock().unwrap().get_app(name)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| json_err(StatusCode::NOT_FOUND, format!("app {name} not found")))
}

async fn app_status(state: &Shared, name: &str)
    -> (String, Option<i64>, Option<u64>, Option<std::collections::BTreeMap<String, u64>>)
{
    let req = AgentRequest { op: "status".into(), name: name.into(), ..Default::default() };
    match call_agent(state, req).await {
        Ok(r) if r.ok => (r.state.unwrap_or_else(|| "unknown".into()), r.pid,
                           r.disk_bytes, r.disk_breakdown),
        _ => ("unknown".into(), None, None, None),
    }
}

fn app_json(app: &AppRow, state_str: &str, pid: Option<i64>) -> serde_json::Value {
    app_json_disk(app, state_str, pid, None, None)
}
fn app_json_disk(app: &AppRow, state_str: &str, pid: Option<i64>,
                 disk_bytes: Option<u64>,
                 disk_breakdown: Option<std::collections::BTreeMap<String, u64>>)
    -> serde_json::Value {
    serde_json::json!({
        "name": app.name, "port": app.port, "args": app.args,
        "health_path": app.health_path, "memory_mb": app.memory_mb,
        "cpu_percent": app.cpu_percent, "public_mode": app.public_mode,
        "domain": app.domain, "backup_paths": app.backup_paths,
        "desired_state": app.desired_state,
        "disk_bytes": disk_bytes, "disk_breakdown": disk_breakdown,
        "state": state_str, "pid": pid,
        "drift": (app.desired_state == "running") != (state_str == "running")
                 && state_str != "unknown",
        "current_version": app.current_version, "prev_version": app.prev_version,
        "url": format!("http://127.0.0.1:{}", app.port),
        "note": app.note,
        "created_at": fmt_ts(app.created_at), "updated_at": fmt_ts(app.updated_at),
    })
}

async fn health_check(port: u16, path: &str) -> bool {
    for _ in 0..24 {
        if health_once(port, path).await { return true; }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    false
}
async fn health_once(port: u16, path: &str) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let connect = tokio::net::TcpStream::connect(("127.0.0.1", port));
    let Ok(Ok(mut stream)) = tokio::time::timeout(Duration::from_millis(800), connect).await
        else { return false };
    let req = format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).await.is_err() { return false; }
    let mut buf = [0u8; 256];
    match tokio::time::timeout(Duration::from_millis(800), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => {
            let head = String::from_utf8_lossy(&buf[..n]);
            head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
        }
        _ => false,
    }
}

// ---------- handlers ----------
async fn healthz() -> Response { json_ok(serde_json::json!({ "ok": true, "service": "bindock-panel" })) }
async fn index() -> Html<&'static str> { Html(UI_HTML) }
async fn help() -> Html<&'static str> { Html(HELP_HTML) }

#[derive(Deserialize)]
struct AppInput {
    #[serde(default)] name: String,
    #[serde(default)] port: Option<u16>,
    #[serde(default)] args: Vec<String>,
    #[serde(default)] health_path: Option<String>,
    #[serde(default)] memory_mb: Option<u32>,
    #[serde(default)] cpu_percent: Option<u32>,
    #[serde(default)] public_mode: Option<String>,
    #[serde(default)] domain: Option<String>,
    #[serde(default)] backup_paths: Option<Vec<String>>,
}

async fn list_apps(State(state): State<Shared>, headers: HeaderMap) -> ApiResult {
    let actor = require(&state, &headers, "read", None)?;
    let apps = state.db.lock().unwrap().list_apps()
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let mut out = Vec::new();
    for app in &apps {
        if let Some(restricted) = &actor.app_restriction {
            if &app.name != restricted { continue; }
        }
        let (s, pid, disk, breakdown) = app_status(&state, &app.name).await;
        out.push(app_json_disk(app, &s, pid, disk, breakdown));
    }
    Ok(json_ok(serde_json::json!({ "ok": true, "apps": out })))
}

async fn create_app(State(state): State<Shared>, headers: HeaderMap, Json(input): Json<AppInput>) -> ApiResult {
    let actor = require(&state, &headers, "admin", None)?;
    if !valid_name(&input.name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "name must be a slug: a-z, 0-9, '-'"));
    }
    let _lock = lock_app(&state, &input.name).await;
    let db = state.db.lock().unwrap();
    if db.get_app(&input.name).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?.is_some() {
        return Err(json_err(StatusCode::CONFLICT, "app already exists"));
    }
    let used = db.used_ports().map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let port = match input.port {
        Some(p) => {
            if !(PORT_MIN..=PORT_MAX).contains(&p) {
                return Err(json_err(StatusCode::BAD_REQUEST,
                    format!("port must be {PORT_MIN}-{PORT_MAX}")));
            }
            if used.contains(&p) {
                return Err(json_err(StatusCode::CONFLICT, "port already allocated"));
            }
            p
        }
        None => next_port(&used)
            .ok_or_else(|| json_err(StatusCode::CONFLICT, "no free ports"))?,
    };
    let spec = AppSpec {
        name: input.name.clone(), port, args: input.args,
        health_path: input.health_path.unwrap_or_else(|| "/health".into()),
        memory_mb: input.memory_mb.unwrap_or(256),
        cpu_percent: input.cpu_percent.unwrap_or(50),
        public_mode: input.public_mode.unwrap_or_else(|| "private".into()),
        domain: input.domain.filter(|d| !d.is_empty()),
        backup_paths: input.backup_paths.unwrap_or_default(),
    };
    validate_spec(&spec).map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
    db.insert_app(&spec).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    db.audit(&actor.name, "app.create", Some(&spec.name), "ok", &format!("port {port}"));
    let app = db.get_app(&spec.name).unwrap().unwrap();
    drop(db);
    Ok((StatusCode::CREATED, Json(serde_json::json!({
        "ok": true, "app": app_json(&app, "stopped", None) }))).into_response())
}

async fn get_app(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    require(&state, &headers, "read", Some(&name))?;
    let app = get_app_or_404(&state, &name)?;
    let (s, pid, _, _) = app_status(&state, &name).await;
    let (releases, deps) = {
        let db = state.db.lock().unwrap();
        (db.list_releases(&name).unwrap_or_default(), db.list_deps(&name).unwrap_or_default())
    };
    Ok(json_ok(serde_json::json!({ "ok": true, "app": app_json(&app, &s, pid),
                                   "releases": releases, "deps": deps })))
}

async fn update_app(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>,
                    Json(input): Json<AppInput>) -> ApiResult {
    let actor = require(&state, &headers, "admin", Some(&name))?;
    if !valid_name(&name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    let _lock = lock_app(&state, &name).await;
    let existing = get_app_or_404(&state, &name)?;
    let spec = AppSpec {
        name: name.clone(), port: existing.port, args: input.args,
        health_path: input.health_path.unwrap_or(existing.health_path),
        memory_mb: input.memory_mb.unwrap_or(existing.memory_mb),
        cpu_percent: input.cpu_percent.unwrap_or(existing.cpu_percent),
        public_mode: input.public_mode.unwrap_or(existing.public_mode),
        domain: match input.domain {
            Some(d) if d.is_empty() => None,
            Some(d) => Some(d),
            None => existing.domain,
        },
        backup_paths: input.backup_paths.unwrap_or(existing.backup_paths),
    };
    validate_spec(&spec).map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
    state.db.lock().unwrap().update_app(&spec)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.db.lock().unwrap().audit(&actor.name, "app.update", Some(&name), "ok", "");
    let app = get_app_or_404(&state, &name)?;
    let (s, pid, _, _) = app_status(&state, &name).await;
    Ok(json_ok(serde_json::json!({ "ok": true, "app": app_json(&app, &s, pid) })))
}

async fn delete_app(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    let actor = require(&state, &headers, "admin", Some(&name))?;
    if !valid_name(&name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    let _lock = lock_app(&state, &name).await;
    get_app_or_404(&state, &name)?;
    let req = AgentRequest { op: "remove".into(), name: name.clone(), ..Default::default() };
    let agent_note = match call_agent(&state, req).await {
        Ok(r) if r.ok => "agent removed app files".to_string(),
        Ok(r) => {
            let msg = format!("agent remove failed: {}", r.error.unwrap_or_default());
            state.db.lock().unwrap().audit(&actor.name, "app.delete", Some(&name), "error", &msg);
            return Err(json_err(StatusCode::BAD_GATEWAY, msg));
        }
        Err(e) => {
            let msg = format!("agent unreachable: {e}");
            state.db.lock().unwrap().audit(&actor.name, "app.delete", Some(&name), "error", &msg);
            return Err(json_err(StatusCode::BAD_GATEWAY, msg));
        }
    };
    let db = state.db.lock().unwrap();
    db.delete_app(&name).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    db.audit(&actor.name, "app.delete", Some(&name), "ok", &agent_note);
    Ok(json_ok(serde_json::json!({ "ok": true, "note": agent_note })))
}

async fn app_action(State(state): State<Shared>, headers: HeaderMap,
                    Path((name, action)): Path<(String, String)>) -> ApiResult {
    if !["start", "stop", "restart"].contains(&action.as_str()) {
        return Err(json_err(StatusCode::NOT_FOUND, "unknown action"));
    }
    let actor = require(&state, &headers, "deploy", Some(&name))?;
    if !valid_name(&name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    let _lock = lock_app(&state, &name).await;
    let app = get_app_or_404(&state, &name)?;
    let (spec, env) = if action == "stop" {
        (None, BTreeMap::new())
    } else {
        let env = decrypted_env(&state, &name)
            .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        (Some(app.spec()), env)
    };
    let req = AgentRequest { op: action.clone(), name: name.clone(), spec, env, ..Default::default() };
    let resp = call_agent(&state, req).await
        .map_err(|e| json_err(StatusCode::BAD_GATEWAY, e))?;
    {
        let db = state.db.lock().unwrap();
        if resp.ok {
            db.set_desired(&name, if action == "stop" { "stopped" } else { "running" }).ok();
        }
        db.audit(&actor.name, &format!("app.{action}"), Some(&name),
                 if resp.ok { "ok" } else { "error" }, resp.error.as_deref().unwrap_or(""));
    }
    if !resp.ok {
        return Err(json_err(StatusCode::BAD_GATEWAY, resp.error.unwrap_or_default()));
    }
    let healthy = if action == "stop" { None }
                  else { Some(health_check(app.port, &app.health_path).await) };
    Ok(json_ok(serde_json::json!({ "ok": true, "state": resp.state, "pid": resp.pid,
                                   "healthy": healthy })))
}

#[derive(Deserialize)]
struct DeployQuery { version: String, confirm_deps: Option<String> }

async fn deploy(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>,
                Query(q): Query<DeployQuery>, body: Bytes) -> ApiResult {
    let actor = require(&state, &headers, "deploy", Some(&name))?;
    if !valid_name(&name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    if !valid_version(&q.version) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid version"));
    }
    if body.is_empty() {
        return Err(json_err(StatusCode::BAD_REQUEST, "empty binary body"));
    }
    let _lock = lock_app(&state, &name).await;
    let app = get_app_or_404(&state, &name)?;
    let sha = sha256_hex(&body);
    let size = body.len() as u64;
    // Zip package: validate structure/pack up front. Installing dependencies
    // runs third-party code, so any non-empty pack (apt/pip/check) requires
    // admin scope + explicit confirmation of the exact plan (plan_hash binds
    // name + version + pack + uploaded body).
    let mut pack: Option<Pack> = None;
    let mut zip_files: Vec<String> = vec![];
    let mut needed_bytes: u64 = size;
    if is_zip(&body) {
        let info = inspect_zip(&body)
            .map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
        needed_bytes = info.total_size;
        if let Some(manifest_text) = &info.manifest {
            let m = crate::manifest::parse_manifest(manifest_text)
                .map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
            if m.name != name {
                return Err(json_err(StatusCode::BAD_REQUEST,
                    format!("zip bindock.toml name {:?} does not match app {name:?}", m.name)));
            }
        }
        zip_files = info.files.clone();
        if let Some(p) = info.pack.clone() {
            if !p.is_empty() {
                if !scope_allows(&actor.scope, "admin") {
                    return Err(json_err(StatusCode::FORBIDDEN,
                        "installing pack dependencies/checks requires admin scope"));
                }
                let plan_hash = sha256_hex(
                    format!("{}:{}:{}:{}", name, q.version, p.hash(), sha).as_bytes());
                if q.confirm_deps.as_deref() != Some(plan_hash.as_str()) {
                    return Ok((StatusCode::PRECONDITION_REQUIRED, Json(serde_json::json!({
                        "ok": false, "needs_confirmation": true,
                        "plan": { "apt": p.apt, "pip": p.pip,
                                  "check": p.check.iter().map(|c| c.join(" ")).collect::<Vec<_>>(),
                                  "files": zip_files },
                        "plan_hash": plan_hash,
                        "hint": format!("re-send with &confirm_deps={plan_hash} to install these dependencies/checks"),
                    }))).into_response());
                }
            }
            pack = Some(p);
        }
    }
    if let Some((_, _, avail)) = disk_usage(&state.layout.home) {
        let need = needed_bytes.saturating_add(64 * 1024 * 1024);
        if need > avail {
            return Err(json_err(StatusCode::INSUFFICIENT_STORAGE,
                "not enough free disk space for this release (need at least release size + 64MB free)"));
        }
    }
    {
        let db = state.db.lock().unwrap();
        if db.release_sha(&name, &q.version)
            .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?.is_some() {
            return Err(json_err(StatusCode::CONFLICT,
                "version already exists (versions are immutable; bump the version)"));
        }
    }
    let staging = state.layout.staging()
        .join(format!("{}-{}-{}.bin", name, q.version, hex(&random_bytes(4))));
    tokio::fs::create_dir_all(state.layout.staging()).await
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    tokio::fs::write(&staging, &body[..]).await
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let env = decrypted_env(&state, &name)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let install = AgentRequest {
        op: "install_release".into(), name: name.clone(), spec: Some(app.spec()),
        version: Some(q.version.clone()),
        staging_path: Some(staging.to_string_lossy().into_owned()),
        env: env.clone(), pack: pack.clone(), ..Default::default()
    };
    let resp = call_agent(&state, install).await;
    let _ = tokio::fs::remove_file(&staging).await;
    let resp = resp.map_err(|e| json_err(StatusCode::BAD_GATEWAY, e))?;
    if !resp.ok {
        state.db.lock().unwrap().audit(&actor.name, "app.deploy", Some(&name), "error",
            resp.error.as_deref().unwrap_or(""));
        return Err(json_err(StatusCode::BAD_GATEWAY, resp.error.unwrap_or_default()));
    }

    let install_note = resp.message.clone().unwrap_or_default();
    if let Some(p) = &pack {
        let db = state.db.lock().unwrap();
        db.record_deps(&name, "apt", &p.apt, &p.hash()).ok();
        db.record_deps(&name, "pip", &p.pip, &p.hash()).ok();
        db.audit(&actor.name, "app.deps", Some(&name), "ok", &install_note);
    }
    let old_current = app.current_version.clone();
    let old_prev = app.prev_version.clone();
    let was_running = app.desired_state == "running";
    {
        let db = state.db.lock().unwrap();
        db.record_release(&name, &q.version, &sha, size).ok();
    }
    // restart on new release, then health-gate; a failed restart is a failed deploy.
    let restart = AgentRequest { op: "restart".into(), name: name.clone(),
        spec: Some(app.spec()), env: env.clone(), ..Default::default() };
    let restart_resp = call_agent(&state, restart).await;
    let restart_ok = matches!(&restart_resp, Ok(r) if r.ok);
    let restart_err = match &restart_resp {
        Ok(r) => r.error.clone().unwrap_or_default(),
        Err(e) => e.clone(),
    };
    let healthy = restart_ok && health_check(app.port, &app.health_path).await;

    if healthy {
        let db = state.db.lock().unwrap();
        let prev = if old_current.as_deref() == Some(q.version.as_str()) { old_prev.clone() }
                   else { old_current.clone() };
        db.set_versions(&name, Some(&q.version), prev.as_deref()).ok();
        db.set_desired(&name, "running").ok();
        db.audit(&actor.name, "app.deploy", Some(&name), "ok",
                 &format!("{} sha256={}", q.version, &sha[..12]));
        return Ok(json_ok(serde_json::json!({
            "ok": true, "version": q.version, "sha256": sha, "size": size,
            "healthy": true, "rolled_back": false, "note": install_note,
            "files": zip_files })));
    }

    // health gate failed: auto-rollback if we have a previous release
    if let Some(prev) = &old_current {
        if prev != &q.version {
            let activate = AgentRequest { op: "activate".into(), name: name.clone(),
                spec: Some(app.spec()), version: Some(prev.clone()), env: env.clone(),
                ..Default::default() };
            let act_resp = call_agent(&state, activate).await;
            let act_ok = matches!(&act_resp, Ok(r) if r.ok);
            let mut recovered = false;
            if act_ok {
                if was_running {
                    let restart = AgentRequest { op: "restart".into(), name: name.clone(),
                        spec: Some(app.spec()), env: env.clone(), ..Default::default() };
                    let r2 = call_agent(&state, restart).await;
                    let r2_ok = matches!(&r2, Ok(r) if r.ok);
                    recovered = r2_ok && health_check(app.port, &app.health_path).await;
                } else {
                    let stop = AgentRequest { op: "stop".into(), name: name.clone(), ..Default::default() };
                    let _ = call_agent(&state, stop).await;
                    recovered = true;
                }
                let db = state.db.lock().unwrap();
                db.set_versions(&name, Some(prev), old_prev.as_deref()).ok();
                db.set_desired(&name, if was_running { "running" } else { "stopped" }).ok();
                db.audit(&actor.name, "app.deploy", Some(&name), "rolled_back",
                         &format!("{} unhealthy ({}), back to {}", q.version, restart_err, prev));
                return Ok(json_ok(serde_json::json!({
                    "ok": false, "version": q.version, "sha256": sha, "size": size,
                    "healthy": false, "rolled_back": true, "recovered": recovered,
                    "current_version": prev,
                    "error": "new release failed health check; rolled back" })));
            }
            // Could not even activate the previous release: stop and report honestly.
            let stop = AgentRequest { op: "stop".into(), name: name.clone(), ..Default::default() };
            let _ = call_agent(&state, stop).await;
            let db = state.db.lock().unwrap();
            db.set_desired(&name, "stopped").ok();
            db.audit(&actor.name, "app.deploy", Some(&name), "error",
                     &format!("{} unhealthy and rollback activate failed", q.version));
            return Ok(json_ok(serde_json::json!({
                "ok": false, "version": q.version, "sha256": sha, "size": size,
                "healthy": false, "rolled_back": false, "current_version": q.version,
                "error": "new release failed health check and rollback activation failed; app stopped" })));
        }
    }
    // no previous release: stop the unhealthy app, keep release recorded
    let stop = AgentRequest { op: "stop".into(), name: name.clone(), ..Default::default() };
    let _ = call_agent(&state, stop).await;
    let db = state.db.lock().unwrap();
    db.set_versions(&name, Some(&q.version), old_prev.as_deref()).ok();
    db.set_desired(&name, "stopped").ok();
    db.audit(&actor.name, "app.deploy", Some(&name), "error",
             &format!("{} unhealthy, no previous release", q.version));
    Ok(json_ok(serde_json::json!({
        "ok": false, "version": q.version, "sha256": sha, "size": size,
        "healthy": false, "rolled_back": false,
        "error": "release failed health check and there is no previous release; app stopped" })))
}

async fn rollback(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    let actor = require(&state, &headers, "deploy", Some(&name))?;
    if !valid_name(&name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    let _lock = lock_app(&state, &name).await;
    let app = get_app_or_404(&state, &name)?;
    let Some(prev) = app.prev_version.clone() else {
        return Err(json_err(StatusCode::CONFLICT, "no previous release to roll back to"));
    };
    let env = decrypted_env(&state, &name)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let activate = AgentRequest { op: "activate".into(), name: name.clone(),
        spec: Some(app.spec()), version: Some(prev.clone()), env: env.clone(), ..Default::default() };
    let resp = call_agent(&state, activate).await
        .map_err(|e| json_err(StatusCode::BAD_GATEWAY, e))?;
    if !resp.ok {
        return Err(json_err(StatusCode::BAD_GATEWAY, resp.error.unwrap_or_default()));
    }
    let restart = AgentRequest { op: "restart".into(), name: name.clone(),
        spec: Some(app.spec()), env: env.clone(), ..Default::default() };
    let restart_resp = call_agent(&state, restart).await;
    let restart_ok = matches!(&restart_resp, Ok(r) if r.ok);
    let healthy = restart_ok && health_check(app.port, &app.health_path).await;
    if healthy {
        let db = state.db.lock().unwrap();
        db.set_versions(&name, Some(&prev), app.current_version.as_deref()).ok();
        db.set_desired(&name, "running").ok();
        db.audit(&actor.name, "app.rollback", Some(&name), "ok", &format!("to {prev}"));
        return Ok(json_ok(serde_json::json!({
            "ok": true, "current_version": prev, "healthy": true })));
    }
    // Rollback itself failed health check: best-effort restore the previous current release.
    let mut reverted_to: Option<String> = None;
    if let Some(cur) = &app.current_version {
        if cur != &prev {
            let revert = AgentRequest { op: "activate".into(), name: name.clone(),
                spec: Some(app.spec()), version: Some(cur.clone()), env: env.clone(), ..Default::default() };
            if matches!(call_agent(&state, revert).await, Ok(r) if r.ok) {
                let restart = AgentRequest { op: "restart".into(), name: name.clone(),
                    spec: Some(app.spec()), env, ..Default::default() };
                let _ = call_agent(&state, restart).await;
                reverted_to = Some(cur.clone());
            }
        }
    }
    state.db.lock().unwrap().audit(&actor.name, "app.rollback", Some(&name), "error",
        &format!("to {prev} unhealthy; reverted_to={:?}", reverted_to));
    Ok(json_ok(serde_json::json!({
        "ok": false, "current_version": app.current_version, "healthy": false,
        "reverted_to": reverted_to,
        "error": "rollback release failed health check" })))
}

async fn app_logs(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>,
                  Query(q): Query<HashMap<String, String>>) -> ApiResult {
    require(&state, &headers, "read", Some(&name))?;
    get_app_or_404(&state, &name)?;
    let lines: usize = q.get("lines").and_then(|s| s.parse().ok()).unwrap_or(100);
    let req = AgentRequest { op: "logs".into(), name: name.clone(), lines: Some(lines),
                             ..Default::default() };
    let resp = call_agent(&state, req).await
        .map_err(|e| json_err(StatusCode::BAD_GATEWAY, e))?;
    if !resp.ok {
        return Err(json_err(StatusCode::BAD_GATEWAY, resp.error.unwrap_or_default()));
    }
    Ok(json_ok(serde_json::json!({ "ok": true, "logs": resp.logs.unwrap_or_default() })))
}

async fn unit_preview(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    require(&state, &headers, "read", Some(&name))?;
    let app = get_app_or_404(&state, &name)?;
    let version = app.current_version.as_deref().unwrap_or("dev");
    Ok((StatusCode::OK, [("content-type", "text/plain; charset=utf-8")],
        systemd_unit(&app.spec(), &state.layout, version)).into_response())
}

#[derive(Deserialize)]
struct EnvInput { vars: Vec<EnvVar> }
#[derive(Deserialize)]
struct EnvVar { key: String, value: String, #[serde(default)] secret: bool }

const RESERVED_ENV: [&str; 5] = ["PORT", "HOST", "DATA_DIR", "APP_NAME", "BINDOCK_VERSION"];

async fn put_env(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>,
                 Json(input): Json<EnvInput>) -> ApiResult {
    let actor = require(&state, &headers, "admin", Some(&name))?;
    if !valid_name(&name) { return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name")); }
    let _lock = lock_app(&state, &name).await;
    get_app_or_404(&state, &name)?;
    let db = state.db.lock().unwrap();
    for var in &input.vars {
        if !valid_env_key(&var.key) || RESERVED_ENV.contains(&var.key.as_str())
            || !valid_env_value(&var.value) {
            return Err(json_err(StatusCode::BAD_REQUEST, format!("invalid env key {}", var.key)));
        }
        let enc = encrypt_secret(&state.master_key, &var.value);
        db.set_env(&name, &var.key, &enc, var.secret)
            .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    }
    db.audit(&actor.name, "app.env", Some(&name), "ok",
             &format!("keys: {}", input.vars.iter().map(|v| v.key.as_str()).collect::<Vec<_>>().join(",")));
    Ok(json_ok(serde_json::json!({ "ok": true, "note": "restart app to apply" })))
}

async fn get_env(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    require(&state, &headers, "read", Some(&name))?;
    get_app_or_404(&state, &name)?;
    let db = state.db.lock().unwrap();
    let rows = db.list_env(&name).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let vars: Vec<_> = rows.iter().map(|(k, enc, secret)| {
        let value = if *secret { "***".to_string() }
                    else { decrypt_secret(&state.master_key, enc).unwrap_or_default() };
        serde_json::json!({ "key": k, "value": value, "secret": secret })
    }).collect();
    Ok(json_ok(serde_json::json!({ "ok": true, "vars": vars })))
}

async fn delete_env(State(state): State<Shared>, headers: HeaderMap,
                    Path((name, key)): Path<(String, String)>) -> ApiResult {
    let actor = require(&state, &headers, "admin", Some(&name))?;
    if !valid_name(&name) || !valid_env_key(&key) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name or env key"));
    }
    let _lock = lock_app(&state, &name).await;
    get_app_or_404(&state, &name)?;
    state.db.lock().unwrap().delete_env(&name, &key)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.db.lock().unwrap().audit(&actor.name, "app.env.delete", Some(&name), "ok", &key);
    Ok(json_ok(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct TokenInput {
    name: String,
    #[serde(default = "default_kind")] kind: String, // api | app
    #[serde(default)] scope: Option<String>,
    #[serde(default)] app_name: Option<String>,
}
fn default_kind() -> String { "api".into() }

async fn create_token(State(state): State<Shared>, headers: HeaderMap, Json(input): Json<TokenInput>) -> ApiResult {
    let actor = require(&state, &headers, "admin", None)?;
    let (scope, prefix) = match input.kind.as_str() {
        "api" => {
            let s = input.scope.clone().unwrap_or_else(|| "read".into());
            if !["read", "deploy", "admin"].contains(&s.as_str()) {
                return Err(json_err(StatusCode::BAD_REQUEST, "scope: read|deploy|admin"));
            }
            (s, "bd_api")
        }
        "app" => {
            if input.app_name.is_none() {
                return Err(json_err(StatusCode::BAD_REQUEST, "app tokens need app_name"));
            }
            ("access".to_string(), "bd_app")
        }
        _ => return Err(json_err(StatusCode::BAD_REQUEST, "kind: api|app")),
    };
    if let Some(app) = &input.app_name { get_app_or_404(&state, app)?; }
    let token = new_token(prefix);
    let hash = sha256_hex(token.as_bytes());
    let value_enc = if input.kind == "app" {
        Some(encrypt_secret(&state.master_key, &token))
    } else { None };
    let db = state.db.lock().unwrap();
    let id = db.insert_token_with_secret(&input.name, &hash, &input.kind, &scope,
                                         input.app_name.as_deref(), value_enc.as_deref())
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    db.audit(&actor.name, "token.create", input.app_name.as_deref(), "ok",
             &format!("{} kind={} scope={}", input.name, input.kind, scope));
    Ok((StatusCode::CREATED, Json(serde_json::json!({
        "ok": true, "id": id, "token": token, "kind": input.kind, "scope": scope,
        "app_name": input.app_name, "note": "shown once; store it now" }))).into_response())
}

async fn list_tokens(State(state): State<Shared>, headers: HeaderMap) -> ApiResult {
    require(&state, &headers, "admin", None)?;
    let rows = state.db.lock().unwrap().list_tokens()
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let out: Vec<_> = rows.iter().map(|t| serde_json::json!({
        "id": t.id, "name": t.name, "kind": t.kind, "scope": t.scope,
        "app_name": t.app_name, "revoked": t.revoked,
        "created_at": fmt_ts(t.created_at),
        "last_used_at": t.last_used_at.map(fmt_ts),
    })).collect();
    Ok(json_ok(serde_json::json!({ "ok": true, "tokens": out })))
}

async fn revoke_token(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult {
    let actor = require(&state, &headers, "admin", None)?;
    let done = state.db.lock().unwrap().revoke_token(id)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.db.lock().unwrap().audit(&actor.name, "token.revoke", None, "ok", &format!("id {id}"));
    Ok(json_ok(serde_json::json!({ "ok": done })))
}

/// Caddy forward_auth target. App name from X-Bindock-App header or ?app=,
/// token from Authorization: Bearer / X-Bindock-Token.
async fn auth_verify(State(state): State<Shared>, headers: HeaderMap,
                     Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let app_name = headers.get("x-bindock-app").and_then(|v| v.to_str().ok())
        .map(|s| s.to_string()).or_else(|| q.get("app").cloned());
    let Some(app_name) = app_name else {
        return Err(json_err(StatusCode::BAD_REQUEST, "missing X-Bindock-App header or ?app="));
    };
    if !valid_name(&app_name) {
        return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name"));
    }
    let Some(token) = bearer(&headers).or_else(|| cookie_token(&headers, "bindock_app_token")) else {
        return Err(json_err(StatusCode::UNAUTHORIZED, "missing token"));
    };
    let hash = sha256_hex(token.as_bytes());
    let identity = {
        let db = state.db.lock().unwrap();
        if let Ok(Some(admin_hash)) = db.meta_get("admin_token_hash") {
            if ct_eq(&hash, &admin_hash) { Some("admin".to_string()) } else { None }
        } else { None }
        .or_else(|| {
            let row = db.token_by_hash(&hash).ok()??;
            if row.revoked || row.kind != "app" || row.app_name.as_deref() != Some(&app_name) {
                return None;
            }
            db.touch_token(row.id);
            Some(row.name)
        })
    };
    match identity {
        Some(name) => {
            let mut resp = json_ok(serde_json::json!({ "ok": true, "app": app_name, "identity": name }));
            let h = resp.headers_mut();
            let app_hdr = HeaderValue::from_str(&app_name)
                .map_err(|_| json_err(StatusCode::BAD_REQUEST, "invalid app name"))?;
            h.insert("x-bindock-app", app_hdr);
            h.insert("x-bindock-identity", HeaderValue::from_str(&name).unwrap_or(HeaderValue::from_static("token")));
            Ok(resp)
        }
        None => Err(json_err(StatusCode::UNAUTHORIZED, "token not valid for this app")),
    }
}

async fn audit_list(State(state): State<Shared>, headers: HeaderMap,
                    Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let actor = require(&state, &headers, "read", None)?;
    let limit: i64 = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100).clamp(1, 1000);
    let rows = state.db.lock().unwrap().list_audit(limit)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let rows: Vec<_> = match &actor.app_restriction {
        Some(app) => rows.into_iter().filter(|r| r.get("app").and_then(|v| v.as_str()) == Some(app.as_str())).collect(),
        None => rows,
    };
    Ok(json_ok(serde_json::json!({ "ok": true, "audit": rows })))
}

fn proc_rss_kb(pid: i64) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    text.lines().find(|l| l.starts_with("VmRSS:"))?
        .split_whitespace().nth(1)?.parse().ok()
}
fn proc_uptime_secs(pid: i64) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit(") ").next()?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // field 22 overall = index 19 after comm/state split (fields start at state=3)
    let start_ticks: u64 = fields.get(19)?.parse().ok()?;
    let uptime: f64 = std::fs::read_to_string("/proc/uptime").ok()?
        .split_whitespace().next()?.parse().ok()?;
    Some((uptime as u64).saturating_sub(start_ticks / 100))
}

/// (total_ticks, idle_ticks) from the aggregate "cpu" line in /proc/stat.
fn cpu_snapshot() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let mut nums = line.split_whitespace().skip(1);
    let mut total = 0u64;
    let mut idle = 0u64;
    for i in 0..8 {
        let v: u64 = nums.next()?.parse().ok()?;
        total = total.saturating_add(v);
        if i == 3 || i == 4 || i == 7 { idle = idle.saturating_add(v); } // idle + iowait + steal
    }
    Some((total, idle))
}

async fn cpu_percent() -> Option<f64> {
    let (t1, i1) = cpu_snapshot()?;
    tokio::time::sleep(Duration::from_millis(1000)).await; // 150ms is too coarse at 100Hz ticks
    let (t2, i2) = cpu_snapshot()?;
    let dt = t2.checked_sub(t1)?;
    if dt == 0 { return None; }
    let di = i2.saturating_sub(i1);
    Some((((dt.saturating_sub(di)) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0))
}

fn host_uptime_secs() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some(secs as u64)
}

fn host_name() -> String {
    std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string())
        .ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "host".into())
}

fn host_kernel() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/osrelease").ok()
        .map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// (total_bytes, used_bytes, available_bytes) for the filesystem containing `path`.
fn disk_usage(path: &std::path::Path) -> Option<(u64, u64, u64)> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    if rc != 0 { return None; }
    let block = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    let total = (st.f_blocks as u64).saturating_mul(block);
    let free = (st.f_bfree as u64).saturating_mul(block);
    let available = (st.f_bavail as u64).saturating_mul(block);
    Some((total, total.saturating_sub(free), available))
}

fn meminfo_kb(meminfo: &str, key: &str) -> Option<u64> {
    meminfo.lines().find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok())
}

async fn metrics(State(state): State<Shared>, headers: HeaderMap) -> ApiResult {
    let actor = require(&state, &headers, "read", None)?;
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mem_total = meminfo_kb(&meminfo, "MemTotal:").unwrap_or(0);
    let mem_available = meminfo_kb(&meminfo, "MemAvailable:").unwrap_or(0);
    let mem_free = meminfo_kb(&meminfo, "MemFree:").unwrap_or(0);
    let swap_total = meminfo_kb(&meminfo, "SwapTotal:").unwrap_or(0);
    let swap_free = meminfo_kb(&meminfo, "SwapFree:").unwrap_or(0);
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let loadavg = load.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    let cpu_pct = {
        let cached = {
            let cache = state.cpu_cache.lock().unwrap();
            cache.as_ref().and_then(|(t, v)| {
                if t.elapsed() < Duration::from_secs(5) { Some(*v) } else { None }
            })
        };
        match cached {
            Some(v) => Some(v),
            None => {
                let v = cpu_percent().await;
                if let Some(v) = v {
                    *state.cpu_cache.lock().unwrap() = Some((Instant::now(), v));
                }
                v
            }
        }
    };
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let uptime_secs = host_uptime_secs();
    let disk = disk_usage(&state.layout.home);
    let (disk_total, disk_used, disk_available) = match disk {
        Some((t, u, a)) => (Some(t), Some(u), Some(a)),
        None => (None, None, None),
    };
    let apps = state.db.lock().unwrap().list_apps()
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let mut app_metrics = Vec::new();
    for app in &apps {
        if let Some(restricted) = &actor.app_restriction {
            if &app.name != restricted { continue; }
        }
        let (s, pid, _, _) = app_status(&state, &app.name).await;
        app_metrics.push(serde_json::json!({
            "name": app.name, "state": s, "pid": pid,
            "rss_kb": pid.and_then(proc_rss_kb),
            "uptime_secs": pid.and_then(proc_uptime_secs),
            "memory_limit_mb": app.memory_mb,
        }));
    }
    Ok(json_ok(serde_json::json!({
        "ok": true,
        "host": {
            "hostname": host_name(),
            "kernel": host_kernel(),
            "uptime_secs": uptime_secs,
            "cores": cores,
            "cpu_percent": cpu_pct,
            "loadavg": loadavg,
            "mem_total_kb": mem_total,
            "mem_available_kb": mem_available,
            "mem_free_kb": mem_free,
            "mem_used_kb": mem_total.saturating_sub(mem_available),
            "swap_total_kb": swap_total,
            "swap_free_kb": swap_free,
            "swap_used_kb": swap_total.saturating_sub(swap_free),
            "disk_total_bytes": disk_total,
            "disk_used_bytes": disk_used,
            "disk_available_bytes": disk_available,
            "disk_path": state.layout.home.display().to_string(),
        },
        "apps": app_metrics,
    })))
}

// ---------- MCP (read-only) ----------
async fn mcp(State(state): State<Shared>, headers: HeaderMap, Json(req): Json<serde_json::Value>) -> ApiResult {
    let actor = require(&state, &headers, "read", None)?;
    let id = req.get("id").cloned().unwrap_or(serde_json::Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let result = match method {
        "initialize" => serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "bindock", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => serde_json::json!({}),
        "tools/list" => serde_json::json!({ "tools": [
            { "name": "list_apps", "description": "List managed apps with state, port, version",
              "inputSchema": { "type": "object", "properties": {} } },
            { "name": "app_status", "description": "Status of one app",
              "inputSchema": { "type": "object", "properties": {
                  "name": { "type": "string" } }, "required": ["name"] } },
            { "name": "app_logs", "description": "Recent logs of one app",
              "inputSchema": { "type": "object", "properties": {
                  "name": { "type": "string" }, "lines": { "type": "number" } },
                  "required": ["name"] } },
        ]}),
        "tools/call" => {
            let tool = req.pointer("/params/name").and_then(|v| v.as_str()).unwrap_or("");
            let args = req.pointer("/params/arguments").cloned().unwrap_or(serde_json::json!({}));
            let text = mcp_call(&state, tool, &args, &actor).await;
            serde_json::json!({ "content": [{ "type": "text", "text": text }] })
        }
        _ => {
            return Ok(json_ok(serde_json::json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") } })));
        }
    };
    Ok(json_ok(serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result })))
}

async fn mcp_call(state: &Shared, tool: &str, args: &serde_json::Value, actor: &Actor) -> String {
    let allowed = |name: &str| -> bool {
        match &actor.app_restriction {
            Some(restricted) => restricted == name,
            None => true,
        }
    };
    match tool {
        "list_apps" => {
            let apps = state.db.lock().unwrap().list_apps().unwrap_or_default();
            let mut out = Vec::new();
            for app in &apps {
                if !allowed(&app.name) { continue; }
                let (s, pid, _, _) = app_status(state, &app.name).await;
                out.push(app_json(app, &s, pid));
            }
            serde_json::to_string_pretty(&out).unwrap()
        }
        "app_status" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !allowed(name) { return "forbidden for this token".into(); }
            let found = state.db.lock().unwrap().get_app(name);
            match found {
                Ok(Some(app)) => {
                    let (s, pid, _, _) = app_status(state, name).await;
                    serde_json::to_string_pretty(&app_json(&app, &s, pid)).unwrap()
                }
                _ => format!("app {name} not found"),
            }
        }
        "app_logs" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !allowed(name) { return "forbidden for this token".into(); }
            let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let req = AgentRequest { op: "logs".into(), name: name.into(),
                                     lines: Some(lines), ..Default::default() };
            match call_agent(state, req).await {
                Ok(r) => r.logs.unwrap_or_default(),
                Err(e) => format!("error: {e}"),
            }
        }
        other => format!("unknown tool: {other}"),
    }
}

/// POST /api/apps/import — body is bindock.toml text. Declares or updates the
/// app (port preserved on update, auto-allocated on create) and its env vars.
async fn import_manifest(State(state): State<Shared>, headers: HeaderMap, body: String) -> ApiResult {
    let actor = require(&state, &headers, "admin", None)?;
    let m = crate::manifest::parse_manifest(&body)
        .map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
    for (k, v, _) in &m.env {
        if RESERVED_ENV.contains(&k.as_str()) || !valid_env_key(k) || !valid_env_value(v) {
            return Err(json_err(StatusCode::BAD_REQUEST, format!("env {k} is reserved/invalid")));
        }
    }
    let _lock = lock_app(&state, &m.name).await;
    let (existing, app) = {
        let db = state.db.lock().unwrap();
        let existing = db.get_app(&m.name)
            .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let port = match &existing {
            Some(app) => app.port,
            None => {
                let used = db.used_ports().map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
                next_port(&used).ok_or_else(|| json_err(StatusCode::CONFLICT, "no free ports"))?
            }
        };
        let spec = AppSpec {
            name: m.name.clone(), port, args: m.args, health_path: m.health_path,
            memory_mb: m.memory_mb, cpu_percent: m.cpu_percent,
            public_mode: m.public_mode, domain: m.domain, backup_paths: m.backup_paths,
        };
        validate_spec(&spec).map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
        if existing.is_some() {
            db.update_app(&spec).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        } else {
            db.insert_app(&spec).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        }
        // Manifest is the full source of truth for env: remove keys no longer present.
        db.clear_env(&m.name).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        for (k, v, secret) in &m.env {
            let enc = encrypt_secret(&state.master_key, v);
            db.set_env(&m.name, k, &enc, *secret)
                .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        }
        db.audit(&actor.name, "app.import", Some(&m.name), "ok",
                 if existing.is_some() { "manifest update" } else { "manifest create" });
        let app = db.get_app(&m.name).unwrap().unwrap();
        (existing, app)
    };
    let (st, pid, _, _) = app_status(&state, &m.name).await;
    Ok(json_ok(serde_json::json!({ "ok": true, "created": existing.is_none(),
                                   "app": app_json(&app, &st, pid) })))
}

fn stored_app_token(state: &Shared, name: &str) -> Result<Option<String>, String> {
    let db = state.db.lock().unwrap();
    let Some((_id, enc)) = db.active_app_token(name)? else { return Ok(None); };
    let token = decrypt_secret(&state.master_key, &enc)
        .ok_or_else(|| "cannot decrypt stored app token (master key changed?)".to_string())?;
    Ok(Some(token))
}

fn validate_note(note: &str) -> Result<(), String> {
    if note.chars().count() > 4000 {
        return Err("note is too long (max 4000 characters)".into());
    }
    if note.contains('\0') {
        return Err("note contains an invalid NUL character".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct NoteInput { #[serde(default)] note: String }

async fn set_note(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>,
                  Json(input): Json<NoteInput>) -> ApiResult {
    let actor = require(&state, &headers, "deploy", Some(&name))?;
    if !valid_name(&name) { return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name")); }
    let _lock = lock_app(&state, &name).await;
    get_app_or_404(&state, &name)?;
    validate_note(&input.note).map_err(|e| json_err(StatusCode::BAD_REQUEST, e))?;
    let db = state.db.lock().unwrap();
    db.set_note(&name, &input.note).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    db.audit(&actor.name, "app.note", Some(&name), "ok", "");
    Ok(json_ok(serde_json::json!({ "ok": true, "note": input.note })))
}

async fn get_app_token(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    require(&state, &headers, "admin", Some(&name))?;
    get_app_or_404(&state, &name)?;
    let token = stored_app_token(&state, &name)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    match token {
        Some(token) => Ok(json_ok(serde_json::json!({
            "ok": true, "has_token": true, "token": token
        }))),
        None => Ok(json_ok(serde_json::json!({
            "ok": true, "has_token": false,
            "error": "No stored app token yet. Rotate the token to create and store one."
        }))),
    }
}

async fn rotate_app_token(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    let actor = require(&state, &headers, "admin", Some(&name))?;
    if !valid_name(&name) { return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name")); }
    let _lock = lock_app(&state, &name).await;
    get_app_or_404(&state, &name)?;
    let token = new_token("bd_app");
    let hash = sha256_hex(token.as_bytes());
    let enc = encrypt_secret(&state.master_key, &token);
    let db = state.db.lock().unwrap();
    let revoked = db.revoke_app_tokens(&name)
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let id = db.insert_token_with_secret("app-gateway", &hash, "app", "access",
                                         Some(&name), Some(&enc))
        .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    db.audit(&actor.name, "app.token.rotate", Some(&name), "ok",
             &format!("id={id} revoked={revoked}"));
    Ok(json_ok(serde_json::json!({
        "ok": true, "id": id, "token": token,
        "note": "Old app tokens were revoked. New token is stored encrypted and used by Open."
    })))
}

async fn create_open_url(State(state): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> ApiResult {
    require(&state, &headers, "deploy", Some(&name))?;
    if !valid_name(&name) { return Err(json_err(StatusCode::BAD_REQUEST, "invalid app name")); }
    let app = get_app_or_404(&state, &name)?;
    if app.public_mode == "domain" {
        let Some(domain) = app.domain.clone() else {
            return Err(json_err(StatusCode::BAD_REQUEST, "app has public_mode=domain but no domain configured"));
        };
        let has_token = stored_app_token(&state, &name)
            .map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e))?.is_some();
        if !has_token {
            return Err(json_err(StatusCode::CONFLICT,
                "No stored app token yet. Rotate the token first, then Open again."));
        }
        let ticket = hex(&random_bytes(24));
        let expires = Instant::now() + Duration::from_secs(60);
        {
            let mut tickets = state.open_tickets.lock().unwrap();
            let now = Instant::now();
            tickets.retain(|_, (_, exp)| *exp > now);
            tickets.insert(ticket.clone(), (name.clone(), expires));
        }
        return Ok(json_ok(serde_json::json!({
            "ok": true, "mode": "domain_login",
            "url": format!("https://{domain}/__bindock_login?ticket={ticket}")
        })));
    }
    Ok(json_ok(serde_json::json!({ "ok": true, "mode": "direct" })))
}

/// Consumes a one-time ticket on the app's own domain (routed through Caddy to the
/// panel), sets an HttpOnly cookie with the stored app token, then redirects to `/`.
async fn app_login(State(state): State<Shared>, headers: HeaderMap,
                   Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(ticket) = q.get("ticket").cloned() else {
        return (StatusCode::BAD_REQUEST, Html("Missing ticket")).into_response();
    };
    let entry = { state.open_tickets.lock().unwrap().remove(&ticket) };
    let Some((name, expires)) = entry else {
        return (StatusCode::UNAUTHORIZED, Html("Invalid or already used login ticket")).into_response();
    };
    if Instant::now() > expires {
        return (StatusCode::GONE, Html("Login ticket expired; reopen the app from BinDock")).into_response();
    }
    let token = match stored_app_token(&state, &name) {
        Ok(Some(t)) => t,
        Ok(None) => return (StatusCode::CONFLICT, Html("No stored app token; rotate it in BinDock")).into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Html(e)).into_response(),
    };
    let secure = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok())
        .map(|s| s.eq_ignore_ascii_case("https")).unwrap_or(false);
    let cookie = format!("bindock_app_token={token}; Path=/; Max-Age=604800; HttpOnly; SameSite=Lax{}",
                         if secure { "; Secure" } else { "" });
    let Ok(cookie_hdr) = HeaderValue::from_str(&cookie) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Html("internal error")).into_response();
    };
    let mut resp = (StatusCode::FOUND, Html("")).into_response();
    resp.headers_mut().insert("location", HeaderValue::from_static("/"));
    resp.headers_mut().insert("set-cookie", cookie_hdr);
    resp.headers_mut().insert("cache-control", HeaderValue::from_static("no-store"));
    resp
}

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/help", get(help))
        .route("/healthz", get(healthz))
        .route("/auth/verify", get(auth_verify).post(auth_verify))
        .route("/mcp", post(mcp))
        .route("/api/apps", get(list_apps).post(create_app))
        .route("/api/apps/import", post(import_manifest))
        .route("/api/apps/{name}", get(get_app).put(update_app).delete(delete_app))
        .route("/api/apps/{name}/deploy", post(deploy)
            .layer(DefaultBodyLimit::max(256 * 1024 * 1024)))
        .route("/api/apps/{name}/rollback", post(rollback))
        .route("/api/apps/{name}/logs", get(app_logs))
        .route("/api/apps/{name}/unit", get(unit_preview))
        .route("/api/apps/{name}/env", get(get_env).put(put_env))
        .route("/api/apps/{name}/env/{key}", delete(delete_env))
        .route("/api/apps/{name}/note", axum::routing::put(set_note))
        .route("/api/apps/{name}/token", get(get_app_token))
        .route("/api/apps/{name}/token/rotate", post(rotate_app_token))
        .route("/api/apps/{name}/open-url", post(create_open_url))
        .route("/__bindock_login", get(app_login))
        .route("/api/apps/{name}/{action}", post(app_action))
        .route("/api/tokens", get(list_tokens).post(create_token))
        .route("/api/tokens/{id}", delete(revoke_token))
        .route("/api/audit", get(audit_list))
        .route("/api/metrics", get(metrics))
        .with_state(state)
}

const UI_HTML: &str = include_str!("ui.html");
const HELP_HTML: &str = include_str!("help.html");
