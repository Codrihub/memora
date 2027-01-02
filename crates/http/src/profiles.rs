use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) fn mcp_url(host: Option<&str>) -> String {
    host.and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .filter(|authority| !authority.host().is_empty())
        .map(|authority| format!("http://{authority}/mcp"))
        .unwrap_or_else(|| "http://127.0.0.1/mcp".to_string())
}

pub(crate) fn write_profile(
    dir: &Path,
    key_id: &str,
    name: &str,
    api_key: &str,
    url: &str,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = match find_profile(dir, key_id)? {
        Some(path) => path,
        None => choose_path(dir, key_id, name, None)?,
    };
    let profile = json!({
        "agent": slug(name),
        "name": name,
        "description": "",
        "role": "agent",
        "key_id": key_id,
        "server": "MemoraPlus",
        "url": url,
        "api_key": api_key,
    });
    write_atomic(&path, &profile)
}

pub(crate) fn rotate_profile(
    dir: &Path,
    key_id: &str,
    name: &str,
    api_key: &str,
    fallback_url: &str,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let Some(path) = find_profile(dir, key_id)? else {
        return write_profile(dir, key_id, name, api_key, fallback_url);
    };
    let mut profile = read_profile(&path)?;
    profile["api_key"] = Value::String(api_key.to_string());
    profile["name"] = Value::String(name.to_string());
    profile["agent"] = Value::String(slug(name));
    write_atomic(&path, &profile)
}

pub(crate) fn rename_profile(dir: &Path, key_id: &str, name: &str) -> io::Result<()> {
    let Some(old_path) = find_profile(dir, key_id)? else {
        return Ok(());
    };
    let mut profile = read_profile(&old_path)?;
    profile["name"] = Value::String(name.to_string());
    profile["agent"] = Value::String(slug(name));
    let new_path = choose_path(dir, key_id, name, Some(&old_path))?;
    write_atomic(&new_path, &profile)?;
    if old_path != new_path {
        fs::remove_file(old_path)?;
    }
    Ok(())
}

pub(crate) fn remove_profile(dir: &Path, key_id: &str) -> io::Result<()> {
    if let Some(path) = find_profile(dir, key_id)? {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(crate) fn slug(name: &str) -> String {
    let mut result = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            result.push(ch);
        } else if !result.is_empty() && !result.ends_with('-') {
            result.push('-');
        }
    }
    let result = result.trim_matches('-');
    let result: String = result.chars().take(48).collect();
    let result = result.trim_end_matches('-');
    if result.is_empty() {
        "agent".to_string()
    } else {
        result.to_string()
    }
}

fn find_profile(dir: &Path, key_id: &str) -> io::Result<Option<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(profile) = read_profile(&path) else {
            continue;
        };
        if profile["key_id"].as_str() == Some(key_id) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn read_profile(path: &Path) -> io::Result<Value> {
    let text = fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn choose_path(
    dir: &Path,
    key_id: &str,
    name: &str,
    current: Option<&Path>,
) -> io::Result<PathBuf> {
    let base = dir.join(format!("{}.json", slug(name)));
    if current == Some(base.as_path()) || !base.exists() || file_belongs_to(&base, key_id)? {
        return Ok(base);
    }

    let suffix: String = key_id
        .strip_prefix("k_")
        .unwrap_or(key_id)
        .chars()
        .filter(|ch| ch.is_ascii_hexdigit())
        .take(8)
        .collect();
    let suffixed = dir.join(format!("{}-{suffix}.json", slug(name)));
    if current == Some(suffixed.as_path())
        || !suffixed.exists()
        || file_belongs_to(&suffixed, key_id)?
    {
        return Ok(suffixed);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "agent profile filename is already used by another key",
    ))
}

fn file_belongs_to(path: &Path, key_id: &str) -> io::Result<bool> {
    match read_profile(path) {
        Ok(profile) => Ok(profile["key_id"].as_str() == Some(key_id)),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(false),
        Err(error) => Err(error),
    }
}

fn write_atomic(path: &Path, profile: &Value) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "profile path has no parent"))?;
    let temp_path = loop {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".profile-{}-{id}.tmp", std::process::id()));
        match open_private(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let (temp_path, mut file) = temp_path;
    let result = (|| {
        serde_json::to_writer_pretty(&mut file, profile)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temp_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

#[cfg(unix)]
fn open_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::{slug, write_profile};
    use serde_json::Value;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn slugs_normalize_names_and_fall_back() {
        assert_eq!(slug("  Hello, World! "), "hello-world");
        assert_eq!(slug("A__B / C"), "a-b-c");
        assert_eq!(slug("..."), "agent");
        assert_eq!(slug(&"x".repeat(60)), "x".repeat(48));
    }

    #[test]
    fn profile_filename_collision_uses_key_id_suffix() {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "memora-profile-collision-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("agent.json"), r#"{"key_id":"k_aaaaaaaa"}"#).unwrap();

        write_profile(
            &dir,
            "k_bbbbbbbb",
            "Agent",
            "test-key",
            "http://127.0.0.1/mcp",
        )
        .unwrap();

        let profile: Value =
            serde_json::from_slice(&fs::read(dir.join("agent-bbbbbbbb.json")).unwrap()).unwrap();
        assert_eq!(profile["key_id"], "k_bbbbbbbb");
        fs::remove_dir_all(PathBuf::from(dir)).unwrap();
    }
}
