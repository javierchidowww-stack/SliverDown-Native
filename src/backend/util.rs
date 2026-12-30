use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::state::AppState;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn read_json(path: &Path) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| {
            let clean = s.trim_start_matches('\u{feff}');
            serde_json::from_str::<Value>(clean).ok()
        })
        .unwrap_or(Value::Null)
}

pub fn atomic_write(path: &Path, data: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = Path::new(&format!("{}.tmp", path.display())).to_path_buf();
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data.as_bytes())?;
        f.sync_all().ok();
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)?;
    }
    Ok(())
}

pub fn write_json(path: &Path, value: &Value) {
    let s = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into());
    let _ = atomic_write(path, &s);
}

pub fn get_config(state: &AppState) -> Map<String, Value> {
    match read_json(&state.config_path()) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn save_config(state: &AppState, config: &Map<String, Value>) {
    write_json(&state.config_path(), &Value::Object(config.clone()));
}

pub fn get_outdir(state: &AppState) -> String {
    let config = get_config(state);
    config
        .get("outdir")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state.library_dir.to_string_lossy().to_string())
}

pub fn set_outdir(state: &AppState, dir: &str) {
    let mut config = get_config(state);
    config.insert("outdir".into(), Value::String(dir.to_string()));
    save_config(state, &config);
}

pub fn read_index(state: &AppState) -> Map<String, Value> {
    match read_json(&state.index_path()) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn write_index(state: &AppState, index: &Map<String, Value>) {
    write_json(&state.index_path(), &Value::Object(index.clone()));
}

pub fn read_playlists(state: &AppState) -> Vec<Value> {
    match read_json(&state.playlists_path()) {
        Value::Array(a) => a,
        _ => Vec::new(),
    }
}

pub fn write_playlists(state: &AppState, lists: &[Value]) {
    write_json(&state.playlists_path(), &Value::Array(lists.to_vec()));
}

pub fn new_list_id() -> String {
    let t = now_ms();
    let mut n = t;
    let mut s = String::new();
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    while n > 0 {
        s.insert(0, DIGITS[(n % 36) as usize] as char);
        n /= 36;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let a = DIGITS[((t / 7 + nanos as u64) % 36) as usize] as char;
    let b = DIGITS[((t / 13 + (nanos / 31) as u64) % 36) as usize] as char;
    let c = DIGITS[((t / 29 + (nanos / 97) as u64) % 36) as usize] as char;
    format!("{s}{a}{b}{c}")
}

pub fn value_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
