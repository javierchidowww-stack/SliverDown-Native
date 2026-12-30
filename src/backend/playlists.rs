use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::library::library_list;
use crate::state::AppState;
use crate::util::{new_list_id, now_ms, read_playlists, value_str, write_playlists};

fn find_list_mut<'a>(lists: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    lists
        .iter_mut()
        .find(|l| l.get("id").and_then(|v| v.as_str()) == Some(id))
}

pub fn playlists_list(state: &AppState) -> Vec<Value> {
    read_playlists(state)
}

pub fn playlist_create(state: &AppState, name: &str) -> Value {
    let name = name.trim();
    let name = if name.is_empty() { "Lista nueva" } else { name };
    let mut lists = read_playlists(state);
    let list = json!({
        "id": new_list_id(),
        "name": name,
        "createdAt": now_ms(),
        "tracks": []
    });
    lists.push(list.clone());
    write_playlists(state, &lists);
    list
}

pub fn playlist_rename(state: &AppState, id: &str, name: &str) -> Vec<Value> {
    let mut lists = read_playlists(state);
    if let Some(list) = find_list_mut(&mut lists, id) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            if let Some(obj) = list.as_object_mut() {
                obj.insert("name".into(), Value::String(trimmed.to_string()));
            }
        }
    }
    write_playlists(state, &lists);
    read_playlists(state)
}

pub fn playlist_delete(state: &AppState, id: &str) -> Vec<Value> {
    let mut lists = read_playlists(state);
    lists.retain(|l| l.get("id").and_then(|v| v.as_str()) != Some(id));
    write_playlists(state, &lists);
    lists
}

pub fn playlist_add(state: &AppState, playlist_id: &str, item: &Value) -> Vec<Value> {
    let item_id = value_str(item, "id");
    if !item_id.is_empty() {
        let mut lists = read_playlists(state);
        if let Some(list) = find_list_mut(&mut lists, playlist_id) {
            let exists = list
                .get("tracks")
                .and_then(|t| t.as_array())
                .map(|tracks| {
                    tracks
                        .iter()
                        .any(|t| t.get("id").and_then(|v| v.as_str()) == Some(item_id.as_str()))
                })
                .unwrap_or(false);
            if !exists {
                let title = {
                    let t = value_str(item, "title");
                    if t.is_empty() {
                        "Sin título".to_string()
                    } else {
                        t
                    }
                };
                if let Some(tracks) = list.get_mut("tracks").and_then(|t| t.as_array_mut()) {
                    tracks.push(json!({
                        "id": item_id,
                        "title": title,
                        "artist": value_str(item, "artist"),
                        "addedAt": now_ms()
                    }));
                    write_playlists(state, &lists);
                }
            }
        }
    }
    read_playlists(state)
}

pub fn playlist_remove_track(state: &AppState, playlist_id: &str, track_id: &str) -> Vec<Value> {
    let mut lists = read_playlists(state);
    if let Some(list) = find_list_mut(&mut lists, playlist_id) {
        if let Some(tracks) = list.get_mut("tracks").and_then(|t| t.as_array_mut()) {
            tracks.retain(|t| t.get("id").and_then(|v| v.as_str()) != Some(track_id));
            write_playlists(state, &lists);
        }
    }
    read_playlists(state)
}

pub fn playlist_set_tracks(state: &AppState, playlist_id: &str, tracks: Value) -> Vec<Value> {
    if !tracks.is_array() {
        return read_playlists(state);
    }
    let mut lists = read_playlists(state);
    if let Some(list) = find_list_mut(&mut lists, playlist_id) {
        if let Some(obj) = list.as_object_mut() {
            obj.insert("tracks".into(), tracks);
            write_playlists(state, &lists);
        }
    }
    read_playlists(state)
}

fn normalize_path_key(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

fn basename_of(p: &str) -> String {
    let norm = p.replace('\\', "/");
    norm.rsplit('/').next().unwrap_or("").to_lowercase()
}

/// Exporta una playlist a un archivo .m3u (el diálogo lo maneja la UI).
pub fn export_m3u(state: &AppState, id: &str, dest: &Path) -> Value {
    let lists = read_playlists(state);
    let Some(list) = lists
        .iter()
        .find(|l| l.get("id").and_then(|v| v.as_str()) == Some(id))
    else {
        return json!({ "status": "error", "message": "Playlist no encontrada" });
    };
    let list_name = value_str(list, "name");

    let listed = library_list(state);
    let mut by_id: HashMap<String, Value> = HashMap::new();
    if let Some(items) = listed.get("items").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(item_id) = item.get("id").and_then(|v| v.as_str()) {
                by_id.insert(item_id.to_string(), item.clone());
            }
        }
    }

    let mut lines: Vec<String> = vec!["#EXTM3U".into(), format!("#PLAYLIST:{list_name}")];
    let mut exported = 0u32;
    let mut omitted = 0u32;
    if let Some(tracks) = list.get("tracks").and_then(|v| v.as_array()) {
        for track in tracks {
            let track_id = value_str(track, "id");
            let Some(item) = by_id.get(&track_id) else {
                omitted += 1;
                continue;
            };
            let file = value_str(item, "file");
            if file.is_empty() || !Path::new(&file).is_file() {
                omitted += 1;
                continue;
            }
            let dur = match item.get("duration").and_then(|v| v.as_f64()) {
                Some(d) => d.round() as i64,
                None => match item
                    .get("duration")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    Some(d) => d.round() as i64,
                    None => -1,
                },
            };
            let artist = value_str(item, "artist").trim().to_string();
            let mut title = value_str(item, "title");
            if title.is_empty() {
                title = value_str(track, "title");
            }
            let label = if artist.is_empty() {
                title
            } else {
                format!("{artist} - {title}")
            };
            lines.push(format!("#EXTINF:{dur},{label}"));
            lines.push(file);
            exported += 1;
        }
    }
    if let Err(e) = fs::write(dest, lines.join("\n") + "\n") {
        return json!({ "status": "error", "message": e.to_string() });
    }
    json!({
        "status": "ok",
        "exported": exported,
        "omitted": omitted,
        "path": dest.to_string_lossy().to_string()
    })
}

/// Importa un archivo .m3u creando una playlist nueva.
pub fn import_m3u(state: &AppState, file: &Path) -> Value {
    let Ok(text) = fs::read_to_string(file) else {
        return json!({ "status": "error", "message": "No se pudo leer el archivo" });
    };

    let listed = library_list(state);
    let items = listed
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut by_path: HashMap<String, Value> = HashMap::new();
    let mut by_id: HashMap<String, Value> = HashMap::new();
    let mut by_title: HashMap<String, Value> = HashMap::new();
    for item in &items {
        let id = value_str(item, "id");
        by_id.insert(id, item.clone());
        let file_path = value_str(item, "file");
        if !file_path.is_empty() {
            by_path.insert(normalize_path_key(&file_path), item.clone());
            by_path.insert(basename_of(&file_path), item.clone());
        }
        let title = value_str(item, "title").trim().to_lowercase();
        if !title.is_empty() {
            by_title.insert(title, item.clone());
        }
        let artist = value_str(item, "artist");
        let label = format!("{} - {}", artist, value_str(item, "title"))
            .trim()
            .to_lowercase();
        if !label.is_empty() {
            by_title.insert(label, item.clone());
        }
    }

    let base_name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Lista importada".into());
    let mut playlist_name = base_name
        .strip_suffix(".m3u8")
        .or_else(|| base_name.strip_suffix(".m3u"))
        .unwrap_or(&base_name)
        .to_string();

    let lines: Vec<&str> = text.lines().collect();
    let mut tracks: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut skipped = 0u32;

    for (i, raw_line) in lines.iter().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#PLAYLIST:") {
            let r = rest.trim();
            if !r.is_empty() {
                playlist_name = r.to_string();
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let mut item = by_path
            .get(&normalize_path_key(line))
            .or_else(|| by_path.get(&basename_of(line)))
            .cloned();
        if item.is_none() {
            if let Some(bracket) = line.rfind('[') {
                let rest = &line[bracket + 1..];
                if let Some(close) = rest.find(']') {
                    let candidate = &rest[..close];
                    if candidate.len() >= 6 {
                        item = by_id.get(candidate).cloned();
                    }
                }
            }
        }
        if item.is_none() {
            let mut prev_ext = "";
            for j in (0..i).rev() {
                let l = lines[j].trim();
                if l.is_empty() {
                    continue;
                }
                if l.starts_with("#EXTINF") {
                    prev_ext = l;
                    break;
                }
                if !l.starts_with('#') {
                    break;
                }
            }
            if let Some(comma) = prev_ext.find(',') {
                let label = prev_ext[comma + 1..].trim().to_lowercase();
                item = by_title.get(&label).cloned().or_else(|| {
                    let rest = label
                        .split_once(" - ")
                        .map(|(_, r)| r.to_string())
                        .unwrap_or_default();
                    if rest.is_empty() {
                        None
                    } else {
                        by_title.get(&rest).cloned()
                    }
                });
            }
        }
        let Some(item) = item else {
            skipped += 1;
            continue;
        };
        let item_id = value_str(&item, "id");
        if !seen.insert(item_id.clone()) {
            continue;
        }
        tracks.push(json!({
            "id": item_id,
            "title": value_str(&item, "title"),
            "artist": value_str(&item, "artist"),
            "addedAt": now_ms()
        }));
    }

    if tracks.is_empty() {
        return json!({
            "status": "empty",
            "skipped": skipped,
            "message": "No se encontraron canciones de la lista en tu biblioteca"
        });
    }

    let mut lists = read_playlists(state);
    let list = json!({
        "id": new_list_id(),
        "name": if playlist_name.is_empty() { "Lista importada".to_string() } else { playlist_name },
        "createdAt": now_ms(),
        "tracks": tracks
    });
    lists.push(list.clone());
    write_playlists(state, &lists);
    json!({
        "status": "ok",
        "playlist": list,
        "added": tracks.len(),
        "skipped": skipped
    })
}
