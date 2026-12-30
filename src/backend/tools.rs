use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::backend::events::BgEvent;
use crate::backend::state::{AppState, JobHandle};
use crate::backend::util::{get_outdir, now_ms, read_index, value_str, write_index};

pub const YT_MUSIC_SONGS_FILTER: &str = "EgWKAQIIAWoKEAoQAxAEEAkQBQ%3D%3D";
pub const YT_MUSIC_SEARCH_LIMIT: u32 = 12;
pub const YT_PLAYLIST_LIMIT: u32 = 200;
const YTDLP_UPDATES_VERSION_URL: &str =
    "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
pub const YTDLP_CHECK_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub fn hidden_command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn hidden_command_str(bin: &str) -> Command {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn clean_error(text: &str) -> String {
    let cleaned = clean_ansi(text);
    for line in cleaned.lines() {
        let t = line.trim();
        if t.starts_with("ERROR:") {
            return t.to_string();
        }
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if let Some(&'[') = chars.peek() {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = hidden_command_str("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = cmd.status();
        return;
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        thread::sleep(Duration::from_millis(250));
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Ejecuta un binario capturando stdout/stderr con timeout.
pub fn run_capture(bin: &Path, args: &[String], timeout_ms: u64) -> Result<String, String> {
    let mut cmd = hidden_command(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("No se pudo ejecutar {}: {}", bin.display(), e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_process_tree(child.id());
                    let _ = child.kill();
                    break None;
                }
                thread::sleep(Duration::from_millis(40));
            }
            Err(_) => break None,
        }
    };
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();

    match status {
        Some(st) if st.success() => Ok(out),
        Some(_) => {
            let msg = clean_error(&err);
            if msg.is_empty() {
                Err("El proceso terminó con error".into())
            } else {
                Err(msg)
            }
        }
        None => Err("Tiempo de espera agotado".into()),
    }
}

pub fn which(name: &str) -> Option<PathBuf> {
    let target = exe_name(name);
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(&target);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub struct Bins {
    pub yt_dlp: Option<PathBuf>,
}

pub fn ensure_binaries(state: &AppState) -> Bins {
    let bundled = |name: &str| state.bundle_dir.join(exe_name(name));
    let cached = state.cached_ytdlp();
    let yt_dlp = if cached.is_file() {
        Some(cached)
    } else if bundled("yt-dlp").is_file() {
        Some(bundled("yt-dlp"))
    } else {
        which("yt-dlp")
    };
    Bins { yt_dlp }
}

pub fn require_bin(bin: &Option<PathBuf>, label: &str) -> Result<PathBuf, String> {
    match bin {
        Some(p) if p.is_file() => Ok(p.clone()),
        _ => Err(format!("{label} no encontrado")),
    }
}

fn push_cookies(args: &mut Vec<String>, state: &AppState) {
    let p = state.cookies_path();
    if p.is_file() {
        args.push("--cookies".into());
        args.push(p.to_string_lossy().to_string());
    }
}

/* ---------- Búsqueda / resolución ---------- */

fn entry_artist(entry: &Value) -> String {
    for key in ["artist", "channel", "uploader", "creator"] {
        if let Some(s) = entry.get(key).and_then(|v| v.as_str()) {
            if !s.trim().is_empty() {
                return s.to_string();
            }
        }
    }
    if let Some(arr) = entry.get("artists").and_then(|v| v.as_array()) {
        let joined: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        if !joined.is_empty() {
            return joined.join(", ");
        }
    }
    String::new()
}

pub fn entries_from_data(data: &Value) -> Vec<Value> {
    if let Some(arr) = data.get("entries").and_then(|v| v.as_array()) {
        if !arr.is_empty() {
            return arr.clone();
        }
    }
    if let Some(arr) = data.as_array() {
        return arr.clone();
    }
    if let Some(arr) = data.get("entries").and_then(|v| v.as_array()) {
        return arr.clone();
    }
    if data.get("id").is_some() {
        return vec![data.clone()];
    }
    Vec::new()
}

pub fn rows_from_entries(entries: &[Value]) -> Vec<Value> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut rows = Vec::new();
    for entry in entries {
        let id = entry
            .get("id")
            .and_then(|v| v.as_str())
            .or_else(|| entry.get("display_id").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        seen.insert(id.clone());
        let title = entry
            .get("title")
            .and_then(|v| v.as_str())
            .or_else(|| entry.get("fulltitle").and_then(|v| v.as_str()))
            .filter(|s| !s.is_empty())
            .unwrap_or("Sin título")
            .to_string();
        let artist = entry_artist(entry);
        let duration = match entry.get("duration") {
            Some(Value::Number(n)) => Value::Number(n.clone()),
            _ => match entry.get("duration_string") {
                Some(Value::String(s)) if !s.is_empty() => Value::String(s.clone()),
                _ => Value::String(String::new()),
            },
        };
        rows.push(json!({
            "id": id,
            "title": title,
            "artist": artist,
            "duration": duration
        }));
    }
    rows
}

pub fn is_youtube_url(text: &str) -> bool {
    let Ok(u) = url::Url::parse(text) else {
        return false;
    };
    let host = u
        .host_str()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_ascii_lowercase();
    matches!(
        host.as_str(),
        "youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtu.be"
            | "youtube-nocookie.com"
    )
}

pub fn search(state: &AppState, query: &str, source: &str) -> Result<Vec<Value>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let is_music = source == "music";
    let bins = ensure_binaries(state);
    let yt = require_bin(&bins.yt_dlp, "yt-dlp")?;

    let mut args: Vec<String> = Vec::new();
    if is_music {
        let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
        args.push(format!(
            "https://music.youtube.com/search?q={encoded}&sp={YT_MUSIC_SONGS_FILTER}"
        ));
        args.push("--playlist-end".into());
        args.push(YT_MUSIC_SEARCH_LIMIT.to_string());
    } else {
        args.push(format!("ytsearch20:{query}"));
        args.push("--flat-playlist".into());
    }
    for a in [
        "--no-warnings",
        "--no-playlist",
        "--ignore-errors",
        "--skip-download",
        "--socket-timeout",
        "25",
        "--no-color",
        "-J",
    ] {
        args.push(a.into());
    }
    push_cookies(&mut args, state);

    let out = run_capture(&yt, &args, 150_000)?;
    let data: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
    if data.is_null() {
        return Ok(Vec::new());
    }
    Ok(rows_from_entries(&entries_from_data(&data)))
}

pub fn resolve(state: &AppState, raw: &str) -> Result<Value, String> {
    let raw = raw.trim();
    if !is_youtube_url(raw) {
        return Err("Solo se admiten enlaces de YouTube o YouTube Music".into());
    }
    let bins = ensure_binaries(state);
    let yt = require_bin(&bins.yt_dlp, "yt-dlp")?;

    let mut args: Vec<String> = vec![
        raw.to_string(),
        "--flat-playlist".into(),
        "--playlist-end".into(),
        YT_PLAYLIST_LIMIT.to_string(),
        "--no-warnings".into(),
        "--ignore-errors".into(),
        "--skip-download".into(),
        "--socket-timeout".into(),
        "25".into(),
        "--no-color".into(),
        "-J".into(),
    ];
    push_cookies(&mut args, state);

    let out = run_capture(&yt, &args, 150_000)?;
    let data: Value = serde_json::from_str(out.trim()).map_err(|_| "No se pudo leer el enlace")?;
    if data.is_null() {
        return Err("No se pudo leer el enlace".into());
    }
    let entries = entries_from_data(&data);
    let rows = rows_from_entries(&entries);
    if rows.is_empty() {
        return Err("El enlace no tiene canciones disponibles".into());
    }
    let entries_len = data
        .get("entries")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let is_playlist =
        data.get("_type").and_then(|v| v.as_str()) == Some("playlist") || entries_len > 1;
    let uploader = {
        let u = value_str(&data, "uploader");
        if u.is_empty() {
            value_str(&data, "channel")
        } else {
            u
        }
    };
    Ok(json!({
        "kind": if is_playlist { "playlist" } else { "video" },
        "title": value_str(&data, "title"),
        "uploader": uploader,
        "rows": rows
    }))
}

/* ---------- Descarga ---------- */

fn cleanup_canceled_files(dir: &Path, id: &str, existing: &HashSet<String>) {
    let tag = format!("[{id}]");
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if existing.contains(&name) || !name.contains(&tag) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let ok_ext = [
            ".mp3", ".m4a", ".webm", ".opus", ".mp4", ".part", ".temp", ".jpg", ".jpeg", ".png",
            ".webp",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext));
        if ok_ext {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn add_to_library(state: &AppState, video_id: &str, meta: &Value, file: &Path) {
    let mut index = read_index(state);
    index.insert(
        video_id.to_string(),
        json!({
            "id": video_id,
            "title": value_str(meta, "title"),
            "artist": value_str(meta, "artist"),
            "duration": meta.get("duration").cloned().unwrap_or(Value::Null),
            "source": value_str(meta, "source"),
            "format": "mp3",
            "addedAt": now_ms(),
            "file": file.to_string_lossy().to_string()
        }),
    );
    write_index(state, &index);
}

fn parse_progress_line(line: &str) -> Option<(f64, String)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with("[download]") {
        return None;
    }
    let pct_idx = trimmed.find("% of")?;
    let before = &trimmed[..pct_idx];
    let num: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let percent: f64 = num.parse().ok()?;
    let mut speed = String::new();
    if let Some(at) = trimmed.find(" at ") {
        let rest = &trimmed[at + 4..];
        if let Some(tok) = rest.split_whitespace().next() {
            if tok.ends_with("/s") {
                speed = tok.to_string();
            }
        }
    }
    Some((percent, speed))
}

pub struct DownloadRequest {
    pub id: String,
    pub outdir: String,
    pub quality: String,
    pub to_library: bool,
    pub meta: Value,
}

fn find_audio_in_dir(dir: &Path, id: &str) -> Option<PathBuf> {
    let tag = format!("[{id}]");
    let rd = fs::read_dir(dir).ok()?;
    let exts = [
        ".m4a", ".webm", ".opus", ".mp3", ".mp4", ".wav", ".ogg", ".flac", ".aac",
    ];
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if name.contains(&tag) && exts.iter().any(|e| lower.ends_with(e)) {
            return Some(entry.path());
        }
    }
    None
}

fn send_job(tx: &Sender<BgEvent>, ev: Value) {
    let _ = tx.send(BgEvent::Job(ev));
}

pub fn start_download(state: Arc<AppState>, tx: Sender<BgEvent>, req: DownloadRequest) -> Value {
    let id = req.id.clone();
    {
        let jobs = state.jobs.lock().unwrap();
        if jobs.contains_key(&id) {
            return json!({ "status": "busy" });
        }
    }

    let outdir: PathBuf = if req.to_library {
        state.library_dir.clone()
    } else if !req.outdir.trim().is_empty() {
        PathBuf::from(req.outdir.trim())
    } else {
        PathBuf::from(get_outdir(&state))
    };
    let _ = fs::create_dir_all(&outdir);

    let bins = ensure_binaries(&state);
    let yt = match require_bin(&bins.yt_dlp, "yt-dlp") {
        Ok(p) => p,
        Err(e) => {
            send_job(&tx, json!({ "id": id, "type": "error", "message": e }));
            return json!({ "status": "error", "message": e });
        }
    };

    let existing: HashSet<String> = fs::read_dir(&outdir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();

    let mut args: Vec<String> = vec![
        format!("https://www.youtube.com/watch?v={id}"),
        "-f".into(),
        "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio/best".into(),
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--no-mtime".into(),
        "--newline".into(),
        "--no-color".into(),
        "--no-part".into(),
        "--progress".into(),
        "-o".into(),
        outdir
            .join("%(title)s [%(id)s].%(ext)s")
            .to_string_lossy()
            .to_string(),
    ];
    push_cookies(&mut args, &state);

    let mut cmd = hidden_command(&yt);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let message = format!("No se pudo iniciar yt-dlp: {e}");
            send_job(&tx, json!({ "id": id, "type": "error", "message": message }));
            return json!({ "status": "error", "message": message });
        }
    };
    let pid = child.id();
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = state.jobs.lock().unwrap();
        jobs.insert(
            id.clone(),
            JobHandle {
                pid,
                cancelled: cancelled.clone(),
            },
        );
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let file_found: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let error_found: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let tx_out = tx.clone();
    let id_out = id.clone();
    let cancelled_out = cancelled.clone();
    let file_c = file_found.clone();
    let error_out = error_found.clone();
    let stdout_thread = thread::spawn(move || {
        let Some(out) = stdout else { return };
        let reader = BufReader::new(out);
        for line in reader.lines().map_while(Result::ok) {
            if cancelled_out.load(Ordering::SeqCst) {
                continue;
            }
            let line = line.trim().to_string();
            if let Some((percent, speed)) = parse_progress_line(&line) {
                send_job(
                    &tx_out,
                    json!({ "id": id_out, "type": "progress", "percent": percent, "speed": speed }),
                );
                continue;
            }
            if let Some(rest) = line.strip_prefix("[download] Destination:") {
                let mut f = file_c.lock().unwrap();
                if f.is_none() {
                    *f = Some(rest.trim().to_string());
                }
                continue;
            }
            if line.starts_with("ERROR:") {
                *error_out.lock().unwrap() = Some(clean_error(&line));
            }
        }
    });

    let tx_err = tx.clone();
    let id_err = id.clone();
    let cancelled_err = cancelled.clone();
    let error_err = error_found.clone();
    let stderr_thread = thread::spawn(move || {
        let Some(err) = stderr else { return };
        let reader = BufReader::new(err);
        for line in reader.lines().map_while(Result::ok) {
            let t = line.trim();
            if t.starts_with("ERROR:") {
                *error_err.lock().unwrap() = Some(clean_error(t));
            } else if t.starts_with("WARNING:") && !cancelled_err.load(Ordering::SeqCst) {
                send_job(
                    &tx_err,
                    json!({ "id": id_err, "type": "warning", "message": clean_error(t) }),
                );
            }
        }
    });

    let _ = child.wait();
    let _ = stdout_thread.join();
    let _ = stderr_thread.join();
    state.jobs.lock().unwrap().remove(&id);

    if cancelled.load(Ordering::SeqCst) {
        cleanup_canceled_files(&outdir, &id, &existing);
        send_job(&tx, json!({ "id": id, "type": "cancelled" }));
        return json!({ "status": "cancelled" });
    }

    if let Some(message) = error_found.lock().unwrap().clone() {
        send_job(&tx, json!({ "id": id, "type": "error", "message": message }));
        return json!({ "status": "error", "message": message });
    }

    let source_path: Option<PathBuf> = file_found
        .lock()
        .unwrap()
        .clone()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| find_audio_in_dir(&outdir, &id));
    let Some(source_path) = source_path else {
        let message = "No se descargó el audio".to_string();
        send_job(&tx, json!({ "id": id, "type": "error", "message": message }));
        return json!({ "status": "error", "message": message });
    };

    send_job(&tx, json!({ "id": id, "type": "extracting" }));

    let final_path = source_path.with_extension("mp3");
    let temp_path = outdir.join(format!(".{id}.conv.mp3"));
    let meta_title = value_str(&req.meta, "title");
    let meta_artist = value_str(&req.meta, "artist");

    let convert_result: Result<(), String> = (|| {
        let decoded = crate::backend::media::decode_audio(&source_path)?;
        crate::backend::media::encode_mp3(&decoded, &req.quality, &temp_path, &cancelled)?;
        let cover = crate::backend::media::fetch_cover(&id, &state.data_dir);
        crate::backend::media::embed_tags(&temp_path, &meta_title, &meta_artist, cover.as_deref())?;
        Ok(())
    })();

    if let Err(err) = convert_result {
        let _ = fs::remove_file(&temp_path);
        let source_name = source_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !existing.contains(&source_name) && source_path != final_path {
            let _ = fs::remove_file(&source_path);
        }
        if err == "__cancelled__" || cancelled.load(Ordering::SeqCst) {
            send_job(&tx, json!({ "id": id, "type": "cancelled" }));
            return json!({ "status": "cancelled" });
        }
        let message = format!("No se pudo convertir a MP3: {err}");
        send_job(&tx, json!({ "id": id, "type": "error", "message": message }));
        return json!({ "status": "error", "message": message });
    }

    let source_name = source_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let source_is_existing = existing.contains(&source_name);
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    if let Err(e) = fs::rename(&temp_path, &final_path) {
        let _ = fs::remove_file(&temp_path);
        if !source_is_existing && source_path != final_path {
            let _ = fs::remove_file(&source_path);
        }
        let message = format!("No se pudo guardar el MP3 final: {e}");
        send_job(&tx, json!({ "id": id, "type": "error", "message": message }));
        return json!({ "status": "error", "message": message });
    }
    if source_path != final_path && !source_is_existing {
        let _ = fs::remove_file(&source_path);
    }

    add_to_library(&state, &id, &req.meta, &final_path);
    let file_str = final_path.to_string_lossy().to_string();
    send_job(&tx, json!({ "id": id, "type": "done", "file": file_str }));
    json!({ "status": "done", "file": file_str })
}

pub fn cancel_download(state: &AppState, id: &str) -> bool {
    let target = {
        let jobs = state.jobs.lock().unwrap();
        jobs.get(id).map(|j| (j.pid, j.cancelled.clone()))
    };
    let Some((pid, cancelled)) = target else {
        return false;
    };
    cancelled.store(true, Ordering::SeqCst);
    kill_process_tree(pid);
    true
}

/* ---------- yt-dlp: versión / auto-actualización ---------- */

pub fn ytdlp_update_url() -> &'static str {
    if cfg!(windows) {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else if cfg!(target_arch = "aarch64") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"
    }
}

pub fn read_ytdlp_version(bin: &Path) -> Option<String> {
    if !bin.is_file() {
        return None;
    }
    run_capture(bin, &["--version".to_string()], 20_000)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn download_file_curl(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = PathBuf::from(format!("{}.part", dest.display()));
    let args = vec![
        "-fL".to_string(),
        "--retry".into(),
        "3".into(),
        "--retry-delay".into(),
        "1".into(),
        "--connect-timeout".into(),
        "15".into(),
        "-o".into(),
        tmp.to_string_lossy().to_string(),
        url.to_string(),
    ];
    let res = run_capture(&PathBuf::from("curl"), &args, 120_000);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if fs::rename(&tmp, dest).is_err() {
        let _ = fs::remove_file(dest);
        if let Err(e) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("No se pudo reemplazar {}: {e}", dest.display()));
        }
    }
    Ok(())
}

pub fn maybe_update_ytdlp(state: &AppState) -> Value {
    let _guard = state.ytdlp_lock.lock().unwrap();
    let bins = ensure_binaries(state);
    let active = bins.yt_dlp.clone();
    let found = active.as_ref().map(|p| p.is_file()).unwrap_or(false);
    let Some(active_bin) = active.filter(|_| found) else {
        return json!({ "updated": false, "version": Value::Null, "error": "yt-dlp no está instalado" });
    };

    let current = read_ytdlp_version(&active_bin);
    let curl_bin = PathBuf::from("curl");
    let version_args = vec![
        "-fsSL".to_string(),
        "--connect-timeout".into(),
        "10".into(),
        "--max-time".into(),
        "25".into(),
        YTDLP_UPDATES_VERSION_URL.to_string(),
    ];
    let raw = match run_capture(&curl_bin, &version_args, 35_000) {
        Ok(s) => s,
        Err(e) => {
            return json!({ "updated": false, "version": current, "error": format!("No se pudo consultar la última versión: {e}") });
        }
    };
    let remote = serde_json::from_str::<Value>(raw.trim())
        .ok()
        .and_then(|v| v.get("tag_name").and_then(|t| t.as_str()).map(|s| s.to_string()))
        .map(|s| s.trim_start_matches(['v', 'V']).trim().to_string())
        .unwrap_or_default();
    if remote.is_empty() {
        return json!({ "updated": false, "version": current, "error": "No se pudo consultar la última versión" });
    }
    let _ = fs::create_dir_all(state.data_dir.join("bin"));
    let _ = fs::write(state.ytdlp_check_marker(), now_ms().to_string());

    if current.as_deref() == Some(remote.as_str()) {
        let _ = fs::write(state.ytdlp_marker(), &remote);
        return json!({ "updated": false, "version": current, "latest": remote });
    }

    let target = state.cached_ytdlp();
    match download_file_curl(ytdlp_update_url(), &target) {
        Ok(()) => {
            let _ = fs::write(state.ytdlp_marker(), &remote);
            json!({ "updated": true, "version": remote, "latest": remote })
        }
        Err(e) => json!({ "updated": false, "version": current, "error": e }),
    }
}

pub fn current_ytdlp_version(state: &AppState) -> String {
    let bins = ensure_binaries(state);
    bins.yt_dlp
        .and_then(|p| read_ytdlp_version(&p))
        .unwrap_or_default()
}

#[allow(dead_code)]
pub fn write_debug_log(state: &AppState, line: &str) {
    let file = state.data_dir.join("native-dbg.log");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{} {}", now_ms(), line);
    }
}
