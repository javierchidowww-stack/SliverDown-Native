use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use crate::state::AppState;
use crate::util::{get_outdir, now_ms, read_index, read_playlists, write_index, write_playlists};

/// Devuelve (titulo, id) si el nombre tiene la forma "Titulo [id].mp3".
pub fn parse_mp3_name(name: &str) -> Option<(String, String)> {
    let stem = name.strip_suffix(".mp3")?;
    let suffix_start = stem.rfind(" [")?;
    let title = &stem[..suffix_start];
    let bracket = &stem[suffix_start + 2..];
    let id = bracket.strip_suffix(']')?;
    if title.is_empty() || id.len() < 4 {
        return None;
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some((title.to_string(), id.to_string()))
}

fn mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn library_list(state: &AppState) -> Value {
    let dir = state.library_dir.clone();
    let _ = fs::create_dir_all(&dir);
    let index = read_index(state);

    let mut scan_dirs: Vec<PathBuf> = vec![dir.clone()];
    let ext = get_outdir(state);
    let ext_path = PathBuf::from(&ext);
    if !ext.trim().is_empty() && ext_path != dir && ext_path.is_dir() {
        scan_dirs.push(ext_path);
    }

    let mut files: Vec<(PathBuf, String, u64, u64, String)> = Vec::new();
    for scan in &scan_dirs {
        let Ok(rd) = fs::read_dir(scan) else { continue };
        let scan_str = scan.to_string_lossy().to_string();
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.to_ascii_lowercase().ends_with(".mp3") {
                continue;
            }
            let abs = entry.path();
            let Ok(meta) = fs::metadata(&abs) else { continue };
            files.push((abs, name, mtime_ms(&meta), meta.len(), scan_str.clone()));
        }
    }
    files.sort_by(|a, b| b.2.cmp(&a.2));

    let mut seen: HashSet<String> = HashSet::new();
    let mut items: Vec<Value> = Vec::new();
    for (abs, name, mtime, size, scan_str) in files {
        let (parsed_title, id) = match parse_mp3_name(&name) {
            Some((t, i)) => (t, i),
            None => (
                name[..name.len().saturating_sub(4)].to_string(),
                format!("file-{scan_str}-{name}"),
            ),
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let empty = Map::new();
        let meta = index.get(&id).and_then(|v| v.as_object()).unwrap_or(&empty);

        let title = meta
            .get("title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or(parsed_title);
        let artist = meta
            .get("artist")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let duration = meta
            .get("duration")
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            .cloned()
            .unwrap_or(Value::Null);
        let source = meta
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let added_at = meta.get("addedAt").and_then(|v| v.as_u64()).unwrap_or(mtime);
        items.push(json!({
            "id": id,
            "title": title,
            "artist": artist,
            "duration": duration,
            "source": source,
            "file": abs.to_string_lossy().to_string(),
            "size": size,
            "addedAt": added_at,
            "favorite": meta.get("favorite").and_then(|v| v.as_bool()).unwrap_or(false),
            "playCount": meta.get("playCount").and_then(|v| v.as_u64()).unwrap_or(0),
            "lastPlayed": meta.get("lastPlayed").cloned().unwrap_or(Value::Null)
        }));
    }

    json!({
        "dir": dir.to_string_lossy().to_string(),
        "items": items
    })
}

pub fn library_remove(state: &AppState, id: &str) -> bool {
    let listed = library_list(state);
    if let Some(items) = listed.get("items").and_then(|v| v.as_array()) {
        if let Some(item) = items
            .iter()
            .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id))
        {
            if let Some(file) = item.get("file").and_then(|v| v.as_str()) {
                let _ = fs::remove_file(file);
            }
        }
    }
    let mut index = read_index(state);
    if index.remove(id).is_some() {
        write_index(state, &index);
    }
    let mut lists = read_playlists(state);
    let mut changed = false;
    for list in lists.iter_mut() {
        if let Some(tracks) = list.get_mut("tracks").and_then(|v| v.as_array_mut()) {
            let before = tracks.len();
            tracks.retain(|t| t.get("id").and_then(|v| v.as_str()) != Some(id));
            if tracks.len() != before {
                changed = true;
            }
        }
    }
    if changed {
        write_playlists(state, &lists);
    }
    true
}

pub fn library_set_favorite(state: &AppState, id: &str, favorite: bool) -> bool {
    if id.is_empty() {
        return false;
    }
    let mut index = read_index(state);
    let mut entry = index
        .remove(id)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    entry.insert("id".into(), Value::String(id.to_string()));
    entry
        .entry("format".to_string())
        .or_insert_with(|| Value::String("mp3".into()));
    entry.insert("favorite".into(), Value::Bool(favorite));
    index.insert(id.to_string(), Value::Object(entry));
    write_index(state, &index);
    true
}

pub fn library_mark_played(state: &AppState, id: &str) -> Value {
    if id.is_empty() {
        return Value::Null;
    }
    let mut index = read_index(state);
    let mut entry = index
        .remove(id)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    entry.insert("id".into(), Value::String(id.to_string()));
    entry
        .entry("format".to_string())
        .or_insert_with(|| Value::String("mp3".into()));
    let count = entry.get("playCount").and_then(|v| v.as_u64()).unwrap_or(0) + 1;
    let now = now_ms();
    entry.insert("playCount".into(), json!(count));
    entry.insert("lastPlayed".into(), json!(now));
    index.insert(id.to_string(), Value::Object(entry));
    write_index(state, &index);
    json!({ "playCount": count, "lastPlayed": now })
}

/// Importa una lista de archivos MP3 a la biblioteca (copiándolos si hace falta).
pub fn import_files(state: &AppState, files: &[PathBuf]) -> Value {
    let dir = state.library_dir.clone();
    let _ = fs::create_dir_all(&dir);
    let mut index = read_index(state);
    let mut imported = 0u32;
    let mut skipped = 0u32;

    for src in files {
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !name.to_ascii_lowercase().ends_with(".mp3") {
            skipped += 1;
            continue;
        }
        let dest = dir.join(&name);
        if dest.exists() {
            let same = fs::canonicalize(&dest).ok() == fs::canonicalize(src).ok();
            if !same {
                skipped += 1;
                continue;
            }
        } else if fs::copy(src, &dest).is_err() {
            skipped += 1;
            continue;
        }
        let (tag_title, tag_artist, tag_dur) = crate::media::read_tags(&dest);
        let (parsed_title, id) = match parse_mp3_name(&name) {
            Some((t, i)) => (t, i),
            None => (
                name[..name.len().saturating_sub(4)].to_string(),
                format!("file-{}-{name}", dir.to_string_lossy()),
            ),
        };
        let mut entry = index
            .remove(&id)
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let existing_title = entry
            .get("title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let title = existing_title
            .or_else(|| Some(tag_title).filter(|s| !s.is_empty()))
            .unwrap_or(parsed_title);
        let existing_artist = entry
            .get("artist")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let artist = existing_artist
            .or_else(|| Some(tag_artist).filter(|s| !s.is_empty()))
            .unwrap_or_default();
        let duration = match entry.get("duration") {
            Some(v) if !v.is_null() && v.as_str() != Some("") => v.clone(),
            _ => match tag_dur {
                Some(d) => json!(d),
                None => Value::Null,
            },
        };
        let existing_source = entry
            .get("source")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("import")
            .to_string();
        let added_at = entry
            .get("addedAt")
            .and_then(|v| v.as_u64())
            .unwrap_or_else(now_ms);
        entry.insert("id".into(), Value::String(id.clone()));
        entry.insert("title".into(), Value::String(title));
        entry.insert("artist".into(), Value::String(artist));
        entry.insert("duration".into(), duration);
        entry.insert("source".into(), Value::String(existing_source));
        entry.insert("format".into(), Value::String("mp3".into()));
        entry.insert("addedAt".into(), json!(added_at));
        entry.insert(
            "file".into(),
            Value::String(dest.to_string_lossy().to_string()),
        );
        index.insert(id, Value::Object(entry));
        imported += 1;
    }

    if imported > 0 {
        write_index(state, &index);
    }
    json!({ "status": "ok", "imported": imported, "skipped": skipped })
}
