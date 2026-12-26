//! SQLite desired-state store for the panel.
use crate::common::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;

pub struct Db(pub Connection);

#[derive(Debug, Clone, Serialize)]
pub struct AppRow {
    pub name: String,
    pub port: u16,
    pub args: Vec<String>,
    pub health_path: String,
    pub memory_mb: u32,
    pub cpu_percent: u32,
    pub public_mode: String,
    pub domain: Option<String>,
    pub backup_paths: Vec<String>,
    pub desired_state: String,
    pub current_version: Option<String>,
    pub prev_version: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub note: String,
}
impl AppRow {
    pub fn spec(&self) -> AppSpec {
        AppSpec {
            name: self.name.clone(), port: self.port, args: self.args.clone(),
            health_path: self.health_path.clone(), memory_mb: self.memory_mb,
            cpu_percent: self.cpu_percent, public_mode: self.public_mode.clone(),
            domain: self.domain.clone(), backup_paths: self.backup_paths.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TokenRow {
    pub id: i64,
    pub name: String,
    pub kind: String, // api | app
    pub scope: String,
    pub app_name: Option<String>,
    pub created_at: i64,
    pub revoked: bool,
    pub last_used_at: Option<i64>,
}

pub type R<T> = Result<T, String>;
fn e(err: rusqlite::Error) -> String { err.to_string() }

impl Db {
    pub fn open(layout: &Layout) -> R<Self> {
        std::fs::create_dir_all(&layout.home).map_err(|x| x.to_string())?;
        let conn = Connection::open(layout.db()).map_err(e)?;
        let _ = std::fs::set_permissions(layout.db(), std::fs::Permissions::from_mode(0o600));
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS apps(
               name TEXT PRIMARY KEY, port INTEGER NOT NULL UNIQUE,
               args_json TEXT NOT NULL DEFAULT '[]', health_path TEXT NOT NULL DEFAULT '/health',
               memory_mb INTEGER NOT NULL DEFAULT 256, cpu_percent INTEGER NOT NULL DEFAULT 50,
               public_mode TEXT NOT NULL DEFAULT 'private', domain TEXT,
               backup_paths_json TEXT NOT NULL DEFAULT '[]',
               desired_state TEXT NOT NULL DEFAULT 'stopped',
               current_version TEXT, prev_version TEXT,
               created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
               note TEXT NOT NULL DEFAULT '');
             CREATE TABLE IF NOT EXISTS env_vars(
               app_name TEXT NOT NULL REFERENCES apps(name) ON DELETE CASCADE,
               key TEXT NOT NULL, value_enc TEXT NOT NULL, is_secret INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY(app_name, key));
             CREATE TABLE IF NOT EXISTS releases(
               id INTEGER PRIMARY KEY, app_name TEXT NOT NULL, version TEXT NOT NULL,
               sha256 TEXT NOT NULL, size INTEGER NOT NULL, created_at INTEGER NOT NULL,
               UNIQUE(app_name, version));
             CREATE TABLE IF NOT EXISTS tokens(
               id INTEGER PRIMARY KEY, name TEXT NOT NULL, hash TEXT NOT NULL UNIQUE,
               kind TEXT NOT NULL, scope TEXT NOT NULL, app_name TEXT,
               value_enc TEXT,
               created_at INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0,
               last_used_at INTEGER);
             CREATE TABLE IF NOT EXISTS app_deps(
               app_name TEXT NOT NULL, kind TEXT NOT NULL, package TEXT NOT NULL,
               pack_hash TEXT NOT NULL, updated_at INTEGER NOT NULL,
               PRIMARY KEY(app_name, kind, package));
             CREATE TABLE IF NOT EXISTS audit(
               id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, actor TEXT NOT NULL,
               action TEXT NOT NULL, app_name TEXT, result TEXT NOT NULL, detail TEXT);",
        ).map_err(e)?;
        let has_col: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name='backup_paths_json'",
            [], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
        if !has_col {
            conn.execute("ALTER TABLE apps ADD COLUMN backup_paths_json TEXT NOT NULL DEFAULT '[]'", [])
                .map_err(e)?;
        }
        let has_note: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name='note'",
            [], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
        if !has_note {
            conn.execute("ALTER TABLE apps ADD COLUMN note TEXT NOT NULL DEFAULT ''", [])
                .map_err(e)?;
        }
        let has_value_enc: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('tokens') WHERE name='value_enc'",
            [], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
        if !has_value_enc {
            conn.execute("ALTER TABLE tokens ADD COLUMN value_enc TEXT", [])
                .map_err(e)?;
        }
        Ok(Db(conn))
    }

    pub fn meta_get(&self, key: &str) -> R<Option<String>> {
        self.0.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional().map_err(e)
    }
    pub fn meta_set(&self, key: &str, value: &str) -> R<()> {
        self.0.execute("INSERT INTO meta(key,value) VALUES(?1,?2)
                        ON CONFLICT(key) DO UPDATE SET value=?2", params![key, value])
            .map_err(e)?; Ok(())
    }

    pub fn used_ports(&self) -> R<HashSet<u16>> {
        let mut stmt = self.0.prepare("SELECT port FROM apps").map_err(e)?;
        let rows = stmt.query_map([], |r| r.get::<_, i64>(0)).map_err(e)?;
        let mut set = HashSet::new();
        for r in rows { set.insert(r.map_err(e)? as u16); }
        Ok(set)
    }

    fn row_to_app(r: &rusqlite::Row) -> rusqlite::Result<AppRow> {
        let args_json: String = r.get(2)?;
        Ok(AppRow {
            name: r.get(0)?, port: r.get::<_, i64>(1)? as u16,
            args: serde_json::from_str(&args_json).unwrap_or_default(),
            health_path: r.get(3)?, memory_mb: r.get::<_, i64>(4)? as u32,
            cpu_percent: r.get::<_, i64>(5)? as u32, public_mode: r.get(6)?,
            domain: r.get(7)?,
            backup_paths: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
            desired_state: r.get(9)?,
            current_version: r.get(10)?, prev_version: r.get(11)?,
            created_at: r.get(12)?, updated_at: r.get(13)?,
            note: r.get(14)?,
        })
    }
    const APP_COLS: &'static str = "name,port,args_json,health_path,memory_mb,cpu_percent,\
        public_mode,domain,backup_paths_json,desired_state,current_version,prev_version,created_at,updated_at,note";

    pub fn list_apps(&self) -> R<Vec<AppRow>> {
        let mut stmt = self.0.prepare(&format!("SELECT {} FROM apps ORDER BY name", Self::APP_COLS)).map_err(e)?;
        let rows = stmt.query_map([], Self::row_to_app).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }
    pub fn get_app(&self, name: &str) -> R<Option<AppRow>> {
        self.0.query_row(&format!("SELECT {} FROM apps WHERE name=?1", Self::APP_COLS),
            [name], Self::row_to_app).optional().map_err(e)
    }
    pub fn insert_app(&self, spec: &AppSpec) -> R<()> {
        let now = now_secs();
        self.0.execute(
            "INSERT INTO apps(name,port,args_json,health_path,memory_mb,cpu_percent,public_mode,domain,backup_paths_json,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
            params![spec.name, spec.port, serde_json::to_string(&spec.args).unwrap(),
                    spec.health_path, spec.memory_mb, spec.cpu_percent, spec.public_mode,
                    spec.domain, serde_json::to_string(&spec.backup_paths).unwrap(), now]).map_err(e)?;
        Ok(())
    }
    pub fn update_app(&self, spec: &AppSpec) -> R<()> {
        self.0.execute(
            "UPDATE apps SET args_json=?2,health_path=?3,memory_mb=?4,cpu_percent=?5,
             public_mode=?6,domain=?7,backup_paths_json=?8,updated_at=?9 WHERE name=?1",
            params![spec.name, serde_json::to_string(&spec.args).unwrap(), spec.health_path,
                    spec.memory_mb, spec.cpu_percent, spec.public_mode, spec.domain,
                    serde_json::to_string(&spec.backup_paths).unwrap(), now_secs()])
            .map_err(e)?; Ok(())
    }
    pub fn delete_app(&self, name: &str) -> R<()> {
        self.0.execute("DELETE FROM env_vars WHERE app_name=?1", [name]).map_err(e)?;
        self.0.execute("DELETE FROM releases WHERE app_name=?1", [name]).map_err(e)?;
        self.0.execute("DELETE FROM app_deps WHERE app_name=?1", [name]).map_err(e)?;
        // Revoke/delete tokens restricted to this app so they cannot become valid again if the name is reused.
        self.0.execute("DELETE FROM tokens WHERE app_name=?1", [name]).map_err(e)?;
        self.0.execute("DELETE FROM apps WHERE name=?1", [name]).map_err(e)?;
        Ok(())
    }
    pub fn set_desired(&self, name: &str, state: &str) -> R<()> {
        self.0.execute("UPDATE apps SET desired_state=?2,updated_at=?3 WHERE name=?1",
            params![name, state, now_secs()]).map_err(e)?; Ok(())
    }
    pub fn set_versions(&self, name: &str, current: Option<&str>, prev: Option<&str>) -> R<()> {
        self.0.execute("UPDATE apps SET current_version=?2,prev_version=?3,updated_at=?4 WHERE name=?1",
            params![name, current, prev, now_secs()]).map_err(e)?; Ok(())
    }
    pub fn set_note(&self, name: &str, note: &str) -> R<()> {
        self.0.execute("UPDATE apps SET note=?2,updated_at=?3 WHERE name=?1",
            params![name, note, now_secs()]).map_err(e)?; Ok(())
    }

    pub fn set_env(&self, app: &str, key: &str, value_enc: &str, is_secret: bool) -> R<()> {
        self.0.execute(
            "INSERT INTO env_vars(app_name,key,value_enc,is_secret) VALUES(?1,?2,?3,?4)
             ON CONFLICT(app_name,key) DO UPDATE SET value_enc=?3,is_secret=?4",
            params![app, key, value_enc, is_secret as i64]).map_err(e)?; Ok(())
    }
    pub fn delete_env(&self, app: &str, key: &str) -> R<()> {
        self.0.execute("DELETE FROM env_vars WHERE app_name=?1 AND key=?2", params![app, key])
            .map_err(e)?; Ok(())
    }
    pub fn clear_env(&self, app: &str) -> R<()> {
        self.0.execute("DELETE FROM env_vars WHERE app_name=?1", [app]).map_err(e)?; Ok(())
    }
    /// (key, value_enc, is_secret)
    pub fn list_env(&self, app: &str) -> R<Vec<(String, String, bool)>> {
        let mut stmt = self.0.prepare(
            "SELECT key,value_enc,is_secret FROM env_vars WHERE app_name=?1 ORDER BY key").map_err(e)?;
        let rows = stmt.query_map([app], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)))
            .map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn record_release(&self, app: &str, version: &str, sha: &str, size: u64) -> R<()> {
        self.0.execute(
            "INSERT INTO releases(app_name,version,sha256,size,created_at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(app_name,version) DO NOTHING",
            params![app, version, sha, size as i64, now_secs()]).map_err(e)?; Ok(())
    }
    pub fn release_sha(&self, app: &str, version: &str) -> R<Option<String>> {
        self.0.query_row(
            "SELECT sha256 FROM releases WHERE app_name=?1 AND version=?2",
            params![app, version], |r| r.get(0)).optional().map_err(e)
    }
    pub fn list_releases(&self, app: &str) -> R<Vec<serde_json::Value>> {
        let mut stmt = self.0.prepare(
            "SELECT version,sha256,size,created_at FROM releases WHERE app_name=?1 ORDER BY created_at DESC")
            .map_err(e)?;
        let rows = stmt.query_map([app], |r| Ok(serde_json::json!({
            "version": r.get::<_, String>(0)?, "sha256": r.get::<_, String>(1)?,
            "size": r.get::<_, i64>(2)?, "created_at": fmt_ts(r.get::<_, i64>(3)?),
        }))).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn insert_token(&self, name: &str, hash: &str, kind: &str, scope: &str, app: Option<&str>) -> R<i64> {
        self.insert_token_with_secret(name, hash, kind, scope, app, None)
    }
    pub fn insert_token_with_secret(&self, name: &str, hash: &str, kind: &str, scope: &str,
                                     app: Option<&str>, value_enc: Option<&str>) -> R<i64> {
        self.0.execute(
            "INSERT INTO tokens(name,hash,kind,scope,app_name,value_enc,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![name, hash, kind, scope, app, value_enc, now_secs()]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }
    /// Latest non-revoked app token for which we stored an encrypted copy.
    pub fn active_app_token(&self, app: &str) -> R<Option<(i64, String)>> {
        self.0.query_row(
            "SELECT id,value_enc FROM tokens WHERE app_name=?1 AND kind='app' AND revoked=0
             AND value_enc IS NOT NULL ORDER BY id DESC LIMIT 1",
            [app], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional().map_err(e)
    }
    pub fn revoke_app_tokens(&self, app: &str) -> R<usize> {
        self.0.execute(
            "UPDATE tokens SET revoked=1 WHERE app_name=?1 AND kind='app' AND revoked=0",
            [app]).map_err(e)
    }
    pub fn token_by_hash(&self, hash: &str) -> R<Option<TokenRow>> {
        self.0.query_row(
            "SELECT id,name,kind,scope,app_name,created_at,revoked,last_used_at FROM tokens WHERE hash=?1",
            [hash], |r| Ok(TokenRow {
                id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, scope: r.get(3)?,
                app_name: r.get(4)?, created_at: r.get(5)?,
                revoked: r.get::<_, i64>(6)? != 0, last_used_at: r.get(7)?,
            })).optional().map_err(e)
    }
    pub fn list_tokens(&self) -> R<Vec<TokenRow>> {
        let mut stmt = self.0.prepare(
            "SELECT id,name,kind,scope,app_name,created_at,revoked,last_used_at FROM tokens ORDER BY id")
            .map_err(e)?;
        let rows = stmt.query_map([], |r| Ok(TokenRow {
            id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, scope: r.get(3)?,
            app_name: r.get(4)?, created_at: r.get(5)?,
            revoked: r.get::<_, i64>(6)? != 0, last_used_at: r.get(7)?,
        })).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }
    pub fn revoke_token(&self, id: i64) -> R<bool> {
        Ok(self.0.execute("UPDATE tokens SET revoked=1 WHERE id=?1", [id]).map_err(e)? > 0)
    }
    pub fn touch_token(&self, id: i64) {
        let _ = self.0.execute("UPDATE tokens SET last_used_at=?2 WHERE id=?1", params![id, now_secs()]);
    }

    pub fn record_deps(&self, app: &str, kind: &str, packages: &[String], pack_hash: &str) -> R<()> {
        self.0.execute("DELETE FROM app_deps WHERE app_name=?1 AND kind=?2",
                       params![app, kind]).map_err(e)?;
        for pkg in packages {
            self.0.execute(
                "INSERT INTO app_deps(app_name,kind,package,pack_hash,updated_at) VALUES(?1,?2,?3,?4,?5)",
                params![app, kind, pkg, pack_hash, now_secs()]).map_err(e)?;
        }
        Ok(())
    }
    pub fn list_deps(&self, app: &str) -> R<Vec<serde_json::Value>> {
        let mut stmt = self.0.prepare(
            "SELECT kind,package,pack_hash FROM app_deps WHERE app_name=?1 ORDER BY kind,package")
            .map_err(e)?;
        let rows = stmt.query_map([app], |r| Ok(serde_json::json!({
            "kind": r.get::<_, String>(0)?, "package": r.get::<_, String>(1)?,
            "pack_hash": r.get::<_, String>(2)?,
        }))).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn audit(&self, actor: &str, action: &str, app: Option<&str>, result: &str, detail: &str) {
        let _ = self.0.execute(
            "INSERT INTO audit(ts,actor,action,app_name,result,detail) VALUES(?1,?2,?3,?4,?5,?6)",
            params![now_secs(), actor, action, app, result, detail]);
    }
    pub fn list_audit(&self, limit: i64) -> R<Vec<serde_json::Value>> {
        let mut stmt = self.0.prepare(
            "SELECT ts,actor,action,app_name,result,detail FROM audit ORDER BY id DESC LIMIT ?1")
            .map_err(e)?;
        let rows = stmt.query_map([limit], |r| Ok(serde_json::json!({
            "ts": fmt_ts(r.get::<_, i64>(0)?), "actor": r.get::<_, String>(1)?,
            "action": r.get::<_, String>(2)?, "app": r.get::<_, Option<String>>(3)?,
            "result": r.get::<_, String>(4)?, "detail": r.get::<_, Option<String>>(5)?,
        }))).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }
}
