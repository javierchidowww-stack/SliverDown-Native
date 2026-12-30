use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Label, Layout, Margin,
    Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use serde_json::{json, Value};

use crate::audio::AudioEngine;
use crate::backend::events::BgEvent;
use crate::backend::state::AppState;
use crate::{library, lyrics, media, playlists, tools, util};

/* ===================== Tipos y paleta ===================== */

#[derive(Clone, Copy, PartialEq)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Pal {
    bg: Color32,
    sidebar: Color32,
    panel: Color32,
    panel2: Color32,
    panel3: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent2: Color32,
    accent_soft: Color32,
    danger: Color32,
    warn: Color32,
    on_accent: Color32,
}

fn c(hex: u32) -> Color32 {
    Color32::from_rgb(((hex >> 16) & 255) as u8, ((hex >> 8) & 255) as u8, (hex & 255) as u8)
}

fn palette(theme: Theme) -> Pal {
    match theme {
        Theme::Dark => Pal {
            bg: c(0x0a0c11),
            sidebar: c(0x0e1118),
            panel: c(0x131824),
            panel2: c(0x1a2130),
            panel3: c(0x232c3e),
            border: c(0x1f2837),
            border_strong: c(0x2a3549),
            text: c(0xeef1f6),
            muted: c(0x93a0b4),
            accent: c(0x1db954),
            accent2: c(0x1ed760),
            accent_soft: Color32::from_rgba_unmultiplied(29, 185, 84, 36),
            danger: c(0xff5a5f),
            warn: c(0xf5a623),
            on_accent: c(0x04170c),
        },
        Theme::Light => Pal {
            bg: c(0xf4f6fb),
            sidebar: c(0xffffff),
            panel: c(0xffffff),
            panel2: c(0xeef1f7),
            panel3: c(0xe2e7f0),
            border: c(0xdde3ee),
            border_strong: c(0xcbd5e5),
            text: c(0x172033),
            muted: c(0x5b6b82),
            accent: c(0x16a34a),
            accent2: c(0x16a34a),
            accent_soft: Color32::from_rgba_unmultiplied(22, 163, 74, 30),
            danger: c(0xdc2626),
            warn: c(0xd97706),
            on_accent: Color32::WHITE,
        },
    }
}

fn apply_style(ctx: &egui::Context, theme: Theme, pal: &Pal) {
    let mut visuals = if theme == Theme::Dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.panel2;
    visuals.extreme_bg_color = pal.bg;
    visuals.faint_bg_color = pal.panel2;
    visuals.override_text_color = Some(pal.text);
    visuals.widgets.noninteractive.bg_fill = pal.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.widgets.inactive.bg_fill = pal.panel3;
    visuals.widgets.inactive.weak_bg_fill = pal.panel2;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.widgets.hovered.bg_fill = pal.panel3;
    visuals.widgets.hovered.weak_bg_fill = pal.panel3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.widgets.active.bg_fill = pal.accent;
    visuals.widgets.active.weak_bg_fill = pal.accent;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.on_accent);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        pal.accent.r(),
        pal.accent.g(),
        pal.accent.b(),
        100,
    );
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}

#[derive(Clone, PartialEq)]
enum View {
    Search,
    Library,
    Playlists,
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Youtube,
    Music,
}

#[derive(Clone)]
struct Row {
    id: String,
    title: String,
    artist: String,
    duration: Option<f64>,
}

fn value_duration(v: &Value) -> Option<f64> {
    match v.get("duration") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn rows_from_values(values: &[Value]) -> Vec<Row> {
    values
        .iter()
        .filter_map(|v| {
            let id = v.get("id").and_then(|x| x.as_str())?.to_string();
            Some(Row {
                id,
                title: v
                    .get("title")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Sin título")
                    .to_string(),
                artist: v
                    .get("artist")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                duration: value_duration(v),
            })
        })
        .collect()
}

#[derive(Clone)]
struct Track {
    id: String,
    title: String,
    artist: String,
    file: PathBuf,
    duration: Option<f64>,
    favorite: bool,
    play_count: u64,
    size: u64,
    added_at: u64,
}

fn tracks_from_library(list: &Value) -> Vec<Track> {
    let mut out = Vec::new();
    if let Some(items) = list.get("items").and_then(|v| v.as_array()) {
        for it in items {
            let Some(id) = it.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(file) = it.get("file").and_then(|v| v.as_str()) else {
                continue;
            };
            out.push(Track {
                id: id.to_string(),
                title: it
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Sin título")
                    .to_string(),
                artist: it
                    .get("artist")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                file: PathBuf::from(file),
                duration: value_duration(it),
                favorite: it.get("favorite").and_then(|v| v.as_bool()).unwrap_or(false),
                play_count: it.get("playCount").and_then(|v| v.as_u64()).unwrap_or(0),
                size: it.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                added_at: it.get("addedAt").and_then(|v| v.as_u64()).unwrap_or(0),
            });
        }
    }
    out
}

#[derive(Clone)]
struct PlayTrack {
    id: String,
    title: String,
    artist: String,
}

#[derive(Clone)]
struct Playlist {
    id: String,
    name: String,
    tracks: Vec<PlayTrack>,
}

fn playlists_from_values(values: &[Value]) -> Vec<Playlist> {
    let mut out = Vec::new();
    for v in values {
        let Some(id) = v.get("id").and_then(|x| x.as_str()) else {
            continue;
        };
        let tracks = v
            .get("tracks")
            .and_then(|t| t.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        Some(PlayTrack {
                            id: t.get("id")?.as_str()?.to_string(),
                            title: t
                                .get("title")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Sin título")
                                .to_string(),
                            artist: t
                                .get("artist")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Playlist {
            id: id.to_string(),
            name: v
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("Playlist")
                .to_string(),
            tracks,
        });
    }
    out
}

#[derive(Clone)]
pub struct DownloadTask {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration: Option<f64>,
    pub quality: String,
    pub outdir: String,
    pub to_library: bool,
    pub source: String,
}

#[derive(Clone)]
struct PlayItem {
    id: String,
    title: String,
    artist: String,
    file: PathBuf,
    duration: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum JobStatus {
    Queued,
    Downloading,
    Converting,
    Done,
    Error,
    Cancelled,
}

impl JobStatus {
    fn active(self) -> bool {
        matches!(
            self,
            JobStatus::Queued | JobStatus::Downloading | JobStatus::Converting
        )
    }
    fn pending(self) -> bool {
        self.active()
    }
}

#[derive(Clone)]
struct JobView {
    id: String,
    title: String,
    artist: String,
    status: JobStatus,
    percent: f32,
    speed: String,
    error: String,
    file: Option<String>,
    task: DownloadTask,
}

enum CoverState {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

enum CoverSource {
    Yt(String),
    File(PathBuf),
}

#[derive(Clone)]
struct Toast {
    text: String,
    kind: String,
    created: Instant,
}

struct LyricsData {
    song_id: String,
    loading: bool,
    synced: Vec<(f64, String)>,
    plain: String,
    credit: String,
    error: String,
}

impl Default for LyricsData {
    fn default() -> Self {
        Self {
            song_id: String::new(),
            loading: false,
            synced: Vec::new(),
            plain: String::new(),
            credit: String::new(),
            error: String::new(),
        }
    }
}

enum DialogKind {
    NewPlaylist,
    RenamePlaylist(String),
    DeletePlaylist(String),
    RemoveLibrary(String, String),
}

struct DialogState {
    kind: DialogKind,
    title: String,
    message: String,
    input: Option<String>,
    placeholder: String,
    confirm_label: String,
    danger: bool,
}

enum SleepTimer {
    Minutes(Instant),
    Track,
}

/* ===================== App ===================== */

pub struct SliverDownApp {
    state: Arc<AppState>,
    tx: Sender<BgEvent>,
    rx: Receiver<BgEvent>,
    task_tx: Sender<DownloadTask>,
    cancelled_ids: Arc<Mutex<HashSet<String>>>,

    audio: AudioEngine,
    theme: Theme,
    pal: Pal,
    view: View,

    // búsqueda
    query: String,
    origin: Origin,
    searching: bool,
    req_id: u64,
    rows: Vec<Row>,
    results_message: String,
    playlist_bar: Option<(String, String, usize)>,

    // opciones
    dest_library: bool,
    outdir: String,
    quality_idx: usize,
    cookies_enabled: bool,

    // biblioteca
    lib_items: Vec<Track>,
    lib_filter: String,
    lib_sort: usize,
    lib_fav_only: bool,
    lib_group: bool,

    // playlists
    playlists: Vec<Playlist>,
    selected_playlist: Option<String>,

    // reproductor
    current: Option<PlayItem>,
    queue: Vec<PlayItem>,
    queue_index: usize,
    paused: bool,
    duration: f64,
    pos_base: f64,
    play_started: Option<Instant>,
    paused_pos: f64,
    /// Posición de vista previa mientras se arrastra la barra (sin saltar aún en el audio).
    seeking: Option<f64>,
    volume: f32,
    speed: f32,
    shuffle: bool,
    repeat: bool,
    sleep_timer: Option<SleepTimer>,

    // cola
    jobs: Vec<JobView>,
    queue_open: bool,

    // letras
    lyrics_open: bool,
    lyrics: LyricsData,
    lyrics_req: u64,
    last_lyric_scrolled: i32,
    last_lyric_idx: i32,

    // paneles / modales
    timer_menu_open: bool,
    settings_open: bool,
    ytdlp_version: String,
    ytdlp_busy: bool,
    pl_modal: Option<(String, String, String)>,
    pl_new_name: String,
    dialog: Option<DialogState>,
    dialog_focus: bool,

    toasts: Vec<Toast>,

    covers: HashMap<String, CoverState>,
    mini: bool,
    normal_size: Option<[f32; 2]>,
    focus_search: bool,
    muted_volume: f32,
}

const QUALITIES: [(&str, &str); 5] = [
    ("0", "Máxima (VBR)"),
    ("320K", "320 kbps"),
    ("256K", "256 kbps"),
    ("192K", "192 kbps"),
    ("128K", "128 kbps"),
];

const SPEEDS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

fn is_yt_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn fmt_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return String::new();
    }
    let total = sec.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn fmt_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", v as u64, units[i])
    } else {
        format!("{:.1} {}", v, units[i])
    }
}

fn looks_like_url(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    t.starts_with("http://")
        || t.starts_with("https://")
        || t.contains("youtube.com/")
        || t.contains("youtu.be/")
}

fn parse_stamp(inner: &str) -> Option<f64> {
    let (m, rest) = inner.split_once(':')?;
    let min: u32 = m.trim().parse().ok()?;
    let (sec_str, frac_str) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, Some(f)),
        None => (rest, None),
    };
    let sec: u32 = sec_str.trim().parse().ok()?;
    let frac = frac_str
        .and_then(|f| {
            let digits: String = f.chars().take(3).collect();
            let padded = format!("{:0<3}", digits);
            padded.parse::<f64>().ok()
        })
        .map(|v| v / 1000.0)
        .unwrap_or(0.0);
    Some(min as f64 * 60.0 + sec as f64 + frac)
}

fn parse_lrc(text: &str) -> Vec<(f64, String)> {
    let mut lines: Vec<(f64, String)> = Vec::new();
    for raw in text.lines() {
        let bytes = raw.as_bytes();
        let mut stamps: Vec<f64> = Vec::new();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'[' {
                if let Some(close_rel) = raw[i + 1..].find(']') {
                    let close = i + 1 + close_rel;
                    let inner = &raw[i + 1..close];
                    if let Some(stamp) = parse_stamp(inner) {
                        stamps.push(stamp);
                        i = close + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
        if stamps.is_empty() {
            continue;
        }
        let mut text_part = String::new();
        let mut in_bracket = false;
        let mut buf = String::new();
        for ch in raw.chars() {
            if ch == '[' {
                in_bracket = true;
                buf.clear();
            } else if ch == ']' && in_bracket {
                in_bracket = false;
                if parse_stamp(&buf).is_none() {
                    text_part.push('[');
                    text_part.push_str(&buf);
                    text_part.push(']');
                }
            } else if in_bracket {
                buf.push(ch);
            } else {
                text_part.push(ch);
            }
        }
        let lyric = text_part.trim().to_string();
        if lyric.is_empty() {
            continue;
        }
        for t in stamps {
            lines.push((t, lyric.clone()));
        }
    }
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    lines
}

fn amp_for(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 100.0);
    if v <= 0.0 {
        0.0
    } else {
        let min = 0.05f32;
        min * (1.0f32 / min).powf(v / 100.0)
    }
}

impl SliverDownApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        _cc: &eframe::CreationContext<'_>,
        state: Arc<AppState>,
        tx: Sender<BgEvent>,
        rx: Receiver<BgEvent>,
        task_tx: Sender<DownloadTask>,
        cancelled_ids: Arc<Mutex<HashSet<String>>>,
    ) -> Self {
        let cfg = util::get_config(&state);
        let theme = match cfg.get("theme").and_then(|v| v.as_str()) {
            Some("light") => Theme::Light,
            _ => Theme::Dark,
        };
        let volume = cfg.get("volume").and_then(|v| v.as_f64()).unwrap_or(80.0) as f32;
        let speed_raw = cfg.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        let speed = if SPEEDS.contains(&speed_raw) {
            speed_raw
        } else {
            1.0
        };
        let outdir = util::get_outdir(&state);
        let cookies_enabled = state.cookies_path().is_file();
        let audio = AudioEngine::new();
        audio.set_volume(amp_for(volume));
        audio.set_speed(speed);

        // versión de yt-dlp en segundo plano
        {
            let st = state.clone();
            let txc = tx.clone();
            thread::spawn(move || {
                let v = tools::current_ytdlp_version(&st);
                let _ = txc.send(BgEvent::YtdlpInfo { version: v });
            });
        }

        let mut me = Self {
            state: state.clone(),
            tx,
            rx,
            task_tx,
            cancelled_ids,
            audio,
            theme,
            pal: palette(theme),
            view: View::Search,
            query: String::new(),
            origin: Origin::Youtube,
            searching: false,
            req_id: 0,
            rows: Vec::new(),
            results_message: String::new(),
            playlist_bar: None,
            dest_library: true,
            outdir,
            quality_idx: 0,
            cookies_enabled,
            lib_items: Vec::new(),
            lib_filter: String::new(),
            lib_sort: 0,
            lib_fav_only: false,
            lib_group: false,
            playlists: Vec::new(),
            selected_playlist: None,
            current: None,
            queue: Vec::new(),
            queue_index: 0,
            paused: true,
            duration: 0.0,
            pos_base: 0.0,
            play_started: None,
            paused_pos: 0.0,
            seeking: None,
            volume,
            speed,
            shuffle: false,
            repeat: false,
            sleep_timer: None,
            jobs: Vec::new(),
            queue_open: false,
            lyrics_open: false,
            lyrics: LyricsData::default(),
            lyrics_req: 0,
            last_lyric_scrolled: -1,
            last_lyric_idx: -1,
            timer_menu_open: false,
            settings_open: false,
            ytdlp_version: String::new(),
            ytdlp_busy: false,
            pl_modal: None,
            pl_new_name: String::new(),
            dialog: None,
            dialog_focus: false,
            toasts: Vec::new(),
            covers: HashMap::new(),
            mini: false,
            normal_size: None,
            focus_search: false,
            muted_volume: volume,
        };
        me.refresh_library();
        me.refresh_playlists();
        me
    }

    fn save_setting(&self, key: &str, value: Value) {
        let mut cfg = util::get_config(&self.state);
        cfg.insert(key.to_string(), value);
        util::save_config(&self.state, &cfg);
    }

    fn push_toast(&mut self, text: &str, kind: &str) {
        self.toasts.push(Toast {
            text: text.to_string(),
            kind: kind.to_string(),
            created: Instant::now(),
        });
        if self.toasts.len() > 6 {
            self.toasts.remove(0);
        }
    }

    fn refresh_library(&mut self) {
        let list = library::library_list(&self.state);
        self.lib_items = tracks_from_library(&list);
    }

    fn refresh_playlists(&mut self) {
        let vals = playlists::playlists_list(&self.state);
        self.playlists = playlists_from_values(&vals);
        if let Some(sel) = &self.selected_playlist {
            if !self.playlists.iter().any(|p| &p.id == sel) {
                self.selected_playlist = None;
            }
        }
        if self.selected_playlist.is_none() {
            self.selected_playlist = self.playlists.first().map(|p| p.id.clone());
        }
    }

    fn track_by_id(&self, id: &str) -> Option<Track> {
        self.lib_items.iter().find(|t| t.id == id).cloned()
    }

    fn active_job_for(&self, id: &str) -> Option<&JobView> {
        self.jobs.iter().find(|j| j.id == id && j.status.active())
    }

    fn pending_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| j.status.pending()).count()
    }

    /* ---------- Covers ---------- */

    fn ensure_cover(&mut self, key: String, source: CoverSource) {
        if self.covers.contains_key(&key) {
            return;
        }
        self.covers.insert(key.clone(), CoverState::Loading);
        let tx = self.tx.clone();
        let cache_dir = self.state.data_dir.clone();
        thread::spawn(move || {
            let bytes: Option<Vec<u8>> = match source {
                CoverSource::Yt(id) => media::fetch_cover(&id, &cache_dir),
                CoverSource::File(path) => id3::Tag::read_from_path(&path)
                    .ok()
                    .and_then(|tag| tag.pictures().next().map(|p| p.data.clone())),
            };
            if let Some(b) = bytes {
                if let Ok(img) = image::load_from_memory(&b) {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let _ = tx.send(BgEvent::CoverReady {
                        key,
                        width: w as usize,
                        height: h as usize,
                        rgba: rgba.into_raw(),
                    });
                    return;
                }
            }
            let _ = tx.send(BgEvent::CoverReady {
                key,
                width: 0,
                height: 0,
                rgba: Vec::new(),
            });
        });
    }

    fn ensure_cover_for(&mut self, id: &str, file: &Path) {
        if is_yt_id(id) {
            self.ensure_cover(format!("yt:{id}"), CoverSource::Yt(id.to_string()));
        } else {
            self.ensure_cover(format!("file:{id}"), CoverSource::File(file.to_path_buf()));
        }
    }

    fn cover_key(id: &str) -> String {
        if is_yt_id(id) {
            format!("yt:{id}")
        } else {
            format!("file:{id}")
        }
    }

    fn draw_cover_painter(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        key: &str,
        pal: &Pal,
        radius: u8,
    ) {
        painter.rect_filled(rect, CornerRadius::same(radius), pal.panel3);
        if let Some(CoverState::Ready(tex)) = self.covers.get(key) {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "♪",
                FontId::proportional(rect.width() * 0.4),
                pal.muted,
            );
        }
    }

    /* ---------- Búsqueda ---------- */

    fn do_search(&mut self) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.req_id += 1;
        let req_id = self.req_id;
        self.searching = true;
        self.rows.clear();
        self.playlist_bar = None;
        self.results_message = "Buscando…".to_string();
        let st = self.state.clone();
        let tx = self.tx.clone();
        if looks_like_url(&q) {
            let url = if q.starts_with("http://") || q.starts_with("https://") {
                q.clone()
            } else {
                format!("https://{q}")
            };
            thread::spawn(move || {
                let result = tools::resolve(&st, &url);
                let _ = tx.send(BgEvent::ResolveDone { req_id, result });
            });
        } else {
            let source = match self.origin {
                Origin::Youtube => "youtube",
                Origin::Music => "music",
            }
            .to_string();
            thread::spawn(move || {
                let result = tools::search(&st, &q, &source);
                let _ = tx.send(BgEvent::SearchDone { req_id, result });
            });
        }
    }

    /* ---------- Descargas ---------- */

    fn make_task(
        &self,
        id: &str,
        title: &str,
        artist: &str,
        duration: Option<f64>,
        source: &str,
    ) -> DownloadTask {
        let to_library = self.dest_library;
        DownloadTask {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            duration,
            quality: QUALITIES[self.quality_idx].0.to_string(),
            outdir: if to_library {
                String::new()
            } else {
                self.outdir.clone()
            },
            to_library,
            source: source.to_string(),
        }
    }

    fn queue_job(&mut self, task: DownloadTask, open_queue: bool) -> bool {
        if self
            .jobs
            .iter()
            .any(|j| j.id == task.id && j.status.pending())
        {
            return false;
        }
        self.jobs.retain(|j| j.id != task.id);
        let job = JobView {
            id: task.id.clone(),
            title: task.title.clone(),
            artist: task.artist.clone(),
            status: JobStatus::Queued,
            percent: 0.0,
            speed: String::new(),
            error: String::new(),
            file: None,
            task: task.clone(),
        };
        self.jobs.push(job);
        let _ = self.task_tx.send(task);
        if open_queue {
            self.queue_open = true;
            self.lyrics_open = false;
        }
        true
    }

    fn start_download_row(&mut self, row: &Row) {
        let source = match self.origin {
            Origin::Youtube => "youtube",
            Origin::Music => "music",
        };
        let task = self.make_task(&row.id, &row.title, &row.artist, row.duration, source);
        if !self.queue_job(task, false) {
            self.push_toast("Esa canción ya se está descargando", "warn");
        }
    }

    fn start_batch(&mut self, rows: &[Row]) {
        let mut count = 0;
        let source = match self.origin {
            Origin::Youtube => "youtube",
            Origin::Music => "music",
        };
        for row in rows {
            if self.dest_library && self.lib_items.iter().any(|t| t.id == row.id) {
                continue;
            }
            if self
                .jobs
                .iter()
                .any(|j| j.id == row.id && j.status.pending())
            {
                continue;
            }
            let task = self.make_task(&row.id, &row.title, &row.artist, row.duration, source);
            if self.queue_job(task, count == 0) {
                count += 1;
            }
        }
        if count == 0 {
            self.push_toast("Ya están en tu biblioteca o descargándose", "warn");
        } else {
            self.push_toast(&format!("Descargando {count} canciones…"), "ok");
        }
    }

    fn cancel_job(&mut self, idx: usize) {
        let Some(job) = self.jobs.get(idx) else {
            return;
        };
        let id = job.id.clone();
        let was_queued = job.status == JobStatus::Queued;
        if was_queued {
            self.cancelled_ids.lock().unwrap().insert(id.clone());
            if let Some(j) = self.jobs.get_mut(idx) {
                j.status = JobStatus::Cancelled;
            }
        } else {
            tools::cancel_download(&self.state, &id);
        }
    }

    fn retry_job(&mut self, idx: usize) {
        let Some(job) = self.jobs.get(idx).cloned() else {
            return;
        };
        let task = job.task.clone();
        self.jobs.retain(|j| j.id != task.id);
        self.queue_job(task, false);
    }

    fn remove_job(&mut self, idx: usize) {
        if idx < self.jobs.len() {
            self.jobs.remove(idx);
        }
    }

    fn clear_finished_jobs(&mut self) {
        self.jobs.retain(|j| j.status.pending());
    }

    /* ---------- Eventos ---------- */

    fn process_events(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            events.push(ev);
        }
        for ev in events {
            match ev {
                BgEvent::Job(payload) => self.handle_job_event(&payload),
                BgEvent::SearchDone { req_id, result } => {
                    if req_id != self.req_id {
                        continue;
                    }
                    self.searching = false;
                    self.playlist_bar = None;
                    match result {
                        Ok(values) => {
                            self.rows = rows_from_values(&values);
                            self.results_message = if self.rows.is_empty() {
                                "Sin resultados. Prueba con otro término.".to_string()
                            } else {
                                format!(
                                    "{} resultado{}",
                                    self.rows.len(),
                                    if self.rows.len() == 1 { "" } else { "s" }
                                )
                            };
                        }
                        Err(e) => {
                            self.rows.clear();
                            self.results_message = format!("No se pudo realizar la búsqueda: {e}");
                        }
                    }
                }
                BgEvent::ResolveDone { req_id, result } => {
                    if req_id != self.req_id {
                        continue;
                    }
                    self.searching = false;
                    match result {
                        Ok(res) => {
                            let values = res
                                .get("rows")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            self.rows = rows_from_values(&values);
                            let kind = res.get("kind").and_then(|v| v.as_str()).unwrap_or("video");
                            if kind == "playlist" {
                                let title = res
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Playlist")
                                    .to_string();
                                let uploader = res
                                    .get("uploader")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                self.playlist_bar = Some((title, uploader, self.rows.len()));
                                self.results_message = String::new();
                            } else {
                                self.playlist_bar = None;
                                self.results_message = "1 resultado".to_string();
                            }
                        }
                        Err(e) => {
                            self.rows.clear();
                            self.playlist_bar = None;
                            self.results_message = format!("No se pudo leer el enlace: {e}");
                        }
                    }
                }
                BgEvent::LyricsDone { req_id, result } => {
                    if req_id != self.lyrics_req {
                        continue;
                    }
                    self.lyrics.loading = false;
                    if result.is_null() {
                        self.lyrics.error = "No se encontró la letra de esta canción.".to_string();
                        self.lyrics.synced.clear();
                        self.lyrics.plain.clear();
                    } else {
                        let synced_raw = result
                            .get("synced")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        self.lyrics.synced = if synced_raw.is_empty() {
                            Vec::new()
                        } else {
                            parse_lrc(&synced_raw)
                        };
                        self.lyrics.plain = result
                            .get("plain")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let tn = result.get("trackName").and_then(|v| v.as_str()).unwrap_or("");
                        let an = result.get("artistName").and_then(|v| v.as_str()).unwrap_or("");
                        self.lyrics.credit = [tn, an]
                            .iter()
                            .filter(|s| !s.is_empty())
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" — ");
                        if self.lyrics.synced.is_empty() && self.lyrics.plain.is_empty() {
                            self.lyrics.error = "No se encontró la letra de esta canción.".to_string();
                        }
                        self.last_lyric_idx = -1;
                        self.last_lyric_scrolled = -1;
                    }
                }
                BgEvent::YtdlpUpdateDone { result } => {
                    self.ytdlp_busy = false;
                    if let Some(v) = result.get("version").and_then(|v| v.as_str()) {
                        if !v.is_empty() {
                            self.ytdlp_version = v.to_string();
                        }
                    }
                    let updated = result
                        .get("updated")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if updated {
                        let v = result.get("version").and_then(|v| v.as_str()).unwrap_or("");
                        self.push_toast(&format!("yt-dlp actualizado a {v}"), "ok");
                    } else if let Some(err) = result.get("error").and_then(|v| v.as_str()) {
                        self.push_toast(&format!("No se pudo actualizar yt-dlp: {err}"), "err");
                    } else {
                        let v = self.ytdlp_version.clone();
                        self.push_toast(&format!("yt-dlp ya está actualizado ({v})"), "ok");
                    }
                }
                BgEvent::YtdlpInfo { version } => {
                    self.ytdlp_version = version;
                }
                BgEvent::ImportLibraryDone { result } => {
                    self.refresh_library();
                    let imported = result
                        .get("imported")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let skipped = result
                        .get("skipped")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let mut parts = Vec::new();
                    if imported > 0 {
                        parts.push(format!("{imported} importada(s)"));
                    }
                    if skipped > 0 {
                        parts.push(format!("{skipped} omitida(s)"));
                    }
                    self.push_toast(
                        &if parts.is_empty() {
                            "No se importó nada".to_string()
                        } else {
                            parts.join(" · ")
                        },
                        if imported > 0 { "ok" } else { "warn" },
                    );
                }
                BgEvent::FolderChosen(Some(dir)) => {
                    util::set_outdir(&self.state, &dir);
                    self.outdir = dir;
                    self.push_toast("Carpeta de descargas actualizada", "ok");
                }
                BgEvent::FolderChosen(None) => {}
                BgEvent::CookiesChanged => {
                    self.cookies_enabled = self.state.cookies_path().is_file();
                    if self.cookies_enabled {
                        self.push_toast("Cookies de YouTube activadas", "ok");
                    } else {
                        self.push_toast("Cookies eliminadas", "ok");
                    }
                }
                BgEvent::CoverReady {
                    key,
                    width,
                    height,
                    rgba,
                } => {
                    if width > 0 && height > 0 && rgba.len() == width * height * 4 {
                        let img =
                            egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                        let tex = ctx.load_texture(&key, img, egui::TextureOptions::LINEAR);
                        self.covers.insert(key, CoverState::Ready(tex));
                    } else {
                        self.covers.insert(key, CoverState::Failed);
                    }
                }
                BgEvent::PlaylistsDirty {
                    select_id,
                    message,
                } => {
                    if let Some(id) = select_id {
                        self.selected_playlist = Some(id);
                    }
                    self.refresh_playlists();
                    if let Some(m) = message {
                        self.push_toast(&m, "ok");
                    }
                }
                BgEvent::Toast { text, kind } => self.push_toast(&text, &kind),
            }
        }
    }

    fn handle_job_event(&mut self, payload: &Value) {
        let Some(id) = payload.get("id").and_then(|v| v.as_str()) else {
            return;
        };
        let typ = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(idx) = self.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        match typ {
            "progress" => {
                if let Some(j) = self.jobs.get_mut(idx) {
                    j.status = JobStatus::Downloading;
                    if let Some(p) = payload.get("percent").and_then(|v| v.as_f64()) {
                        j.percent = p as f32;
                    }
                    j.speed = payload
                        .get("speed")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                }
            }
            "extracting" => {
                if let Some(j) = self.jobs.get_mut(idx) {
                    j.status = JobStatus::Converting;
                    j.percent = 100.0;
                    j.speed.clear();
                }
            }
            "done" => {
                let file = payload
                    .get("file")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(j) = self.jobs.get_mut(idx) {
                    j.status = JobStatus::Done;
                    j.percent = 100.0;
                    j.speed.clear();
                    j.file = file.clone();
                }
                let fname = file
                    .as_deref()
                    .and_then(|f| f.replace('\\', "/").rsplit('/').next().map(|s| s.to_string()))
                    .unwrap_or_else(|| "Audio".into());
                self.push_toast(&format!("{fname} en tu biblioteca"), "ok");
                self.refresh_library();
                self.refresh_playlists();
            }
            "error" => {
                let msg = payload
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Error")
                    .to_string();
                if let Some(j) = self.jobs.get_mut(idx) {
                    j.status = JobStatus::Error;
                    j.speed.clear();
                    j.error = msg.clone();
                }
                self.push_toast(
                    &format!(
                        "Error al descargar: {}",
                        msg.lines().next().unwrap_or("")
                    ),
                    "err",
                );
            }
            "cancelled" => {
                if let Some(j) = self.jobs.get_mut(idx) {
                    j.status = JobStatus::Cancelled;
                    j.speed.clear();
                }
                self.push_toast("Descarga cancelada", "warn");
            }
            _ => {}
        }
    }

    /* ---------- Reproductor ---------- */

    fn current_pos(&self) -> f64 {
        let raw = if let Some(started) = self.play_started {
            self.pos_base + started.elapsed().as_secs_f64() * self.speed as f64
        } else {
            self.paused_pos
        };
        raw.clamp(0.0, self.duration.max(0.0))
    }

    fn freeze_pos(&mut self) {
        let p = self.current_pos();
        self.pos_base = p;
        self.paused_pos = p;
    }

    fn play_tracks(&mut self, items: Vec<PlayItem>, index: usize) {
        if items.is_empty() || index >= items.len() {
            return;
        }
        self.queue = items;
        self.queue_index = index;
        self.load_current();
    }

    fn load_current(&mut self) {
        let Some(item) = self.queue.get(self.queue_index).cloned() else {
            return;
        };
        match self.audio.play_file(&item.file, amp_for(self.volume), self.speed) {
            Ok(()) => {
                let dur = item
                    .duration
                    .or_else(|| media::probe_duration(&item.file))
                    .unwrap_or(0.0);
                self.current = Some(item.clone());
                self.duration = dur;
                self.pos_base = 0.0;
                self.paused_pos = 0.0;
                self.seeking = None;
                self.play_started = Some(Instant::now());
                self.paused = false;
                let id = item.id.clone();
                let _ = library::library_mark_played(&self.state, &id);
                if let Some(t) = self.lib_items.iter_mut().find(|t| t.id == id) {
                    t.play_count += 1;
                }
                self.last_lyric_idx = -1;
                self.last_lyric_scrolled = -1;
                if self.lyrics_open {
                    self.request_lyrics();
                }
            }
            Err(e) => {
                self.push_toast(&format!("No se pudo reproducir: {e}"), "err");
            }
        }
    }

    fn request_lyrics(&mut self) {
        let Some(cur) = self.current.clone() else {
            self.lyrics = LyricsData {
                song_id: String::new(),
                loading: false,
                synced: Vec::new(),
                plain: String::new(),
                credit: String::new(),
                error: "Reproduce una canción para ver su letra.".to_string(),
            };
            return;
        };
        self.lyrics_req += 1;
        let req_id = self.lyrics_req;
        self.lyrics = LyricsData {
            song_id: cur.id.clone(),
            loading: true,
            synced: Vec::new(),
            plain: String::new(),
            credit: String::new(),
            error: String::new(),
        };
        self.last_lyric_idx = -1;
        self.last_lyric_scrolled = -1;
        let st = self.state.clone();
        let tx = self.tx.clone();
        let dur = if self
            .current
            .as_ref()
            .map(|c| c.id == cur.id)
            .unwrap_or(false)
            && self.duration > 0.0
        {
            self.duration
        } else {
            cur.duration.unwrap_or(0.0)
        };
        thread::spawn(move || {
            let item = json!({
                "id": cur.id,
                "title": cur.title,
                "artist": cur.artist,
                "duration": dur
            });
            let result = lyrics::get_lyrics(&st, &item);
            let _ = tx.send(BgEvent::LyricsDone { req_id, result });
        });
    }

    fn toggle_play(&mut self) {
        if self.current.is_none() {
            return;
        }
        if self.paused {
            self.resume_playback();
        } else {
            self.pause_playback();
        }
    }

    fn pause_playback(&mut self) {
        if self.current.is_none() || self.paused {
            return;
        }
        self.freeze_pos();
        self.play_started = None;
        self.audio.pause();
        self.paused = true;
    }

    fn resume_playback(&mut self) {
        if self.current.is_none() || !self.paused {
            return;
        }
        self.paused = false;
        self.play_started = Some(Instant::now());
        self.audio.resume();
    }

    fn seek_to(&mut self, t: f64) {
        if self.current.is_none() {
            return;
        }
        let t = t.clamp(0.0, self.duration.max(0.0));
        self.pos_base = t;
        self.paused_pos = t;
        if !self.paused {
            self.play_started = Some(Instant::now());
        }
        self.audio.seek(t);
    }

    /// Fila de tiempo + barra de progreso (reproductor normal y mini).
    /// Mientras arrastras solo se mueven la barra y el tiempo mostrado (vista
    /// previa); el salto real en el audio se hace una sola vez al soltar.
    fn progress_row(&mut self, ui: &mut Ui, pal: &Pal, slider_w: f32) {
        let dur = self.duration.max(0.01) as f32;
        let preview = self.seeking.is_some();
        let shown = self.seeking.unwrap_or_else(|| self.current_pos());
        ui.label(
            RichText::new(fmt_time(shown))
                .size(11.0)
                .color(if preview { pal.accent2 } else { pal.muted }),
        );
        let mut pos = shown.min(self.duration.max(0.0)) as f32;
        ui.spacing_mut().slider_width = slider_w;
        let resp = ui.add(
            egui::Slider::new(&mut pos, 0.0..=dur)
                .show_value(false)
                .trailing_fill(true),
        );
        let down = ui.input(|i| i.pointer.primary_down());
        if resp.dragged() || resp.is_pointer_button_down_on() {
            // Arrastrando: solo vista previa, sin tocar el audio.
            self.seeking = Some(pos as f64);
        } else if resp.changed() {
            // Teclado (o un clic suelto): un único salto inmediato.
            self.seeking = None;
            self.seek_to(pos as f64);
        } else if let Some(target) = self.seeking {
            if !down {
                // Soltaron la barra: un único salto al destino.
                self.seeking = None;
                self.seek_to(target);
            }
        }
        ui.label(
            RichText::new(fmt_time(self.duration))
                .size(11.0)
                .color(pal.muted),
        );
    }

    fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 100.0);
        if self.volume > 0.0 {
            self.muted_volume = self.volume;
        }
        self.audio.set_volume(amp_for(self.volume));
        self.save_setting("volume", json!(self.volume));
    }

    fn toggle_mute(&mut self) {
        if self.volume > 0.0 {
            let prev = self.volume;
            self.volume = 0.0;
            self.muted_volume = prev;
        } else {
            self.volume = if self.muted_volume > 0.0 {
                self.muted_volume
            } else {
                80.0
            };
        }
        self.audio.set_volume(amp_for(self.volume));
        self.save_setting("volume", json!(self.volume));
    }

    fn set_speed(&mut self, s: f32) {
        self.freeze_pos();
        if !self.paused {
            self.play_started = Some(Instant::now());
        }
        self.speed = s;
        self.audio.set_speed(s);
        self.save_setting("speed", json!(s));
    }

    fn cycle_speed(&mut self) {
        let idx = SPEEDS
            .iter()
            .position(|s| (*s - self.speed).abs() < 0.001)
            .unwrap_or(1);
        self.set_speed(SPEEDS[(idx + 1) % SPEEDS.len()]);
    }

    fn next_track(&mut self, manual: bool) {
        if self.queue.is_empty() {
            return;
        }
        if self.repeat && !manual {
            self.seek_to(0.0);
            self.resume_playback();
            return;
        }
        if self.shuffle && self.queue.len() > 1 {
            let mut next = (util::now_ms() as usize / 7 + self.queue_index * 7 + 3)
                % self.queue.len();
            if next == self.queue_index {
                next = (next + 1) % self.queue.len();
            }
            self.queue_index = next;
        } else {
            self.queue_index = (self.queue_index + 1) % self.queue.len();
        }
        self.load_current();
    }

    fn prev_track(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.current_pos() > 3.0 {
            self.seek_to(0.0);
            return;
        }
        if self.shuffle && self.queue.len() > 1 {
            let next = (self.queue_index + 1) % self.queue.len();
            self.queue_index = next;
        } else if self.queue_index == 0 {
            self.queue_index = self.queue.len() - 1;
        } else {
            self.queue_index -= 1;
        }
        self.load_current();
    }

    fn on_track_ended(&mut self) {
        self.play_started = None;
        self.paused_pos = self.duration;
        self.paused = true;
        if matches!(self.sleep_timer, Some(SleepTimer::Track)) {
            self.sleep_timer = None;
            self.push_toast("Temporizador: reproducción detenida", "warn");
            return;
        }
        if self.repeat && self.queue.len() == 1 {
            self.seek_to(0.0);
            self.resume_playback();
            return;
        }
        if self.queue.len() > 1 {
            self.next_track(false);
        } else {
            self.audio.stop();
        }
    }

    /* ---------- Favoritos / playlists ---------- */

    fn toggle_favorite(&mut self, id: &str) {
        let new_val = !self.track_by_id(id).map(|t| t.favorite).unwrap_or(false);
        library::library_set_favorite(&self.state, id, new_val);
        if let Some(t) = self.lib_items.iter_mut().find(|t| t.id == id) {
            t.favorite = new_val;
        }
    }

    fn do_import_library(&mut self) {
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Importar archivos MP3 a tu biblioteca")
                .add_filter("Audio MP3", &["mp3"])
                .pick_files();
            if let Some(files) = picked {
                let result = library::import_files(&st, &files);
                let _ = tx.send(BgEvent::ImportLibraryDone { result });
            }
        });
    }

    fn choose_folder(&mut self) {
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let cur = util::get_outdir(&st);
            let mut dialog = rfd::FileDialog::new().set_title("Carpeta para guardar los MP3");
            if Path::new(&cur).is_dir() {
                dialog = dialog.set_directory(&cur);
            }
            let picked = dialog.pick_folder();
            let _ = tx.send(BgEvent::FolderChosen(
                picked.map(|p| p.to_string_lossy().to_string()),
            ));
        });
    }

    fn import_cookies(&mut self) {
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Selecciona tu archivo cookies.txt de YouTube")
                .add_filter("Cookies", &["txt"])
                .pick_file();
            if let Some(src) = picked {
                if let Some(parent) = st.cookies_path().parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::copy(&src, st.cookies_path()).is_ok() {
                    let _ = tx.send(BgEvent::CookiesChanged);
                }
            }
        });
    }

    fn remove_cookies(&mut self) {
        let p = self.state.cookies_path();
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
        self.cookies_enabled = p.is_file();
        self.push_toast("Cookies eliminadas", "ok");
    }

    fn export_playlist(&mut self) {
        let Some(sel) = self.selected_playlist.clone() else {
            return;
        };
        let Some(pl) = self.playlists.iter().find(|p| p.id == sel).cloned() else {
            return;
        };
        let st = self.state.clone();
        let tx = self.tx.clone();
        let safe: String = pl
            .name
            .chars()
            .map(|ch| match ch {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => ch,
            })
            .collect();
        thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Exportar playlist")
                .set_file_name(format!(
                    "{}.m3u",
                    if safe.is_empty() { "playlist" } else { &safe }
                ))
                .add_filter("Lista M3U", &["m3u"])
                .save_file();
            if let Some(dest) = picked {
                let res = playlists::export_m3u(&st, &sel, &dest);
                if res.get("status").and_then(|v| v.as_str()) == Some("ok") {
                    let exported = res.get("exported").and_then(|v| v.as_u64()).unwrap_or(0);
                    let omitted = res.get("omitted").and_then(|v| v.as_u64()).unwrap_or(0);
                    let mut msg = format!("Exportada \"{}\": {exported} canciones", pl.name);
                    if omitted > 0 {
                        msg.push_str(&format!(" ({omitted} sin descargar omitidas)"));
                    }
                    let _ = tx.send(BgEvent::Toast {
                        text: msg,
                        kind: "ok".into(),
                    });
                } else {
                    let _ = tx.send(BgEvent::Toast {
                        text: "No se pudo exportar la playlist".into(),
                        kind: "err".into(),
                    });
                }
            }
        });
    }

    fn import_playlist(&mut self) {
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Importar lista M3U")
                .add_filter("Lista M3U", &["m3u", "m3u8"])
                .pick_file();
            let Some(file) = picked else {
                return;
            };
            let res = playlists::import_m3u(&st, &file);
            match res.get("status").and_then(|v| v.as_str()) {
                Some("ok") => {
                    let pl = res.get("playlist").cloned().unwrap_or(Value::Null);
                    let id = pl.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
                    let name = pl
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let added = res.get("added").and_then(|v| v.as_u64()).unwrap_or(0);
                    let skipped = res.get("skipped").and_then(|v| v.as_u64()).unwrap_or(0);
                    let mut msg = format!("Importada \"{name}\" ({added} canciones");
                    if skipped > 0 {
                        msg.push_str(&format!(", {skipped} omitidas"));
                    }
                    msg.push(')');
                    let _ = tx.send(BgEvent::PlaylistsDirty {
                        select_id: id,
                        message: Some(msg),
                    });
                }
                Some("empty") => {
                    let _ = tx.send(BgEvent::Toast {
                        text: "No se encontraron canciones de la lista en tu biblioteca".into(),
                        kind: "warn".into(),
                    });
                }
                _ => {
                    let _ = tx.send(BgEvent::Toast {
                        text: "No se pudo importar la lista".into(),
                        kind: "err".into(),
                    });
                }
            }
        });
    }

    /* ---------- Tema / ajustes / mini / diálogos ---------- */

    fn toggle_theme(&mut self) {
        self.theme = match self.theme {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
        };
        self.pal = palette(self.theme);
        self.save_setting(
            "theme",
            json!(if self.theme == Theme::Light { "light" } else { "dark" }),
        );
    }

    fn open_settings(&mut self) {
        self.settings_open = true;
        self.timer_menu_open = false;
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let v = tools::current_ytdlp_version(&st);
            let _ = tx.send(BgEvent::YtdlpInfo { version: v });
        });
    }

    fn check_ytdlp_update(&mut self) {
        if self.ytdlp_busy {
            return;
        }
        self.ytdlp_busy = true;
        let st = self.state.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = tools::maybe_update_ytdlp(&st);
            let _ = tx.send(BgEvent::YtdlpUpdateDone { result });
        });
    }

    fn toggle_mini(&mut self, ctx: &egui::Context) {
        let enable = !self.mini;
        if enable {
            let size = ctx.input(|i| i.viewport().inner_rect.map(|r| [r.width(), r.height()]));
            if let Some(s) = size {
                self.normal_size = Some(s);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(vec2(340.0, 120.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(430.0, 168.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
            self.timer_menu_open = false;
            self.queue_open = false;
            self.lyrics_open = false;
            self.dialog = None;
            self.pl_modal = None;
            self.settings_open = false;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(vec2(760.0, 560.0)));
            if let Some(s) = self.normal_size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(s[0], s[1])));
            }
        }
        self.mini = enable;
    }

    fn open_new_playlist_dialog(&mut self) {
        self.dialog = Some(DialogState {
            kind: DialogKind::NewPlaylist,
            title: "Nueva playlist".into(),
            message: String::new(),
            input: Some(String::new()),
            placeholder: "Nombre de la lista".into(),
            confirm_label: "Crear".into(),
            danger: false,
        });
        self.dialog_focus = true;
    }

    fn open_rename_playlist_dialog(&mut self) {
        let Some(sel) = self.selected_playlist.clone() else {
            return;
        };
        let Some(pl) = self.playlists.iter().find(|p| p.id == sel) else {
            return;
        };
        self.dialog = Some(DialogState {
            kind: DialogKind::RenamePlaylist(pl.id.clone()),
            title: "Renombrar playlist".into(),
            message: String::new(),
            input: Some(pl.name.clone()),
            placeholder: "Nombre".into(),
            confirm_label: "Guardar".into(),
            danger: false,
        });
        self.dialog_focus = true;
    }

    fn open_delete_playlist_dialog(&mut self) {
        let Some(sel) = self.selected_playlist.clone() else {
            return;
        };
        let Some(pl) = self.playlists.iter().find(|p| p.id == sel) else {
            return;
        };
        self.dialog = Some(DialogState {
            kind: DialogKind::DeletePlaylist(pl.id.clone()),
            title: "Eliminar playlist".into(),
            message: format!(
                "¿Seguro que quieres eliminar \"{}\"? (la música se mantiene en la biblioteca).",
                pl.name
            ),
            input: None,
            placeholder: String::new(),
            confirm_label: "Eliminar".into(),
            danger: true,
        });
    }

    fn open_remove_library_dialog(&mut self, id: &str, title: &str) {
        self.dialog = Some(DialogState {
            kind: DialogKind::RemoveLibrary(id.to_string(), title.to_string()),
            title: "Borrar de la biblioteca".into(),
            message: format!("¿Seguro que quieres borrar \"{title}\"? Se eliminará el archivo MP3."),
            input: None,
            placeholder: String::new(),
            confirm_label: "Borrar".into(),
            danger: true,
        });
    }

    fn confirm_dialog(&mut self) {
        let Some(d) = self.dialog.take() else {
            return;
        };
        match d.kind {
            DialogKind::NewPlaylist => {
                let name = d.input.unwrap_or_default().trim().to_string();
                if name.is_empty() {
                    return;
                }
                let created = playlists::playlist_create(&self.state, &name);
                self.refresh_playlists();
                if let Some(id) = created.get("id").and_then(|v| v.as_str()) {
                    self.selected_playlist = Some(id.to_string());
                }
                self.view = View::Playlists;
            }
            DialogKind::RenamePlaylist(id) => {
                let name = d.input.unwrap_or_default().trim().to_string();
                if name.is_empty() {
                    return;
                }
                playlists::playlist_rename(&self.state, &id, &name);
                self.refresh_playlists();
            }
            DialogKind::DeletePlaylist(id) => {
                playlists::playlist_delete(&self.state, &id);
                self.selected_playlist = None;
                self.refresh_playlists();
            }
            DialogKind::RemoveLibrary(id, title) => {
                library::library_remove(&self.state, &id);
                self.push_toast(&format!("Eliminado: {title}"), "ok");
                self.refresh_library();
                self.refresh_playlists();
            }
        }
    }

    fn open_pl_modal(&mut self, id: &str, title: &str, artist: &str) {
        self.pl_modal = Some((id.to_string(), title.to_string(), artist.to_string()));
        self.pl_new_name.clear();
    }

    fn playlist_add_current(&mut self, pl_id: &str) {
        let Some((id, title, artist)) = self.pl_modal.clone() else {
            return;
        };
        let item = json!({ "id": id, "title": title, "artist": artist });
        playlists::playlist_add(&self.state, pl_id, &item);
        let name = self
            .playlists
            .iter()
            .find(|p| p.id == pl_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        self.refresh_playlists();
        self.push_toast(&format!("Añadido a \"{name}\""), "ok");
        self.pl_modal = None;
    }

    fn playlist_create_from_modal(&mut self) {
        let name = self.pl_new_name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let created = playlists::playlist_create(&self.state, &name);
        if let Some(id) = created
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
        {
            self.refresh_playlists();
            self.playlist_add_current(&id);
        }
    }
}

/* ===================== Widgets auxiliares ===================== */

fn small_btn(ui: &mut Ui, pal: &Pal, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(pal.text))
            .fill(pal.panel2)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(7)),
    )
}

fn small_btn_sized(ui: &mut Ui, pal: &Pal, label: &str, size: Vec2) -> egui::Response {
    ui.add_sized(
        size,
        egui::Button::new(RichText::new(label).size(12.0).color(pal.text))
            .fill(pal.panel2)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(7)),
    )
}

fn primary_btn(ui: &mut Ui, pal: &Pal, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(13.0).color(pal.on_accent))
            .fill(pal.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8)),
    )
}

fn primary_btn_sized(ui: &mut Ui, pal: &Pal, label: &str, size: Vec2) -> egui::Response {
    ui.add_sized(
        size,
        egui::Button::new(RichText::new(label).size(12.5).color(pal.on_accent))
            .fill(pal.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8)),
    )
}

fn danger_btn(ui: &mut Ui, pal: &Pal, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(pal.danger))
            .fill(pal.panel2)
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 90, 95, 90),
            ))
            .corner_radius(CornerRadius::same(7)),
    )
}

fn heart_btn(ui: &mut Ui, pal: &Pal, label: &str, active: bool) -> egui::Response {
    let col = if active { c(0xff5c8a) } else { pal.muted };
    ui.add(
        egui::Button::new(RichText::new(label).size(13.0).color(col))
            .fill(if active {
                Color32::from_rgba_unmultiplied(255, 92, 138, 26)
            } else {
                pal.panel2
            })
            .stroke(Stroke::new(
                1.0_f32,
                if active {
                    Color32::from_rgba_unmultiplied(255, 92, 138, 120)
                } else {
                    pal.border
                },
            ))
            .corner_radius(CornerRadius::same(7))
            .min_size(vec2(30.0, 24.0)),
    )
}

fn toggle_chip(ui: &mut Ui, pal: &Pal, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(12.0)
                .color(if active { pal.on_accent } else { pal.text }),
        )
        .fill(if active { pal.accent } else { pal.panel2 })
        .stroke(if active {
            Stroke::NONE
        } else {
            Stroke::new(1.0_f32, pal.border)
        })
        .corner_radius(CornerRadius::same(8)),
    )
}

fn nav_button(ui: &mut Ui, pal: &Pal, label: &str, active: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    let bg = if active {
        pal.accent
    } else if resp.hovered() {
        pal.panel2
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let tc = if active {
        pal.on_accent
    } else if resp.hovered() {
        pal.text
    } else {
        pal.muted
    };
    ui.painter().text(
        rect.left_center() + vec2(12.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        tc,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

enum Transport {
    Prev,
    Next,
    Play,
    Pause,
}

fn transport_btn(ui: &mut Ui, pal: &Pal, kind: Transport, big: bool) -> egui::Response {
    let size = if big { 34.0 } else { 28.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let p = ui.painter();
    let center = rect.center();
    if big {
        let fill = if resp.hovered() { pal.accent2 } else { pal.accent };
        p.circle_filled(center, size * 0.5, fill);
        if matches!(kind, Transport::Pause) {
            p.rect_filled(
                Rect::from_center_size(center + vec2(-3.5, 0.0), vec2(3.5, 12.0)),
                CornerRadius::same(1),
                pal.on_accent,
            );
            p.rect_filled(
                Rect::from_center_size(center + vec2(3.5, 0.0), vec2(3.5, 12.0)),
                CornerRadius::same(1),
                pal.on_accent,
            );
        } else {
            p.add(egui::Shape::convex_polygon(
                vec![
                    center + vec2(-4.0, -6.5),
                    center + vec2(-4.0, 6.5),
                    center + vec2(6.5, 0.0),
                ],
                pal.on_accent,
                Stroke::NONE,
            ));
        }
    } else {
        if resp.hovered() {
            p.circle_filled(center, size * 0.5, pal.panel3);
        }
        let col = if resp.hovered() { pal.text } else { pal.muted };
        match kind {
            Transport::Prev => {
                p.rect_filled(
                    Rect::from_center_size(center + vec2(-6.0, 0.0), vec2(2.5, 11.0)),
                    CornerRadius::same(1),
                    col,
                );
                p.add(egui::Shape::convex_polygon(
                    vec![
                        center + vec2(4.5, -5.5),
                        center + vec2(4.5, 5.5),
                        center + vec2(-5.0, 0.0),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
            Transport::Next => {
                p.rect_filled(
                    Rect::from_center_size(center + vec2(6.0, 0.0), vec2(2.5, 11.0)),
                    CornerRadius::same(1),
                    col,
                );
                p.add(egui::Shape::convex_polygon(
                    vec![
                        center + vec2(-4.5, -5.5),
                        center + vec2(-4.5, 5.5),
                        center + vec2(5.0, 0.0),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
            _ => {}
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn text_block(
    ui: &mut Ui,
    width: f32,
    height: f32,
    text: &str,
    size: f32,
    color: Color32,
    strong: bool,
    wrap: bool,
) {
    ui.allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::LEFT), |ui| {
        ui.set_max_width(width);
        let mut rt = RichText::new(text).size(size).color(color);
        if strong {
            rt = rt.strong();
        }
        let lbl = if wrap {
            Label::new(rt).wrap()
        } else {
            Label::new(rt).truncate()
        }
        .halign(Align::Min);
        ui.add(lbl);
    });
}

fn draw_bar(painter: &egui::Painter, rect: Rect, frac: f32, pal: &Pal, color: Option<Color32>) {
    painter.rect_filled(rect, CornerRadius::same(4), pal.panel3);
    let w = rect.width() * frac.clamp(0.0, 1.0);
    if w > 0.5 {
        let filled = Rect::from_min_size(rect.min, vec2(w, rect.height()));
        painter.rect_filled(filled, CornerRadius::same(4), color.unwrap_or(pal.accent));
    }
}

fn track_to_play(t: &Track) -> PlayItem {
    PlayItem {
        id: t.id.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        file: t.file.clone(),
        duration: t.duration,
    }
}

fn empty_box(ui: &mut Ui, pal: &Pal, pal_icon: &Pal, title: &str, sub: &str) {
    let _ = pal_icon;
    Frame::NONE
        .fill(pal.panel)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(20, 40))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("♪").size(34.0).color(pal.accent2));
                ui.add_space(6.0);
                ui.label(RichText::new(title).size(17.0).strong().color(pal.text));
                ui.add_space(4.0);
                ui.label(RichText::new(sub).size(12.5).color(pal.muted));
            });
        });
}

/* ===================== Vistas ===================== */

impl SliverDownApp {
    fn ui_sidebar(&mut self, ctx: &egui::Context, pal: &Pal) {
        egui::SidePanel::left("sidebar")
            .exact_width(190.0)
            .resizable(false)
            .frame(Frame::NONE.fill(pal.sidebar).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(10), pal.accent);
                    ui.painter().text(
                        rect.center() + vec2(1.0, 0.0),
                        Align2::CENTER_CENTER,
                        "♪",
                        FontId::proportional(20.0),
                        pal.on_accent,
                    );
                    ui.vertical(|ui| {
                        ui.add_space(1.0);
                        ui.label(RichText::new("SliverDown").size(17.0).strong().color(pal.text));
                        ui.label(RichText::new("Tu música").size(11.0).color(pal.muted));
                    });
                });
                ui.add_space(14.0);
                let w = ui.available_width();
                if nav_button(ui, pal, "Buscar", self.view == View::Search, w).clicked() {
                    self.view = View::Search;
                }
                ui.add_space(4.0);
                if nav_button(ui, pal, "Biblioteca", self.view == View::Library, w).clicked() {
                    self.view = View::Library;
                    self.refresh_library();
                }
                ui.add_space(4.0);
                if nav_button(ui, pal, "Playlists", self.view == View::Playlists, w).clicked() {
                    self.view = View::Playlists;
                    self.refresh_playlists();
                }
                ui.add_space(4.0);
                let pend = self.pending_jobs();
                let label = if pend > 0 {
                    format!("Descargas  ({pend})")
                } else {
                    "Descargas".to_string()
                };
                if nav_button(ui, pal, &label, self.queue_open, w).clicked() {
                    self.queue_open = !self.queue_open;
                    if self.queue_open {
                        self.lyrics_open = false;
                    }
                }

                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), ui.available_height()),
                    Layout::bottom_up(Align::LEFT),
                    |ui| {
                        ui.horizontal(|ui| {
                            if small_btn(ui, pal, "Tema").clicked() {
                                self.toggle_theme();
                            }
                            if small_btn(ui, pal, "Ajustes").clicked() {
                                self.open_settings();
                            }
                        });
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("SliverDown v{}", env!("CARGO_PKG_VERSION")))
                                .size(10.5)
                                .color(pal.muted),
                        );
                        if !self.audio.available() {
                            ui.label(
                                RichText::new("Sin dispositivo de audio")
                                    .size(10.5)
                                    .color(pal.warn),
                            );
                        }
                    },
                );
            });
    }

    fn ui_player(&mut self, ctx: &egui::Context, pal: &Pal) {
        let Some(cur) = self.current.clone() else {
            return;
        };
        self.ensure_cover_for(&cur.id, &cur.file);
        egui::TopBottomPanel::bottom("player")
            .frame(
                Frame::NONE
                    .fill(pal.panel2)
                    .inner_margin(Margin::symmetric(14, 8))
                    .stroke(Stroke::new(1.0_f32, pal.border_strong)),
            )
            .show(ctx, |ui| {
                let right_w = 370.0;
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(230.0, 52.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                            self.draw_cover_painter(
                                ui.painter(),
                                rect,
                                &Self::cover_key(&cur.id),
                                pal,
                                8,
                            );
                            ui.add_space(2.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                text_block(ui, 168.0, 20.0, &cur.title, 13.0, pal.text, true, false);
                                text_block(ui, 168.0, 16.0, &cur.artist, 11.5, pal.muted, false, false);
                            });
                        },
                    );
                    let center_w = (ui.available_width() - right_w - 10.0).max(180.0);
                    ui.allocate_ui_with_layout(
                        vec2(center_w, 52.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.horizontal(|ui| {
                                let controls_w = 34.0 + 14.0 + 28.0 * 2.0 + 24.0;
                                ui.add_space(((center_w - controls_w) * 0.5).max(0.0));
                                if transport_btn(ui, pal, Transport::Prev, false).clicked() {
                                    self.prev_track();
                                }
                                let icon = if self.paused {
                                    Transport::Play
                                } else {
                                    Transport::Pause
                                };
                                if transport_btn(ui, pal, icon, true).clicked() {
                                    self.toggle_play();
                                }
                                if transport_btn(ui, pal, Transport::Next, false).clicked() {
                                    self.next_track(true);
                                }
                            });
                            ui.horizontal(|ui| {
                                let w = (center_w - 96.0).max(50.0);
                                self.progress_row(ui, pal, w);
                            });
                        },
                    );
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), 52.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            if small_btn(ui, pal, "Mini")
                                .on_hover_text("Mini reproductor")
                                .clicked()
                            {
                                self.toggle_mini(ctx);
                            }
                            let lyr = if self.lyrics_open { "Letra ✓" } else { "Letra" };
                            if small_btn(ui, pal, lyr).clicked() {
                                self.lyrics_open = !self.lyrics_open;
                                if self.lyrics_open {
                                    self.queue_open = false;
                                    self.request_lyrics();
                                }
                            }
                            let tmr = if self.sleep_timer.is_some() {
                                "Timer ✓"
                            } else {
                                "Timer"
                            };
                            if small_btn(ui, pal, tmr)
                                .on_hover_text("Temporizador de apagado")
                                .clicked()
                            {
                                self.timer_menu_open = !self.timer_menu_open;
                            }
                            let spd_label = format!("{}×", self.speed);
                            if small_btn(ui, pal, &spd_label)
                                .on_hover_text("Velocidad")
                                .clicked()
                            {
                                self.cycle_speed();
                            }
                            let mut vol = self.volume;
                            ui.spacing_mut().slider_width = 62.0;
                            if ui
                                .add(
                                    egui::Slider::new(&mut vol, 0.0..=100.0)
                                        .show_value(false)
                                        .trailing_fill(true),
                                )
                                .changed()
                            {
                                self.set_volume(vol);
                            }
                            ui.label(RichText::new("Vol").size(11.0).color(pal.muted));
                            let rep = if self.repeat { "Repet ✓" } else { "Repet" };
                            if small_btn(ui, pal, rep).on_hover_text("Repetir").clicked() {
                                self.repeat = !self.repeat;
                                if self.repeat {
                                    self.shuffle = false;
                                }
                            }
                            let shuf = if self.shuffle { "Aleat ✓" } else { "Aleat" };
                            if small_btn(ui, pal, shuf).on_hover_text("Aleatorio").clicked() {
                                self.shuffle = !self.shuffle;
                                if self.shuffle {
                                    self.repeat = false;
                                }
                            }
                        },
                    );
                });
            });
    }

    fn ui_mini(&mut self, ctx: &egui::Context, pal: &Pal) {
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(pal.panel).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                let Some(cur) = self.current.clone() else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Nada reproduciéndose").color(pal.muted));
                        if small_btn(ui, pal, "Completa").clicked() {
                            self.toggle_mini(ctx);
                        }
                    });
                    return;
                };
                self.ensure_cover_for(&cur.id, &cur.file);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                    self.draw_cover_painter(ui.painter(), rect, &Self::cover_key(&cur.id), pal, 8);
                    let info_w = (ui.available_width() - 78.0).max(120.0);
                    ui.allocate_ui_with_layout(
                        vec2(info_w, 40.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            text_block(ui, info_w, 20.0, &cur.title, 13.0, pal.text, true, false);
                            text_block(ui, info_w, 16.0, &cur.artist, 11.5, pal.muted, false, false);
                        },
                    );
                    if small_btn(ui, pal, "Completa").clicked() {
                        self.toggle_mini(ctx);
                    }
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let w = ui.available_width();
                    let cw = 34.0 + 14.0 + 56.0;
                    ui.add_space(((w - cw) * 0.5).max(0.0));
                    if transport_btn(ui, pal, Transport::Prev, false).clicked() {
                        self.prev_track();
                    }
                    let icon = if self.paused {
                        Transport::Play
                    } else {
                        Transport::Pause
                    };
                    if transport_btn(ui, pal, icon, true).clicked() {
                        self.toggle_play();
                    }
                    if transport_btn(ui, pal, Transport::Next, false).clicked() {
                        self.next_track(true);
                    }
                });
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 76.0).max(50.0);
                    self.progress_row(ui, pal, w);
                });
            });
    }

    fn ui_card(&mut self, ui: &mut Ui, pal: &Pal, row: &Row, card_w: f32) {
        self.ensure_cover_for(&row.id, Path::new(""));
        let job = self.active_job_for(&row.id).cloned();
        Frame::NONE
            .fill(pal.panel)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let w = card_w - 16.0;
                ui.vertical(|ui| {
                    ui.set_width(w);
                    let h = (w * 9.0 / 16.0).round();
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                    self.draw_cover_painter(
                        ui.painter(),
                        rect,
                        &Self::cover_key(&row.id),
                        pal,
                        8,
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        let _ = open::that(format!("https://www.youtube.com/watch?v={}", row.id));
                    }
                    if let Some(d) = row.duration {
                        let txt = fmt_time(d);
                        if !txt.is_empty() {
                            let badge = Rect::from_min_size(
                                rect.right_bottom() - vec2(46.0, 22.0),
                                vec2(40.0, 16.0),
                            );
                            ui.painter().rect_filled(
                                badge,
                                CornerRadius::same(5),
                                Color32::from_black_alpha(190),
                            );
                            ui.painter().text(
                                badge.center(),
                                Align2::CENTER_CENTER,
                                txt,
                                FontId::proportional(10.5),
                                Color32::WHITE,
                            );
                        }
                    }
                    ui.add_space(4.0);
                    text_block(ui, w, 36.0, &row.title, 13.0, pal.text, true, true);
                    let artist = if row.artist.is_empty() {
                        "—"
                    } else {
                        &row.artist
                    };
                    text_block(ui, w, 16.0, artist, 11.5, pal.muted, false, false);
                    ui.add_space(4.0);
                    if let Some(j) = job {
                        let status = match j.status {
                            JobStatus::Queued => "En cola…".to_string(),
                            JobStatus::Converting => "Convirtiendo a MP3…".to_string(),
                            _ => format!("{}% {}", j.percent.round(), j.speed),
                        };
                        let (brect, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                        draw_bar(ui.painter(), brect, j.percent / 100.0, pal, None);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(status).size(10.5).color(pal.accent2));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_btn(ui, pal, "Cancelar").clicked() {
                                    if let Some(idx) =
                                        self.jobs.iter().position(|x| x.id == row.id)
                                    {
                                        self.cancel_job(idx);
                                    }
                                }
                            });
                        });
                    } else {
                        ui.horizontal(|ui| {
                            if small_btn(ui, pal, "+ Lista").clicked() {
                                self.open_pl_modal(&row.id, &row.title, &row.artist);
                            }
                            let dl_w = (w - 68.0).max(60.0);
                            if primary_btn_sized(ui, pal, "Descargar MP3", vec2(dl_w, 26.0))
                                .clicked()
                            {
                                self.start_download_row(row);
                            }
                        });
                    }
                });
            });
    }

    fn ui_search(&mut self, ui: &mut Ui, pal: &Pal) {
        ui.horizontal(|ui| {
            let toggle_w = 200.0;
            let btn_w = 80.0;
            let input_w = (ui.available_width() - toggle_w - btn_w - 32.0).max(150.0);
            let resp = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(egui::Id::new("query_input"))
                    .hint_text("Busca una canción, artista o álbum…")
                    .desired_width(input_w),
            );
            if self.focus_search {
                resp.request_focus();
                self.focus_search = false;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.do_search();
            }
            if toggle_chip(ui, pal, "YouTube", self.origin == Origin::Youtube).clicked() {
                self.origin = Origin::Youtube;
            }
            if toggle_chip(ui, pal, "YouTube Music", self.origin == Origin::Music).clicked() {
                self.origin = Origin::Music;
            }
            if primary_btn(ui, pal, "Buscar").clicked() {
                self.do_search();
            }
        });
        ui.add_space(8.0);

        Frame::NONE
            .fill(pal.panel)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(11))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("GUARDAR EN").size(10.5).strong().color(pal.muted));
                    if toggle_chip(ui, pal, "Biblioteca", self.dest_library).clicked() {
                        self.dest_library = true;
                    }
                    if toggle_chip(ui, pal, "Carpeta", !self.dest_library).clicked() {
                        self.dest_library = false;
                    }
                    if small_btn(ui, pal, "Abrir").clicked() {
                        if self.dest_library {
                            let _ = open::that(&self.state.library_dir);
                        } else if !self.outdir.is_empty() {
                            let _ = open::that(&self.outdir);
                        }
                    }
                    if !self.dest_library {
                        if small_btn(ui, pal, "Cambiar").clicked() {
                            self.choose_folder();
                        }
                        text_block(ui, 180.0, 18.0, &self.outdir, 11.0, pal.muted, false, false);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("CALIDAD").size(10.5).strong().color(pal.muted));
                    egui::ComboBox::from_id_salt("quality")
                        .selected_text(QUALITIES[self.quality_idx].1)
                        .width(115.0)
                        .show_ui(ui, |ui| {
                            for i in 0..QUALITIES.len() {
                                ui.selectable_value(&mut self.quality_idx, i, QUALITIES[i].1);
                            }
                        });
                    ui.add_space(8.0);
                    let ck = if self.cookies_enabled {
                        "Cookies ✓"
                    } else {
                        "Cookies"
                    };
                    if small_btn(ui, pal, ck).clicked() {
                        self.import_cookies();
                    }
                    if self.cookies_enabled {
                        if small_btn(ui, pal, "Borrar cookies").clicked() {
                            self.remove_cookies();
                        }
                    }
                });
            });
        ui.add_space(6.0);

        if self.searching {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new("Buscando…").size(12.5).color(pal.muted));
            });
        } else if !self.results_message.is_empty() {
            ui.label(RichText::new(&self.results_message).size(12.5).color(pal.muted));
        }

        if let Some((title, uploader, count)) = self.playlist_bar.clone() {
            ui.add_space(4.0);
            Frame::NONE
                .fill(pal.panel)
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(30, 215, 96, 110),
                ))
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&title).size(14.0).strong().color(pal.text));
                            let sub = if uploader.is_empty() {
                                format!("{count} canciones")
                            } else {
                                format!("{count} canciones · {uploader}")
                            };
                            ui.label(RichText::new(sub).size(11.5).color(pal.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary_btn(ui, pal, "Descargar todo").clicked() {
                                let rows = self.rows.clone();
                                self.start_batch(&rows);
                            }
                        });
                    });
                });
        }

        ui.add_space(8.0);
        if self.rows.is_empty() {
            if !self.searching {
                let msg = if self.results_message.is_empty() {
                    "Escribe el nombre de una canción, artista o álbum y pulsa Buscar.\nTambién puedes pegar un enlace de YouTube o YouTube Music."
                } else {
                    &self.results_message
                };
                empty_box(ui, pal, pal, "Tu buscador de música", msg);
            }
            return;
        }

        let rows = self.rows.clone();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail = ui.available_width();
                let cols = (((avail + 14.0) / (215.0 + 14.0)).floor() as usize).clamp(2, 5);
                let card_w = ((avail - 14.0 * (cols as f32 - 1.0)) / cols as f32).floor();
                for chunk in rows.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        for row in chunk {
                            self.ui_card(ui, pal, row, card_w);
                            ui.add_space(14.0);
                        }
                    });
                    ui.add_space(14.0);
                }
            });
    }

    fn filtered_library(&self) -> Vec<Track> {
        let filter = self.lib_filter.to_lowercase();
        let filter = filter.trim();
        let mut items: Vec<Track> = self
            .lib_items
            .iter()
            .filter(|t| !self.lib_fav_only || t.favorite)
            .filter(|t| {
                filter.is_empty()
                    || t.title.to_lowercase().contains(filter)
                    || t.artist.to_lowercase().contains(filter)
            })
            .cloned()
            .collect();
        match self.lib_sort {
            1 => items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
            2 => items.sort_by(|a, b| {
                let aa = if a.artist.is_empty() { "~" } else { &a.artist };
                let bb = if b.artist.is_empty() { "~" } else { &b.artist };
                aa.to_lowercase()
                    .cmp(&bb.to_lowercase())
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            }),
            3 => items.sort_by(|a, b| {
                b.play_count
                    .cmp(&a.play_count)
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            }),
            _ => items.sort_by(|a, b| b.added_at.cmp(&a.added_at)),
        }
        items
    }

    fn ui_lib_row(&mut self, ui: &mut Ui, pal: &Pal, t: &Track, queue: &[PlayItem], idx: usize) {
        self.ensure_cover_for(&t.id, &t.file);
        Frame::NONE
            .fill(pal.panel)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(11))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                let full_w = ui.available_width();
                ui.horizontal(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::click());
                    self.draw_cover_painter(ui.painter(), rect, &Self::cover_key(&t.id), pal, 8);
                    let c = rect.center();
                    let p = ui.painter();
                    p.circle_filled(
                        c,
                        13.0,
                        if resp.hovered() {
                            pal.accent2
                        } else {
                            Color32::from_rgba_unmultiplied(6, 12, 9, 190)
                        },
                    );
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            c + vec2(-3.0, -4.5),
                            c + vec2(-3.0, 4.5),
                            c + vec2(4.5, 0.0),
                        ],
                        if resp.hovered() {
                            pal.on_accent
                        } else {
                            Color32::WHITE
                        },
                        Stroke::NONE,
                    ));
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        self.play_tracks(queue.to_vec(), idx);
                    }
                    ui.add_space(2.0);
                    let meta_w = 128.0;
                    let actions_w = 200.0;
                    let title_w = (full_w - 46.0 - 12.0 - meta_w - actions_w - 26.0).max(110.0);
                    ui.allocate_ui_with_layout(
                        vec2(title_w, 42.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            text_block(ui, title_w, 20.0, &t.title, 13.0, pal.text, true, false);
                            text_block(ui, title_w, 16.0, &t.artist, 11.5, pal.muted, false, false);
                        },
                    );
                    ui.add_space(4.0);
                    ui.allocate_ui_with_layout(
                        vec2(meta_w, 42.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(fmt_bytes(t.size))
                                    .size(11.0)
                                    .color(pal.muted),
                            );
                            ui.label(
                                RichText::new(fmt_time(t.duration.unwrap_or(0.0)))
                                    .size(11.0)
                                    .color(pal.muted),
                            );
                            if t.play_count > 0 {
                                ui.label(
                                    RichText::new(format!("▶ {}", t.play_count))
                                        .size(11.0)
                                        .color(pal.muted),
                                );
                            }
                        },
                    );
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), 42.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            if danger_btn(ui, pal, "Borrar").clicked() {
                                self.open_remove_library_dialog(&t.id, &t.title);
                            }
                            if small_btn(ui, pal, "+ Lista").clicked() {
                                self.open_pl_modal(&t.id, &t.title, &t.artist);
                            }
                            let fav = if t.favorite { "♥" } else { "♡" };
                            if heart_btn(ui, pal, fav, t.favorite).clicked() {
                                self.toggle_favorite(&t.id);
                            }
                        },
                    );
                });
            });
        ui.add_space(6.0);
    }

    fn ui_library(&mut self, ui: &mut Ui, pal: &Pal) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Tu biblioteca")
                        .size(20.0)
                        .strong()
                        .color(pal.text),
                );
                ui.label(
                    RichText::new("Tu música descargada, lista para reproducir")
                        .size(12.0)
                        .color(pal.muted),
                );
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.lib_filter)
                    .id(egui::Id::new("lib_filter"))
                    .hint_text("Buscar en tu biblioteca…")
                    .desired_width(170.0),
            );
            let sort_names = ["Recientes", "Título A-Z", "Artista A-Z", "Más escuchadas"];
            egui::ComboBox::from_id_salt("lib_sort")
                .selected_text(sort_names[self.lib_sort.min(3)])
                .width(120.0)
                .show_ui(ui, |ui| {
                    for (i, name) in sort_names.iter().enumerate() {
                        ui.selectable_value(&mut self.lib_sort, i, *name);
                    }
                });
            if toggle_chip(ui, pal, "♥ Favoritas", self.lib_fav_only).clicked() {
                self.lib_fav_only = !self.lib_fav_only;
            }
            if toggle_chip(ui, pal, "Por artista", self.lib_group).clicked() {
                self.lib_group = !self.lib_group;
            }
            if small_btn(ui, pal, "Importar MP3").clicked() {
                self.do_import_library();
            }
            if small_btn(ui, pal, "Actualizar").clicked() {
                self.refresh_library();
            }
            if small_btn(ui, pal, "Abrir carpeta").clicked() {
                let _ = open::that(&self.state.library_dir);
            }
        });
        ui.add_space(8.0);

        let tracks = self.filtered_library();
        if tracks.is_empty() {
            if self.lib_items.is_empty()
                && !self.lib_fav_only
                && self.lib_filter.trim().is_empty()
            {
                empty_box(
                    ui,
                    pal,
                    pal,
                    "Aún no hay música",
                    "Descarga canciones desde Buscar (o importa tus MP3) y aparecerán aquí.",
                );
            } else if self.lib_fav_only && !self.lib_items.iter().any(|t| t.favorite) {
                empty_box(
                    ui,
                    pal,
                    pal,
                    "Sin favoritas",
                    "Toca el ♥ en una canción de tu biblioteca.",
                );
            } else {
                empty_box(
                    ui,
                    pal,
                    pal,
                    "Sin resultados",
                    "No hay canciones que coincidan con el filtro.",
                );
            }
            return;
        }
        let queue: Vec<PlayItem> = tracks.iter().map(track_to_play).collect();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.lib_group {
                    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
                    for (i, t) in tracks.iter().enumerate() {
                        let key = if t.artist.trim().is_empty() {
                            "Sin artista".to_string()
                        } else {
                            t.artist.trim().to_string()
                        };
                        if let Some(g) = groups.iter_mut().find(|(k, _)| *k == key) {
                            g.1.push(i);
                        } else {
                            groups.push((key, vec![i]));
                        }
                    }
                    groups.sort_by(|a, b| {
                        if a.0 == "Sin artista" {
                            std::cmp::Ordering::Greater
                        } else if b.0 == "Sin artista" {
                            std::cmp::Ordering::Less
                        } else {
                            a.0.to_lowercase().cmp(&b.0.to_lowercase())
                        }
                    });
                    for (name, idxs) in groups {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&name).size(14.0).strong().color(pal.text));
                            ui.label(
                                RichText::new(format!(
                                    "{} canción{}",
                                    idxs.len(),
                                    if idxs.len() == 1 { "" } else { "es" }
                                ))
                                .size(11.5)
                                .color(pal.muted),
                            );
                        });
                        ui.add_space(2.0);
                        for i in idxs {
                            let t = tracks[i].clone();
                            self.ui_lib_row(ui, pal, &t, &queue, i);
                        }
                        ui.add_space(4.0);
                    }
                } else {
                    for (i, t) in tracks.iter().enumerate() {
                        let t = t.clone();
                        self.ui_lib_row(ui, pal, &t, &queue, i);
                    }
                }
            });
    }

    fn move_playlist_track(&mut self, playlist_id: &str, from: usize, to: usize) {
        let Some(pl) = self.playlists.iter().find(|p| p.id == playlist_id) else {
            return;
        };
        let mut tracks = pl.tracks.clone();
        if from >= tracks.len() || to >= tracks.len() {
            return;
        }
        let moved = tracks.remove(from);
        tracks.insert(to, moved);
        let arr: Vec<Value> = tracks
            .iter()
            .map(|t| {
                json!({ "id": t.id, "title": t.title, "artist": t.artist, "addedAt": util::now_ms() })
            })
            .collect();
        playlists::playlist_set_tracks(&self.state, playlist_id, Value::Array(arr));
        self.refresh_playlists();
    }

    fn ui_playlists(&mut self, ui: &mut Ui, pal: &Pal) {
        let avail_h = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(212.0, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Playlists").size(18.0).strong().color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary_btn(ui, pal, "+ Nueva").clicked() {
                                self.open_new_playlist_dialog();
                            }
                            if small_btn(ui, pal, "Importar").clicked() {
                                self.import_playlist();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if self.playlists.is_empty() {
                        ui.label(
                            RichText::new("Sin listas aún. Crea una con “+ Nueva”.")
                                .size(12.0)
                                .color(pal.muted),
                        );
                    } else {
                        ScrollArea::vertical()
                            .id_salt("pl_nav")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for pl in self.playlists.clone() {
                                    let selected =
                                        self.selected_playlist.as_deref() == Some(pl.id.as_str());
                                    let label = format!("{}  · {}", pl.name, pl.tracks.len());
                                    let resp = ui.add_sized(
                                        [ui.available_width(), 34.0],
                                        egui::Button::new(
                                            RichText::new(label).size(13.0).strong().color(pal.text),
                                        )
                                        .fill(if selected {
                                            pal.accent_soft
                                        } else {
                                            pal.panel
                                        })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if selected { pal.accent } else { pal.border },
                                        ))
                                        .corner_radius(CornerRadius::same(9)),
                                    );
                                    if resp.clicked() {
                                        self.selected_playlist = Some(pl.id.clone());
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                    }
                },
            );
            ui.add_space(10.0);

            let selected = self
                .selected_playlist
                .as_ref()
                .and_then(|sel| self.playlists.iter().find(|p| &p.id == sel).cloned());
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    let Some(pl) = selected else {
                        ui.label(
                            RichText::new("Selecciona una playlist")
                                .size(18.0)
                                .strong()
                                .color(pal.text),
                        );
                        return;
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&pl.name).size(19.0).strong().color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if danger_btn(ui, pal, "Eliminar").clicked() {
                                self.open_delete_playlist_dialog();
                            }
                            if small_btn(ui, pal, "Renombrar").clicked() {
                                self.open_rename_playlist_dialog();
                            }
                            if small_btn(ui, pal, "Exportar").clicked() {
                                self.export_playlist();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if pl.tracks.is_empty() {
                        Frame::NONE
                            .fill(pal.panel)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(16, 26))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("Esta lista está vacía. Añade canciones con “+ Lista” en los resultados o en la biblioteca.")
                                            .size(12.5)
                                            .color(pal.muted),
                                    );
                                });
                            });
                        return;
                    }
                    let mut queue: Vec<PlayItem> = Vec::new();
                    let mut queue_pos: Vec<Option<usize>> = Vec::new();
                    for tr in &pl.tracks {
                        if let Some(t) = self.track_by_id(&tr.id) {
                            queue_pos.push(Some(queue.len()));
                            queue.push(track_to_play(&t));
                        } else {
                            queue_pos.push(None);
                        }
                    }
                    ScrollArea::vertical()
                        .id_salt("pl_tracks")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (i, tr) in pl.tracks.iter().enumerate() {
                                let lib = self.track_by_id(&tr.id);
                                if let Some(t) = &lib {
                                    self.ensure_cover_for(&t.id, &t.file);
                                } else if is_yt_id(&tr.id) {
                                    self.ensure_cover(
                                        format!("yt:{}", tr.id),
                                        CoverSource::Yt(tr.id.clone()),
                                    );
                                }
                                Frame::NONE
                                    .fill(pal.panel)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(11))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        let full_w = ui.available_width();
                                        ui.horizontal(|ui| {
                                            let clickable = lib.is_some();
                                            let (rect, resp) = ui.allocate_exact_size(
                                                vec2(42.0, 42.0),
                                                Sense::click(),
                                            );
                                            self.draw_cover_painter(
                                                ui.painter(),
                                                rect,
                                                &Self::cover_key(&tr.id),
                                                pal,
                                                8,
                                            );
                                            if clickable {
                                                let c = rect.center();
                                                let p = ui.painter();
                                                p.circle_filled(
                                                    c,
                                                    12.0,
                                                    if resp.hovered() {
                                                        pal.accent2
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            6, 12, 9, 190,
                                                        )
                                                    },
                                                );
                                                p.add(egui::Shape::convex_polygon(
                                                    vec![
                                                        c + vec2(-3.0, -4.0),
                                                        c + vec2(-3.0, 4.0),
                                                        c + vec2(4.0, 0.0),
                                                    ],
                                                    if resp.hovered() {
                                                        pal.on_accent
                                                    } else {
                                                        Color32::WHITE
                                                    },
                                                    Stroke::NONE,
                                                ));
                                                if resp.hovered() {
                                                    ui.ctx()
                                                        .set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if resp.clicked() {
                                                    if let Some(qidx) = queue_pos[i] {
                                                        self.play_tracks(queue.clone(), qidx);
                                                    }
                                                }
                                            }
                                            ui.add_space(2.0);
                                            let actions_w = 300.0;
                                            let title_w = (full_w - 42.0 - 12.0 - actions_w - 24.0)
                                                .max(120.0);
                                            ui.allocate_ui_with_layout(
                                                vec2(title_w, 38.0),
                                                Layout::top_down(Align::LEFT),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    text_block(
                                                        ui,
                                                        title_w,
                                                        19.0,
                                                        &tr.title,
                                                        13.0,
                                                        pal.text,
                                                        true,
                                                        false,
                                                    );
                                                    let sub = if lib.is_some() {
                                                        tr.artist.clone()
                                                    } else if tr.artist.is_empty() {
                                                        "No descargada".to_string()
                                                    } else {
                                                        format!("{} · No descargada", tr.artist)
                                                    };
                                                    text_block(
                                                        ui,
                                                        title_w,
                                                        15.0,
                                                        &sub,
                                                        11.5,
                                                        if lib.is_some() {
                                                            pal.muted
                                                        } else {
                                                            pal.warn
                                                        },
                                                        false,
                                                        false,
                                                    );
                                                },
                                            );
                                            ui.allocate_ui_with_layout(
                                                vec2(ui.available_width(), 38.0),
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if small_btn(ui, pal, "Quitar").clicked() {
                                                        playlists::playlist_remove_track(
                                                            &self.state,
                                                            &pl.id,
                                                            &tr.id,
                                                        );
                                                        self.refresh_playlists();
                                                        self.push_toast(
                                                            "Quitado de la lista",
                                                            "ok",
                                                        );
                                                    }
                                                    if i + 1 < pl.tracks.len()
                                                        && small_btn(ui, pal, "Bajar").clicked()
                                                    {
                                                        self.move_playlist_track(&pl.id, i, i + 1);
                                                    }
                                                    if i > 0
                                                        && small_btn(ui, pal, "Subir").clicked()
                                                    {
                                                        self.move_playlist_track(&pl.id, i, i - 1);
                                                    }
                                                    if lib.is_none() {
                                                        if small_btn(ui, pal, "Descargar").clicked()
                                                        {
                                                            let task = self.make_task(
                                                                &tr.id,
                                                                &tr.title,
                                                                &tr.artist,
                                                                None,
                                                                "youtube",
                                                            );
                                                            if self.queue_job(task, false) {
                                                                self.push_toast(
                                                                    "Descarga añadida a la cola",
                                                                    "ok",
                                                                );
                                                            }
                                                        }
                                                    } else if let Some(t) = &lib {
                                                        let fav =
                                                            if t.favorite { "♥" } else { "♡" };
                                                        if heart_btn(ui, pal, fav, t.favorite)
                                                            .clicked()
                                                        {
                                                            self.toggle_favorite(&t.id);
                                                        }
                                                    }
                                                    if small_btn(ui, pal, "+ Lista").clicked() {
                                                        self.open_pl_modal(
                                                            &tr.id, &tr.title, &tr.artist,
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                        });
                },
            );
        });
    }
}

/* ===================== Paneles, modales y bucle principal ===================== */

enum QueueAction {
    Cancel,
    Retry,
    Remove,
}

impl SliverDownApp {
    fn ui_queue_panel(&mut self, ui: &mut Ui, pal: &Pal) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Descargas").size(18.0).strong().color(pal.text));
            let pend = self.pending_jobs();
            if pend > 0 {
                ui.label(
                    RichText::new(format!("{pend} en curso"))
                        .size(11.5)
                        .color(pal.accent2),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if small_btn(ui, pal, "Cerrar").clicked() {
                    self.queue_open = false;
                }
            });
        });
        ui.add_space(4.0);
        if self.jobs.is_empty() {
            empty_box(
                ui,
                pal,
                pal,
                "Sin descargas",
                "Las canciones que descargues aparecerán aquí con su progreso.",
            );
            return;
        }
        if self.jobs.iter().any(|j| !j.status.pending()) {
            if small_btn(ui, pal, "Limpiar terminadas").clicked() {
                self.clear_finished_jobs();
            }
            ui.add_space(4.0);
        }

        let jobs = self.jobs.clone();
        let mut action: Option<(usize, QueueAction)> = None;
        ScrollArea::vertical()
            .id_salt("queue_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, j) in jobs.iter().enumerate() {
                    Frame::NONE
                        .fill(pal.panel)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let w = ui.available_width();
                            text_block(ui, w, 19.0, &j.title, 13.0, pal.text, true, false);
                            if !j.artist.is_empty() {
                                text_block(ui, w, 15.0, &j.artist, 11.5, pal.muted, false, false);
                            }
                            ui.add_space(4.0);
                            match j.status {
                                JobStatus::Queued => {
                                    ui.label(
                                        RichText::new("En cola…").size(11.5).color(pal.muted),
                                    );
                                }
                                JobStatus::Downloading => {
                                    let (brect, _) =
                                        ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                                    draw_bar(ui.painter(), brect, j.percent / 100.0, pal, None);
                                    ui.add_space(2.0);
                                    let sp = if j.speed.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", j.speed)
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "Descargando… {}%{sp}",
                                            j.percent.round()
                                        ))
                                        .size(11.5)
                                        .color(pal.accent2),
                                    );
                                }
                                JobStatus::Converting => {
                                    let (brect, _) =
                                        ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                                    draw_bar(ui.painter(), brect, 1.0, pal, None);
                                    ui.add_space(2.0);
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Spinner::new().size(11.0));
                                        ui.label(
                                            RichText::new("Convirtiendo a MP3 y etiquetando…")
                                                .size(11.5)
                                                .color(pal.accent2),
                                        );
                                    });
                                }
                                JobStatus::Done => {
                                    ui.label(
                                        RichText::new("Listo — guardada como MP3")
                                            .size(11.5)
                                            .color(pal.accent2),
                                    );
                                }
                                JobStatus::Error => {
                                    let first =
                                        j.error.lines().next().unwrap_or("Error").to_string();
                                    ui.add(
                                        Label::new(
                                            RichText::new(first).size(11.5).color(pal.danger),
                                        )
                                        .wrap(),
                                    );
                                }
                                JobStatus::Cancelled => {
                                    ui.label(
                                        RichText::new("Cancelada").size(11.5).color(pal.warn),
                                    );
                                }
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if j.status.active() {
                                    if small_btn(ui, pal, "Cancelar").clicked() {
                                        action = Some((i, QueueAction::Cancel));
                                    }
                                } else if matches!(j.status, JobStatus::Error | JobStatus::Cancelled) {
                                    if small_btn(ui, pal, "Reintentar").clicked() {
                                        action = Some((i, QueueAction::Retry));
                                    }
                                    if small_btn(ui, pal, "Quitar").clicked() {
                                        action = Some((i, QueueAction::Remove));
                                    }
                                } else if j.status == JobStatus::Done {
                                    if small_btn(ui, pal, "Quitar").clicked() {
                                        action = Some((i, QueueAction::Remove));
                                    }
                                    if let Some(f) = &j.file {
                                        if small_btn(ui, pal, "Abrir carpeta").clicked() {
                                            if let Some(parent) = Path::new(f).parent() {
                                                let _ = open::that(parent);
                                            }
                                        }
                                    }
                                }
                            });
                        });
                    ui.add_space(6.0);
                }
            });

        if let Some((i, act)) = action {
            match act {
                QueueAction::Cancel => self.cancel_job(i),
                QueueAction::Retry => self.retry_job(i),
                QueueAction::Remove => self.remove_job(i),
            }
        }
    }

    fn ui_lyrics_panel(&mut self, ui: &mut Ui, pal: &Pal) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Letra").size(18.0).strong().color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if small_btn(ui, pal, "Cerrar").clicked() {
                    self.lyrics_open = false;
                }
                if small_btn(ui, pal, "Recargar").clicked() {
                    self.request_lyrics();
                }
            });
        });
        if let Some(cur) = self.current.clone() {
            ui.label(RichText::new(&cur.title).size(13.0).strong().color(pal.text));
            if !cur.artist.is_empty() {
                ui.label(RichText::new(&cur.artist).size(11.5).color(pal.muted));
            }
        }
        ui.add_space(4.0);

        if self.current.is_none() {
            ui.label(
                RichText::new("Reproduce una canción para ver su letra.")
                    .size(12.5)
                    .color(pal.muted),
            );
            return;
        }
        if self.lyrics.loading {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(
                    RichText::new("Buscando letra…")
                        .size(12.5)
                        .color(pal.muted),
                );
            });
            return;
        }
        if !self.lyrics.error.is_empty() {
            ui.add(
                Label::new(
                    RichText::new(&self.lyrics.error)
                        .size(12.5)
                        .color(pal.muted),
                )
                .wrap(),
            );
            return;
        }

        if !self.lyrics.synced.is_empty() {
            let pos = self.current_pos();
            let synced = self.lyrics.synced.clone();
            let cur_idx = synced
                .iter()
                .rposition(|(t, _)| *t <= pos + 0.2)
                .map(|i| i as i32)
                .unwrap_or(-1);
            let idx_changed = cur_idx != self.last_lyric_idx;
            self.last_lyric_idx = cur_idx;
            let mut seek: Option<f64> = None;
            ScrollArea::vertical()
                .id_salt("lyrics_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(10.0);
                    for (i, (t, line)) in synced.iter().enumerate() {
                        let active = i as i32 == cur_idx;
                        let rt = RichText::new(line)
                            .size(if active { 16.0 } else { 13.5 })
                            .color(if active { pal.accent2 } else { pal.muted });
                        let rt = if active { rt.strong() } else { rt };
                        let resp = ui.add(Label::new(rt).wrap().sense(Sense::click()));
                        if active && idx_changed {
                            resp.scroll_to_me(Some(Align::Center));
                        }
                        if resp.clicked() {
                            seek = Some(*t);
                        }
                        ui.add_space(8.0);
                    }
                    ui.add_space(24.0);
                });
            if let Some(t) = seek {
                self.seek_to(t);
            }
            if !self.lyrics.credit.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(format!("Letra: {}", self.lyrics.credit))
                        .size(10.5)
                        .color(pal.muted),
                );
            }
        } else {
            let plain = self.lyrics.plain.clone();
            ScrollArea::vertical()
                .id_salt("lyrics_plain")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in plain.lines() {
                        ui.add(
                            Label::new(RichText::new(line).size(13.5).color(pal.text)).wrap(),
                        );
                        ui.add_space(3.0);
                    }
                    ui.add_space(20.0);
                });
            if !self.lyrics.credit.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(format!("Letra: {}", self.lyrics.credit))
                        .size(10.5)
                        .color(pal.muted),
                );
            }
        }
    }

    fn ui_timer_menu(&mut self, ctx: &egui::Context, pal: &Pal) {
        if !self.timer_menu_open {
            return;
        }
        let mut chosen: Option<Option<SleepTimer>> = None;
        let has_timer = self.sleep_timer.is_some();
        egui::Area::new(egui::Id::new("timer_menu"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -104.0))
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(pal.panel2)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(210.0);
                        ui.label(
                            RichText::new("Temporizador")
                                .size(13.0)
                                .strong()
                                .color(pal.text),
                        );
                        ui.add_space(4.0);
                        for (label, mins) in [
                            ("5 minutos", 5u64),
                            ("15 minutos", 15),
                            ("30 minutos", 30),
                            ("45 minutos", 45),
                            ("1 hora", 60),
                        ] {
                            let btn = egui::Button::new(
                                RichText::new(label).size(12.5).color(pal.text),
                            )
                            .fill(pal.panel3)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                            if ui.add_sized([ui.available_width(), 28.0], btn).clicked() {
                                chosen = Some(Some(SleepTimer::Minutes(
                                    Instant::now() + Duration::from_secs(mins * 60),
                                )));
                            }
                            ui.add_space(3.0);
                        }
                        let btn = egui::Button::new(
                            RichText::new("Al terminar la canción")
                                .size(12.5)
                                .color(pal.text),
                        )
                        .fill(pal.panel3)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7));
                        if ui.add_sized([ui.available_width(), 28.0], btn).clicked() {
                            chosen = Some(Some(SleepTimer::Track));
                        }
                        if has_timer {
                            ui.add_space(4.0);
                            let btn = egui::Button::new(
                                RichText::new("Cancelar temporizador")
                                    .size(12.5)
                                    .color(pal.warn),
                            )
                            .fill(pal.panel3)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                            if ui.add_sized([ui.available_width(), 28.0], btn).clicked() {
                                chosen = Some(None);
                            }
                        }
                    });
            });
        if let Some(act) = chosen {
            match act {
                Some(timer) => {
                    let text = match &timer {
                        SleepTimer::Minutes(_) => "Temporizador activado".to_string(),
                        SleepTimer::Track => "Se pausará al terminar la canción".to_string(),
                    };
                    self.sleep_timer = Some(timer);
                    self.push_toast(&text, "ok");
                }
                None => {
                    self.sleep_timer = None;
                    self.push_toast("Temporizador cancelado", "ok");
                }
            }
            self.timer_menu_open = false;
        }
    }

    fn ui_playlist_modal(&mut self, ctx: &egui::Context, pal: &Pal) {
        let Some((id, title, artist)) = self.pl_modal.clone() else {
            return;
        };
        let mut add_to: Option<String> = None;
        let mut create = false;
        let mut close = false;
        egui::Window::new("Añadir a playlist")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .min_width(340.0)
            .max_width(340.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(&title).size(13.0).strong().color(pal.text));
                if !artist.is_empty() {
                    ui.label(RichText::new(&artist).size(11.5).color(pal.muted));
                }
                ui.add_space(6.0);
                if self.playlists.is_empty() {
                    ui.label(
                        RichText::new("Aún no tienes playlists. Crea una aquí abajo.")
                            .size(12.0)
                            .color(pal.muted),
                    );
                } else {
                    ScrollArea::vertical()
                        .id_salt("pl_pick")
                        .max_height(180.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for pl in &self.playlists {
                                let has = pl.tracks.iter().any(|t| t.id == id);
                                let label = if has {
                                    format!("{}  ✓", pl.name)
                                } else {
                                    pl.name.clone()
                                };
                                let btn = egui::Button::new(
                                    RichText::new(label).size(12.5).color(pal.text),
                                )
                                .fill(pal.panel2)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(8));
                                if ui
                                    .add_sized([ui.available_width(), 30.0], btn)
                                    .clicked()
                                {
                                    add_to = Some(pl.id.clone());
                                }
                                ui.add_space(3.0);
                            }
                        });
                }
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    RichText::new("O crea una nueva")
                        .size(11.0)
                        .color(pal.muted),
                );
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.pl_new_name)
                            .hint_text("Nombre de la lista")
                            .desired_width(190.0),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        create = true;
                    }
                    if primary_btn(ui, pal, "Crear y añadir").clicked() {
                        create = true;
                    }
                });
                ui.add_space(4.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_btn(ui, pal, "Cancelar").clicked() {
                        close = true;
                    }
                });
            });
        if add_to.is_some() || create || close {
            self.pl_modal = None;
        }
        if let Some(pl_id) = add_to {
            self.playlist_add_current(&pl_id);
        } else if create {
            self.playlist_create_from_modal();
        }
    }

    fn ui_dialog(&mut self, ctx: &egui::Context, pal: &Pal) {
        let Some((title, message, placeholder, confirm_label, danger)) =
            self.dialog.as_ref().map(|d| {
                (
                    d.title.clone(),
                    d.message.clone(),
                    d.placeholder.clone(),
                    d.confirm_label.clone(),
                    d.danger,
                )
            })
        else {
            return;
        };
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        let focus_now = self.dialog_focus;
        self.dialog_focus = false;
        egui::Window::new(&title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .min_width(360.0)
            .max_width(360.0)
            .show(ctx, |ui| {
                if !message.is_empty() {
                    ui.add(
                        Label::new(RichText::new(&message).size(12.5).color(pal.text)).wrap(),
                    );
                    ui.add_space(6.0);
                }
                if let Some(d) = self.dialog.as_mut() {
                    if let Some(input) = d.input.as_mut() {
                        let resp = ui.add(
                            TextEdit::singleline(input)
                                .hint_text(&placeholder)
                                .desired_width(f32::INFINITY),
                        );
                        if focus_now {
                            resp.request_focus();
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            confirm = true;
                        }
                    }
                }
                ui.add_space(4.0);
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if danger_btn(ui, pal, "Cancelar").clicked() {
                        cancel = true;
                    }
                    let fg = if danger { Color32::WHITE } else { pal.on_accent };
                    let ok_btn = egui::Button::new(
                        RichText::new(&confirm_label).size(12.5).color(fg),
                    )
                    .fill(if danger { pal.danger } else { pal.accent })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8));
                    if ui.add(ok_btn).clicked() {
                        confirm = true;
                    }
                });
            });
        if !open {
            cancel = true;
        }
        if confirm {
            self.confirm_dialog();
        } else if cancel {
            self.dialog = None;
        }
    }

    fn ui_settings(&mut self, ctx: &egui::Context, pal: &Pal) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Ajustes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .min_width(430.0)
            .max_width(430.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Apariencia")
                        .size(13.0)
                        .strong()
                        .color(pal.text),
                );
                ui.horizontal(|ui| {
                    if toggle_chip(ui, pal, "Oscuro", self.theme == Theme::Dark).clicked()
                        && self.theme != Theme::Dark
                    {
                        self.toggle_theme();
                    }
                    if toggle_chip(ui, pal, "Claro", self.theme == Theme::Light).clicked()
                        && self.theme != Theme::Light
                    {
                        self.toggle_theme();
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Motor de descargas (yt-dlp)")
                        .size(13.0)
                        .strong()
                        .color(pal.text),
                );
                ui.horizontal(|ui| {
                    let ver = if self.ytdlp_version.is_empty() {
                        "desconocida".to_string()
                    } else {
                        self.ytdlp_version.clone()
                    };
                    ui.label(
                        RichText::new(format!("Versión: {ver}"))
                            .size(12.0)
                            .color(pal.muted),
                    );
                    if self.ytdlp_busy {
                        ui.add(egui::Spinner::new().size(13.0));
                        ui.label(
                            RichText::new("Comprobando…")
                                .size(12.0)
                                .color(pal.muted),
                        );
                    } else if small_btn(ui, pal, "Buscar actualización").clicked() {
                        self.check_ytdlp_update();
                    }
                });
                ui.label(
                    RichText::new("SliverDown revisa y actualiza yt-dlp automáticamente cada día.")
                        .size(11.0)
                        .color(pal.muted),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Carpetas")
                        .size(13.0)
                        .strong()
                        .color(pal.text),
                );
                ui.horizontal(|ui| {
                    if small_btn(ui, pal, "Abrir música").clicked() {
                        let _ = open::that(&self.state.library_dir);
                    }
                    if small_btn(ui, pal, "Abrir datos").clicked() {
                        let _ = open::that(&self.state.data_dir);
                    }
                    if small_btn(ui, pal, "Cambiar carpeta de descargas").clicked() {
                        self.choose_folder();
                    }
                });
                ui.label(
                    RichText::new(format!("Biblioteca: {}", self.state.library_dir.display()))
                        .size(10.5)
                        .color(pal.muted),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Cookies de YouTube")
                        .size(13.0)
                        .strong()
                        .color(pal.text),
                );
                ui.horizontal(|ui| {
                    let st = if self.cookies_enabled {
                        "Activadas"
                    } else {
                        "No configuradas"
                    };
                    ui.label(
                        RichText::new(st).size(12.0).color(if self.cookies_enabled {
                            pal.accent2
                        } else {
                            pal.muted
                        }),
                    );
                    if small_btn(ui, pal, "Importar cookies.txt").clicked() {
                        self.import_cookies();
                    }
                    if self.cookies_enabled && small_btn(ui, pal, "Borrar").clicked() {
                        self.remove_cookies();
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Atajos")
                        .size(13.0)
                        .strong()
                        .color(pal.text),
                );
                for (key, desc) in [
                    ("Espacio", "Reproducir / pausar"),
                    ("← / →", "Retroceder / avanzar 5 segundos"),
                    ("Ctrl + ← / →", "Canción anterior / siguiente"),
                    ("↑ / ↓", "Subir / bajar el volumen"),
                    ("M", "Silenciar / reactivar"),
                    ("Ctrl + F", "Ir a Buscar y enfocar el campo"),
                    ("Ctrl + 1 / 2 / 3", "Buscar / Biblioteca / Playlists"),
                    ("Ctrl + L", "Mostrar u ocultar la letra"),
                    ("Ctrl + J", "Mostrar u ocultar las descargas"),
                    ("Ctrl + M", "Mini reproductor"),
                    ("Esc", "Cerrar menús, modales o paneles"),
                ] {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(130.0, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label(RichText::new(key).size(11.5).strong().color(pal.text));
                            },
                        );
                        ui.label(RichText::new(desc).size(11.5).color(pal.muted));
                    });
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("SliverDown v{}", env!("CARGO_PKG_VERSION")))
                        .size(12.0)
                        .strong()
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(
                        "Reproductor nativo en Rust + egui, sin WebView. Guarda tu música en MP3 con etiquetas y portada.",
                    )
                    .size(11.0)
                    .color(pal.muted),
                );
            });
        if !open {
            self.settings_open = false;
        }
    }

    fn ui_toasts(&mut self, ctx: &egui::Context, pal: &Pal) {
        self.toasts
            .retain(|t| t.created.elapsed() < Duration::from_secs(4));
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_TOP, vec2(-14.0, 14.0))
            .interactable(false)
            .show(ctx, |ui| {
                for t in &self.toasts {
                    let col = match t.kind.as_str() {
                        "err" => pal.danger,
                        "warn" => pal.warn,
                        _ => pal.accent2,
                    };
                    let elapsed = t.created.elapsed().as_secs_f32();
                    let alpha = if elapsed > 3.4 {
                        ((4.0 - elapsed) / 0.6).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let a = |v: u8| ((v as f32) * alpha).round() as u8;
                    Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(
                            pal.panel2.r(),
                            pal.panel2.g(),
                            pal.panel2.b(),
                            a(245),
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a(200)),
                        ))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_max_width(320.0);
                            ui.add(
                                Label::new(
                                    RichText::new(&t.text).size(12.5).color(
                                        Color32::from_rgba_unmultiplied(
                                            pal.text.r(),
                                            pal.text.g(),
                                            pal.text.b(),
                                            a(255),
                                        ),
                                    ),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(6.0);
                }
            });
    }
}

impl eframe::App for SliverDownApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let pal = self.pal;
        apply_style(ctx, self.theme, &pal);
        self.process_events(ctx);

        // Fin de pista: avanza sola a la siguiente (o repite)
        if !self.paused
            && self.current.is_some()
            && self.duration > 0.0
            && self.audio.empty()
            && self.current_pos() >= self.duration - 0.35
        {
            self.on_track_ended();
        }

        // Temporizador por minutos
        let timer_expired = matches!(
            &self.sleep_timer,
            Some(SleepTimer::Minutes(deadline)) if Instant::now() >= *deadline
        );
        if timer_expired {
            self.sleep_timer = None;
            if !self.paused {
                self.pause_playback();
            }
            self.push_toast("Temporizador: música pausada", "ok");
        }

        // Atajos de teclado
        let mut want_focus = false;
        let mut want_view: Option<View> = None;
        let mut toggle_lyrics = false;
        let mut toggle_queue = false;
        let mut toggle_mini_key = false;
        let mut toggle_play = false;
        let mut prev_key = false;
        let mut next_key = false;
        let mut seek_delta = 0.0f64;
        let mut vol_delta = 0.0f32;
        let mut mute_key = false;
        let cmd = egui::Modifiers::COMMAND;
        ctx.input_mut(|i| {
            if i.consume_key(cmd, egui::Key::ArrowLeft) {
                prev_key = true;
            }
            if i.consume_key(cmd, egui::Key::ArrowRight) {
                next_key = true;
            }
            if i.consume_key(cmd, egui::Key::F) {
                want_focus = true;
            }
            if i.consume_key(cmd, egui::Key::Num1) {
                want_view = Some(View::Search);
            }
            if i.consume_key(cmd, egui::Key::Num2) {
                want_view = Some(View::Library);
            }
            if i.consume_key(cmd, egui::Key::Num3) {
                want_view = Some(View::Playlists);
            }
            if i.consume_key(cmd, egui::Key::L) {
                toggle_lyrics = true;
            }
            if i.consume_key(cmd, egui::Key::J) {
                toggle_queue = true;
            }
            if i.consume_key(cmd, egui::Key::M) {
                toggle_mini_key = true;
            }
        });
        if !ctx.wants_keyboard_input() && self.dialog.is_none() && self.pl_modal.is_none() {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Space) {
                    toggle_play = true;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    seek_delta = -5.0;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    seek_delta = 5.0;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    vol_delta = 5.0;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    vol_delta = -5.0;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::M) {
                    mute_key = true;
                }
            });
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.pl_modal.is_some() {
                self.pl_modal = None;
            } else if self.timer_menu_open {
                self.timer_menu_open = false;
            } else if self.settings_open {
                self.settings_open = false;
            } else if self.dialog.is_none() && (self.queue_open || self.lyrics_open) {
                self.queue_open = false;
                self.lyrics_open = false;
            }
        }

        // Controles de reproducción por teclado (funcionan también en mini)
        if seek_delta != 0.0 && self.current.is_some() {
            let t = self.current_pos() + seek_delta;
            self.seek_to(t);
        }
        if vol_delta != 0.0 {
            let v = (self.volume + vol_delta).clamp(0.0, 100.0);
            self.set_volume(v);
        }
        if mute_key {
            self.toggle_mute();
        }
        if prev_key {
            self.prev_track();
        }
        if next_key {
            self.next_track(true);
        }

        if self.mini {
            if toggle_play && self.current.is_some() {
                self.toggle_play();
            }
            if toggle_mini_key {
                self.toggle_mini(ctx);
            }
        } else {
            if want_focus {
                self.view = View::Search;
                self.focus_search = true;
            }
            if let Some(v) = want_view {
                let changed = self.view != v;
                self.view = v;
                if changed {
                    match self.view {
                        View::Library => self.refresh_library(),
                        View::Playlists => self.refresh_playlists(),
                        View::Search => {}
                    }
                }
            }
            if toggle_lyrics && self.current.is_some() {
                self.lyrics_open = !self.lyrics_open;
                if self.lyrics_open {
                    self.queue_open = false;
                    self.timer_menu_open = false;
                    self.request_lyrics();
                }
            }
            if toggle_queue {
                self.queue_open = !self.queue_open;
                if self.queue_open {
                    self.lyrics_open = false;
                    self.timer_menu_open = false;
                }
            }
            if toggle_mini_key {
                self.toggle_mini(ctx);
            }
            if toggle_play && self.current.is_some() {
                self.toggle_play();
            }
        }

        if self.mini {
            self.ui_mini(ctx, &pal);
            self.ui_toasts(ctx, &pal);
        } else {
            self.ui_sidebar(ctx, &pal);
            if self.queue_open {
                egui::SidePanel::right("queue_panel")
                    .exact_width(340.0)
                    .resizable(false)
                    .frame(
                        Frame::NONE
                            .fill(pal.panel)
                            .inner_margin(Margin::same(12))
                            .stroke(Stroke::new(1.0_f32, pal.border_strong)),
                    )
                    .show(ctx, |ui| self.ui_queue_panel(ui, &pal));
            } else if self.lyrics_open {
                egui::SidePanel::right("lyrics_panel")
                    .exact_width(340.0)
                    .resizable(false)
                    .frame(
                        Frame::NONE
                            .fill(pal.panel)
                            .inner_margin(Margin::same(12))
                            .stroke(Stroke::new(1.0_f32, pal.border_strong)),
                    )
                    .show(ctx, |ui| self.ui_lyrics_panel(ui, &pal));
            }
            self.ui_player(ctx, &pal);
            egui::CentralPanel::default()
                .frame(
                    Frame::NONE
                        .fill(pal.bg)
                        .inner_margin(Margin::symmetric(16, 14)),
                )
                .show(ctx, |ui| match self.view {
                    View::Search => self.ui_search(ui, &pal),
                    View::Library => self.ui_library(ui, &pal),
                    View::Playlists => self.ui_playlists(ui, &pal),
                });
            self.ui_timer_menu(ctx, &pal);
            self.ui_playlist_modal(ctx, &pal);
            self.ui_dialog(ctx, &pal);
            self.ui_settings(ctx, &pal);
            self.ui_toasts(ctx, &pal);
        }

        let busy = !self.paused || self.pending_jobs() > 0 || !self.toasts.is_empty();
        ctx.request_repaint_after(Duration::from_millis(if busy { 80 } else { 250 }));
    }
}
