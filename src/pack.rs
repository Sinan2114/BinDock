//! pack.toml + zip package handling.
//!
//! A deployable zip contains:
//!   bindock.toml   (optional manifest; name must match the target app)
//!   bin/<binary>   (exactly one regular file; or a top-level `app` file)
//!   files/**       (bundled files extracted into the release)
//!   pack.toml      (optional dependency declaration)
//!
//! pack.toml sections: [apt] packages, [pip] packages (pinned name==version),
//! [check] commands (argv strings, no shell). Everything is validated with
//! strict allowlist regexes by hand — no shell strings ever reach the agent.
use crate::common::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Pack {
    #[serde(default)] pub apt: Vec<String>,
    #[serde(default)] pub pip: Vec<String>,
    #[serde(default)] pub check: Vec<Vec<String>>,
}
impl Pack {
    pub fn is_empty(&self) -> bool {
        self.apt.is_empty() && self.pip.is_empty() && self.check.is_empty()
    }
    pub fn hash(&self) -> String {
        let json = serde_json::to_string(self)
            .expect("Pack serialization cannot fail for Vec<String> fields");
        sha256_hex(json.as_bytes())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.apt.len() > 64 || self.pip.len() > 128 || self.check.len() > 16 {
            return Err("pack: too many entries".into());
        }
        for p in &self.apt {
            if !valid_apt_package(p) {
                return Err(format!("pack: invalid apt package name {p:?}"));
            }
        }
        for p in &self.pip {
            if !valid_pip_package(p) {
                return Err(format!("pack: pip package must be pinned name==version, got {p:?}"));
            }
        }
        for cmd in &self.check {
            if !valid_check_command(cmd) {
                return Err(format!("pack: check command must be a bare program name plus simple --flags (no shells/interpreters/scripts): {:?}", cmd));
            }
        }
        Ok(())
    }
}

/// Programs that must never be used as a `[check]` executable: shells,
/// interpreters, package managers, network/file tools, privilege tools.
const DENIED_CHECK_PROGRAMS: &[&str] = &[
    "sh", "bash", "dash", "zsh", "ksh", "csh", "tcsh", "fish", "ash", "busybox",
    "env", "xargs", "sudo", "su", "runuser", "systemctl", "service", "init",
    "awk", "gawk", "mawk", "nawk", "sed", "find", "tar", "unzip", "zip",
    "apt", "apt-get", "aptitude", "dpkg", "dpkg-query", "pip", "pip3", "pipx",
    "npm", "npx", "yarn", "pnpm", "cargo", "rustc", "go", "java",
    "curl", "wget", "nc", "ncat", "netcat", "socat", "ssh", "scp", "sftp", "rsync",
    "git", "make", "gcc", "g++", "cc", "clang",
    "rm", "cp", "mv", "ln", "chmod", "chown", "chgrp", "dd", "truncate",
    "kill", "pkill", "killall", "mount", "umount", "crontab", "at", "batch",
    "docker", "podman", "nsenter", "unshare", "eval", "exec", "source", ".",
];

fn check_program_allowed(prog: &str) -> bool {
    if prog.is_empty() || prog.len() > 128 || prog.starts_with('-') { return false; }
    if !prog.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false) { return false; }
    if !prog.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+')) { return false; }
    let lower = prog.to_ascii_lowercase();
    if DENIED_CHECK_PROGRAMS.iter().any(|d| lower == *d) { return false; }
    // Reject versioned interpreters (python3, python3.11, ruby3.2, lua5.4, ...).
    const DENIED_PREFIXES: &[&str] = &["python", "pypy", "perl", "ruby", "node", "php", "lua"];
    if DENIED_PREFIXES.iter().any(|p| lower.starts_with(p)) { return false; }
    true
}

/// A check command is verification-only: a bare program name followed by 1-7
/// simple `-flag` tokens. No paths, scripts, interpreters, or free-form args.
fn valid_check_command(cmd: &[String]) -> bool {
    if cmd.is_empty() || cmd.len() > 8 { return false; }
    if !check_program_allowed(&cmd[0]) { return false; }
    for tok in cmd.iter().skip(1) {
        if tok.is_empty() || tok.len() > 128 || !tok.starts_with('-') { return false; }
        if !tok.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | ':' | ',')) {
            return false;
        }
    }
    true
}

/// Debian package name: lowercase alnum, '+', '-', '.', at least 2 chars,
/// must start with alnum. No version/arch suffixes, no options.
pub fn valid_apt_package(p: &str) -> bool {
    p.len() >= 2 && p.len() <= 128
        && p.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
}

/// pip requirement pinned exactly: name==version (extras allowed in name).
pub fn valid_pip_package(p: &str) -> bool {
    let Some((name, version)) = p.split_once("==") else { return false };
    if name.is_empty() || version.is_empty() || p.len() > 256 { return false; }
    let name_ok = name.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '[' | ']' | ','));
    let ver_ok = version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '!'));
    name_ok && ver_ok && !version.starts_with('-')
}

fn parse_array(v: &str) -> Result<Vec<String>, String> {
    let v = v.trim();
    if !v.starts_with('[') || !v.ends_with(']') {
        return Err(format!("expected array, got {v:?}"));
    }
    let inner = v[1..v.len() - 1].trim();
    if inner.is_empty() { return Ok(vec![]); }
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in inner.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q { quote = None; }
        } else if c == ',' {
            parts.push(cur.trim().to_string());
            cur.clear();
        } else {
            if c == '"' || c == '\'' { quote = Some(c); }
            cur.push(c);
        }
    }
    if quote.is_some() { return Err(format!("unterminated string in array: {v}")); }
    if !cur.trim().is_empty() { parts.push(cur.trim().to_string()); }
    parts.iter().map(|p| {
        let p = p.trim();
        if p.len() >= 2 && ((p.starts_with('"') && p.ends_with('"'))
            || (p.starts_with('\'') && p.ends_with('\''))) {
            Ok(p[1..p.len() - 1].to_string())
        } else {
            Err(format!("expected quoted string, got {p:?}"))
        }
    }).collect()
}

fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (i, c) in line.char_indices() {
        if let Some(q) = quote {
            if q == '"' {
                if escape { escape = false; }
                else if c == '\\' { escape = true; }
                else if c == '"' { quote = None; }
            } else if c == '\'' {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '#' {
            return &line[..i];
        }
    }
    line
}

pub fn parse_pack(text: &str) -> Result<Pack, String> {
    let mut pack = Pack::default();
    let mut section = "";
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() { continue; }
        if line.starts_with('[') {
            section = match line {
                "[apt]" => "apt", "[pip]" => "pip", "[check]" => "check",
                other => return Err(format!("pack line {}: unknown section {other}", lineno + 1)),
            };
            continue;
        }
        let Some(eq) = line.find('=') else {
            return Err(format!("pack line {}: expected key = value", lineno + 1));
        };
        let key = line[..eq].trim();
        let value = line[eq + 1..].trim();
        let err = |e: String| format!("pack line {}: {e}", lineno + 1);
        match (section, key) {
            ("apt", "packages") => pack.apt = parse_array(value).map_err(err)?,
            ("pip", "packages") => pack.pip = parse_array(value).map_err(err)?,
            ("check", "commands") => {
                pack.check = parse_array(value).map_err(err)?
                    .iter().map(|c| c.split_whitespace().map(|s| s.to_string()).collect()).collect();
            }
            _ => return Err(err(format!("unknown key {key:?} in section [{section}]"))),
        }
    }
    pack.validate()?;
    Ok(pack)
}

// --- zip package ---

pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_ZIP_TOTAL: u64 = 512 * 1024 * 1024;
pub const MAX_ZIP_FILE: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct ZipInfo {
    pub bin_entry: String,
    pub files: Vec<String>,
    pub manifest: Option<String>,
    pub pack: Option<Pack>,
    pub total_size: u64,
}

pub fn is_zip(body: &[u8]) -> bool {
    body.len() >= 4 && &body[..4] == b"PK\x03\x04"
}

fn safe_entry_name(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 1024 || name.contains('\\') || name.contains('\0') {
        return Err(format!("zip: bad entry name {name:?}"));
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return Err(format!("zip: absolute entry path {name:?}"));
    }
    for c in path.components() {
        match c {
            Component::Normal(_) => {}
            _ => return Err(format!("zip: unsafe entry path {name:?}")),
        }
    }
    Ok(path.to_path_buf())
}

/// Inspect a zip package without extracting. Validates structure and pack.
pub fn inspect_zip(body: &[u8]) -> Result<ZipInfo, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(body))
        .map_err(|e| format!("zip: {e}"))?;
    if zip.len() > MAX_ZIP_ENTRIES {
        return Err("zip: too many entries".into());
    }
    let mut info = ZipInfo::default();
    let mut bin_entries: Vec<String> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("zip: {e}"))?;
        let name = entry.name().to_string();
        if name.ends_with('/') { continue; }
        safe_entry_name(&name)?;
        if !seen.insert(name.clone()) {
            return Err(format!("zip: duplicate entry {name:?}"));
        }
        // Reject symlinks and other non-regular unix file types.
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 {
                return Err(format!("zip: entry {name:?} is not a regular file"));
            }
        }
        if entry.size() > MAX_ZIP_FILE {
            return Err(format!("zip: entry {name:?} too large"));
        }
        info.total_size += entry.size();
        if info.total_size > MAX_ZIP_TOTAL {
            return Err("zip: total uncompressed size too large".into());
        }
        match name.as_str() {
            "bindock.toml" | "pack.toml" => {
                const MAX_META: u64 = 64 * 1024;
                if entry.size() > MAX_META {
                    return Err(format!("zip: {name} too large"));
                }
                let mut s = String::new();
                let mut limited = (&mut entry).take(MAX_META + 1);
                limited.read_to_string(&mut s).map_err(|e| e.to_string())?;
                if s.len() as u64 > MAX_META {
                    return Err(format!("zip: {name} too large"));
                }
                if name == "bindock.toml" {
                    info.manifest = Some(s);
                } else {
                    info.pack = Some(parse_pack(&s)?);
                }
            }
            "app" => bin_entries.push(name),
            _ if name.starts_with("bin/") && name.matches('/').count() == 1 => {
                bin_entries.push(name);
            }
            _ if name.starts_with("files/") => info.files.push(name),
            _ => return Err(format!(
                "zip: unexpected entry {name:?} (allowed: bindock.toml, pack.toml, bin/<binary>, files/**)")),
        }
    }
    if bin_entries.len() != 1 {
        return Err(format!("zip: expected exactly one binary under bin/ (or top-level app), found {}",
                           bin_entries.len()));
    }
    info.bin_entry = bin_entries.remove(0);
    Ok(info)
}

/// Extract a validated zip into a release dir: bin -> app (0755),
/// files/** -> files/** (0644), pack.toml kept for reference.
pub fn extract_zip(body: &[u8], dest_dir: &Path) -> Result<ZipInfo, String> {
    let info = inspect_zip(body)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(body))
        .map_err(|e| format!("zip: {e}"))?;
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let mut extracted_total: u64 = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("zip: {e}"))?;
        let name = entry.name().to_string();
        if name.ends_with('/') { continue; }
        let (target, mode) = if name == info.bin_entry {
            (dest_dir.join("app"), 0o755)
        } else if let Some(rel) = name.strip_prefix("files/") {
            (dest_dir.join("files").join(safe_entry_name(rel)?), 0o644)
        } else if name == "pack.toml" || name == "bindock.toml" {
            (dest_dir.join(&name), 0o644)
        } else {
            continue;
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        // Enforce real decompressed byte limits (do not trust zip headers).
        let mut limited = (&mut entry).take(MAX_ZIP_FILE + 1);
        let copied = std::io::copy(&mut limited, &mut out).map_err(|e| e.to_string())?;
        drop(out);
        if copied > MAX_ZIP_FILE {
            let _ = std::fs::remove_file(&target);
            return Err(format!("zip: entry {name:?} expands beyond {MAX_ZIP_FILE} bytes"));
        }
        extracted_total = extracted_total.saturating_add(copied);
        if extracted_total > MAX_ZIP_TOTAL {
            let _ = std::fs::remove_file(&target);
            return Err("zip: total uncompressed size too large".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn pack_parse_and_validate() {
        let p = parse_pack("[apt]\npackages=[\"ffmpeg\",\"python3-venv\"]\n[pip]\npackages=[\"google-colab-cli==0.8.1\"]\n[check]\ncommands=[\"ffmpeg -version\",\"colab --help\"]\n").unwrap();
        assert_eq!(p.apt.len(), 2);
        assert_eq!(p.pip.len(), 1);
        assert_eq!(p.check[0], vec!["ffmpeg", "-version"]);
        assert!(parse_pack("[apt]\npackages=[\"--allow-unauthenticated\"]").is_err());
        assert!(parse_pack("[apt]\npackages=[\"ffmpeg;rm\"]").is_err());
        assert!(parse_pack("[pip]\npackages=[\"requests\"]").is_err()); // unpinned
        assert!(parse_pack("[pip]\npackages=[\"https://evil/x.tgz\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"sh -c id\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"bash -c id\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"python3 -c __import__('os').system('id')\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"/bin/sh -c id\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"ffmpeg -i /etc/passwd\"]").is_err());
        assert!(parse_pack("[check]\ncommands=[\"colab --version\"]").is_ok());
        assert!(parse_pack("[npm]\npackages=[\"x\"]").is_err());
        assert!(!parse_pack("[check]\ncommands=[\"ffmpeg -version\"]").unwrap().is_empty());
    }

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            for (name, data) in entries {
                zw.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn zip_inspect_and_extract() {
        let body = make_zip(&[
            ("bin/myapp", b"ELF..."),
            ("files/colab/worker.py", b"print(1)"),
            ("pack.toml", b"[apt]\npackages=[\"ffmpeg\"]\n"),
        ]);
        let info = inspect_zip(&body).unwrap();
        assert_eq!(info.bin_entry, "bin/myapp");
        assert_eq!(info.files.len(), 1);
        assert_eq!(info.pack.unwrap().apt, vec!["ffmpeg"]);
        let dir = std::env::temp_dir().join(format!("bindock-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        extract_zip(&body, &dir).unwrap();
        assert!(dir.join("app").exists());
        assert!(dir.join("files/colab/worker.py").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_rejects_slip_and_extras() {
        assert!(inspect_zip(&make_zip(&[("bin/a", b"x"), ("files/../evil", b"x")])).is_err());
        assert!(inspect_zip(&make_zip(&[("bin/a", b"x"), ("/etc/passwd", b"x")])).is_err());
        assert!(inspect_zip(&make_zip(&[("bin/a", b"x"), ("random.txt", b"x")])).is_err());
        assert!(inspect_zip(&make_zip(&[("files/x", b"x")])).is_err()); // no binary
        assert!(inspect_zip(&make_zip(&[("bin/a", b"x"), ("bin/b", b"x")])).is_err());
        assert!(inspect_zip(&make_zip(&[("bin/a", b"x"), ("files/x", b"1"), ("files/x", b"2")])).is_err());
    }
}
