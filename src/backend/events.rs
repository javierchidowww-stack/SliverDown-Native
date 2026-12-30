use serde_json::Value;

#[derive(Debug, Clone)]
pub enum BgEvent {
    Job(Value),
    SearchDone {
        req_id: u64,
        result: Result<Vec<Value>, String>,
    },
    ResolveDone {
        req_id: u64,
        result: Result<Value, String>,
    },
    LyricsDone {
        req_id: u64,
        result: Value,
    },
    YtdlpUpdateDone {
        result: Value,
    },
    YtdlpInfo {
        version: String,
    },
    ImportLibraryDone {
        result: Value,
    },
    FolderChosen(Option<String>),
    CookiesChanged,
    CoverReady {
        key: String,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    PlaylistsDirty {
        select_id: Option<String>,
        message: Option<String>,
    },
    Toast {
        text: String,
        kind: String,
    },
}
