//! bindock.toml manifest: strict TOML-subset parser (no extra deps).
//! Supported: string / integer / array-of-strings values, [env] table, comments.
use crate::common::*;

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub name: String,
    pub args: Vec<String>,
    pub health_path: String,
    pub memory_mb: u32,
    pub cpu_percent: u32,
    pub public_mode: String,
    pub domain: Option<String>,
    pub backup_paths: Vec<String>,
    pub env: Vec<(String, String, bool)>, // key, value, is_secret
}

fn parse_string(v: &str) -> Result<String, String> {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    _ => return Err(format!("bad escape in {v}")),
                }
            } else { out.push(c); }
        }
        Ok(out)
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        Ok(v[1..v.len() - 1].to_string())
    } else {
        Err(format!("expected quoted string, got {v:?}"))
    }
}

fn parse_array(v: &str) -> Result<Vec<String>, String> {
    let v = v.trim();
    if !v.starts_with('[') || !v.ends_with(']') {
        return Err(format!("expected array, got {v:?}"));
    }
    let inner = v[1..v.len() - 1].trim();
    if inner.is_empty() { return Ok(vec![]); }
    // split on commas not inside quotes (both double and single quoted strings)
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    for c in inner.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if q == '"' {
                if escape { escape = false; }
                else if c == '\\' { escape = true; }
                else if c == '"' { quote = None; }
            } else if c == '\'' {
                quote = None;
            }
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
    parts.iter().map(|p| parse_string(p)).collect()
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

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let mut m = Manifest {
        health_path: "/health".into(), memory_mb: 256, cpu_percent: 50,
        public_mode: "private".into(), ..Default::default()
    };
    let mut secret_keys: Vec<String> = vec![];
    let mut raw_env: Vec<(String, String)> = vec![];
    let mut section = "";
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() { continue; }
        if line.starts_with('[') {
            section = match line { "[env]" => "env", other => return Err(
                format!("line {}: unknown section {other}", lineno + 1)) };
            continue;
        }
        let Some(eq) = line.find('=') else {
            return Err(format!("line {}: expected key = value", lineno + 1));
        };
        let key = line[..eq].trim();
        let value = line[eq + 1..].trim();
        let err = |e: String| format!("line {}: {e}", lineno + 1);
        if section == "env" {
            if !valid_env_key(key) { return Err(err(format!("invalid env key {key}"))); }
            raw_env.push((key.to_string(), parse_string(value).map_err(err)?));
            continue;
        }
        match key {
            "name" => m.name = parse_string(value).map_err(err)?,
            "args" => m.args = parse_array(value).map_err(err)?,
            "health_path" => m.health_path = parse_string(value).map_err(err)?,
            "memory_mb" => m.memory_mb = value.parse().map_err(|_| err("memory_mb must be integer".into()))?,
            "cpu_percent" => m.cpu_percent = value.parse().map_err(|_| err("cpu_percent must be integer".into()))?,
            "public_mode" => m.public_mode = parse_string(value).map_err(err)?,
            "domain" => m.domain = Some(parse_string(value).map_err(err)?),
            "backup_paths" => m.backup_paths = parse_array(value).map_err(err)?,
            "secret_keys" => secret_keys = parse_array(value).map_err(err)?,
            other => return Err(err(format!("unknown key {other:?}"))),
        }
    }
    if !valid_name(&m.name) {
        return Err("manifest name must be a slug: a-z, 0-9, '-'".into());
    }
    if !["private", "domain", "port"].contains(&m.public_mode.as_str()) {
        return Err("public_mode must be private|domain|port".into());
    }
    if !valid_health_path(&m.health_path) {
        return Err("health_path must start with / and contain no whitespace/control chars".into());
    }
    if m.memory_mb == 0 || m.memory_mb > 65536 || m.cpu_percent == 0 || m.cpu_percent > 400 {
        return Err("memory_mb/cpu_percent out of range".into());
    }
    if m.args.len() > 64 || m.args.iter().any(|a| !valid_arg(a)) {
        return Err("args must be <=64 entries without control characters".into());
    }
    if let Some(d) = &m.domain {
        if !valid_domain(d) {
            return Err(format!("invalid domain: {d}"));
        }
    }
    for p in &m.backup_paths {
        if !valid_backup_path(p) {
            return Err(format!("backup_paths must be relative to DATA_DIR: {p}"));
        }
    }
    for (k, v) in &raw_env {
        if !valid_env_value(v) {
            return Err(format!("env {k} contains invalid control character"));
        }
    }
    m.env = raw_env.into_iter()
        .map(|(k, v)| { let s = secret_keys.contains(&k); (k, v, s) }).collect();
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_full_manifest() {
        let m = parse_manifest(r#"
            # comment
            name = "my-app"
            args = ["serve", "--fast"]
            health_path = "/healthz"
            memory_mb = 128
            cpu_percent = 25
            public_mode = "domain"
            domain = "app.example.com"
            backup_paths = ["db.sqlite", "uploads"]
            secret_keys = ["API_KEY"]
            [env]
            LOG_LEVEL = "info"
            API_KEY = "s3cr3t # not comment"
        "#).unwrap();
        assert_eq!(m.name, "my-app");
        assert_eq!(m.args, vec!["serve", "--fast"]);
        assert_eq!(m.memory_mb, 128);
        assert_eq!(m.backup_paths.len(), 2);
        assert_eq!(m.env.len(), 2);
        assert!(m.env.iter().find(|(k, _, _)| k == "API_KEY").unwrap().2);
        assert!(!m.env.iter().find(|(k, _, _)| k == "LOG_LEVEL").unwrap().2);
    }
    #[test]
    fn rejects_bad_manifests() {
        assert!(parse_manifest("name = \"Bad Name\"").is_err());
        assert!(parse_manifest("name = \"ok\"\nunknown = 1").is_err());
        assert!(parse_manifest("name = \"ok\"\nbackup_paths = [\"/etc\"]").is_err());
        assert!(parse_manifest("[nope]\nx = \"y\"").is_err());
        assert!(parse_manifest("memory_mb = 128").is_err()); // no name
        assert!(parse_manifest("name = \"ok\"\nargs = [\"x\\nUser=root\"]").is_err());
        assert!(parse_manifest("name = \"ok\"\nhealth_path = \"/h\\r\\nX: y\"").is_err());
        assert!(parse_manifest("name = \"ok\"\ndomain = \"bad domain\"").is_err());
        assert!(parse_manifest("name = \"ok\"\n[env]\nA = \"line1\\nline2\"").is_err());
    }

    #[test]
    fn parses_quotes_and_comments() {
        let m = parse_manifest(r#"
            name = 'my-app' # comment after single-quoted
            args = ['serve', "--flag=a,b"]
            health_path = "/health#frag"
            [env]
            SINGLE = 'a # not a comment'
        "#).unwrap();
        assert_eq!(m.name, "my-app");
        assert_eq!(m.args, vec!["serve", "--flag=a,b"]);
        assert_eq!(m.health_path, "/health#frag");
        assert_eq!(m.env[0].1, "a # not a comment");
    }
}
