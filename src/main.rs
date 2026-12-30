#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod backend;

pub use backend::{events, library, lyrics, media, playlists, state, tools, util};

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use events::BgEvent;
use state::AppState;
use tools::{DownloadRequest, YTDLP_CHECK_INTERVAL_MS};

fn resolve_data_dir() -> PathBuf {
    if let Ok(d) = env::var("SLIVERDOWN_DATA_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    if let Ok(appdata) = env::var("APPDATA") {
        return PathBuf::from(appdata).join("SliverDown");
    }
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".into())).join(".sliverdown")
}

fn resolve_bundle_dir() -> PathBuf {
    if let Ok(d) = env::var("SLIVERDOWN_BIN_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let exe = tools::exe_name("yt-dlp");
    let candidates = [
        exe_dir.clone(),
        exe_dir.join("../../../../sliverdown/bin/win"),
        exe_dir.join("../../../sliverdown/bin/win"),
        exe_dir.join("../../sliverdown/bin/win"),
        exe_dir.join("../sliverdown/bin/win"),
    ];
    for c in candidates {
        if c.join(&exe).is_file() {
            return c;
        }
    }
    exe_dir
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded_ui = false;
    if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".to_string(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        loaded_ui = true;
    }
    if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts.font_data.insert(
            "seguisym".to_string(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        if loaded_ui {
            list.insert(0, "segoe".to_string());
        }
        if fonts.font_data.contains_key("seguisym") {
            list.push("seguisym".to_string());
        }
    }
    ctx.set_fonts(fonts);
}

fn app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() {
    let data_dir = resolve_data_dir();
    let library_dir = data_dir.join("music");
    let _ = fs::create_dir_all(&library_dir);
    let bundle_dir = resolve_bundle_dir();

    let state = Arc::new(AppState {
        data_dir,
        library_dir,
        bundle_dir,
        jobs: Mutex::new(HashMap::new()),
        ytdlp_lock: Mutex::new(()),
        lyrics_cache: Mutex::new(HashMap::new()),
    });

    let (tx, rx) = mpsc::channel::<BgEvent>();
    let (task_tx, task_rx) = mpsc::channel::<app::DownloadTask>();
    let task_rx = Arc::new(Mutex::new(task_rx));
    let cancelled_ids: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));

    // Dos workers de descarga en paralelo (toda descarga pasa por aquí)
    for _ in 0..2 {
        let rx_q = task_rx.clone();
        let st = state.clone();
        let txc = tx.clone();
        let cancel_set = cancelled_ids.clone();
        thread::spawn(move || loop {
            let msg = {
                let guard = rx_q.lock().unwrap();
                guard.try_recv()
            };
            match msg {
                Ok(task) => {
                    let skip = cancel_set.lock().unwrap().remove(&task.id);
                    if skip {
                        let _ = txc.send(BgEvent::Job(
                            serde_json::json!({ "id": task.id, "type": "cancelled" }),
                        ));
                        continue;
                    }
                    let meta = serde_json::json!({
                        "title": task.title,
                        "artist": task.artist,
                        "duration": task.duration,
                        "source": task.source
                    });
                    let res = tools::start_download(
                        st.clone(),
                        txc.clone(),
                        DownloadRequest {
                            id: task.id.clone(),
                            outdir: task.outdir,
                            quality: task.quality,
                            to_library: task.to_library,
                            meta,
                        },
                    );
                    if res.get("status").and_then(|v| v.as_str()) == Some("busy") {
                        let _ = txc.send(BgEvent::Job(serde_json::json!({
                            "id": task.id,
                            "type": "error",
                            "message": "Ya hay una descarga activa de esta canción"
                        })));
                    }
                }
                Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(20)),
                Err(TryRecvError::Disconnected) => break,
            }
        });
    }

    // Chequeo diario de yt-dlp en segundo plano
    {
        let st = state.clone();
        let txc = tx.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(8));
            let marker = st.ytdlp_check_marker();
            let last: u64 = fs::read_to_string(&marker)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            if last > 0 && util::now_ms().saturating_sub(last) < YTDLP_CHECK_INTERVAL_MS {
                return;
            }
            let res = tools::maybe_update_ytdlp(&st);
            if res.get("updated").and_then(|v| v.as_bool()) == Some(true) {
                let ver = res
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let _ = txc.send(BgEvent::Toast {
                    text: format!("yt-dlp actualizado a {ver}"),
                    kind: "ok".into(),
                });
            }
        });
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([760.0, 560.0])
        .with_title("SliverDown")
        .with_app_id("com.sliverdown.desktop");
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let tx_for_app = tx.clone();
    let res = eframe::run_native(
        "SliverDown",
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::SliverDownApp::new(
                cc,
                state,
                tx_for_app,
                rx,
                task_tx,
                cancelled_ids,
            )))
        }),
    );
    if let Err(e) = res {
        eprintln!("Error al iniciar SliverDown: {e}");
    }
}
