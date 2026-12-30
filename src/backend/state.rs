use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub struct JobHandle {
    pub pid: u32,
    pub cancelled: Arc<AtomicBool>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub library_dir: PathBuf,
    pub bundle_dir: PathBuf,
    pub jobs: Mutex<HashMap<String, JobHandle>>,
    pub ytdlp_lock: Mutex<()>,
    pub lyrics_cache: Mutex<HashMap<String, serde_json::Value>>,
}

impl AppState {
    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }
    pub fn cookies_path(&self) -> PathBuf {
        self.data_dir.join("cookies.txt")
    }
    pub fn playlists_path(&self) -> PathBuf {
        self.data_dir.join("playlists.json")
    }
    pub fn index_path(&self) -> PathBuf {
        self.library_dir.join("index.json")
    }
    pub fn cached_ytdlp(&self) -> PathBuf {
        self.data_dir.join("bin").join(crate::backend::tools::exe_name("yt-dlp"))
    }
    pub fn ytdlp_marker(&self) -> PathBuf {
        self.data_dir.join("bin").join(".ytdlp-version")
    }
    pub fn ytdlp_check_marker(&self) -> PathBuf {
        self.data_dir.join("bin").join(".ytdlp-last-check")
    }
}
