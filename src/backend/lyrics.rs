use serde_json::{json, Value};
use std::path::PathBuf;

use crate::state::AppState;
use crate::tools::run_capture;
use crate::util::value_str;

fn find_ci(hay: &str, needle_lower: &str) -> Option<usize> {
    if needle_lower.is_empty() {
        return Some(0);
    }
    let hb = hay.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.len() > hb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        let mut ok = true;
        for j in 0..nb.len() {
            if hb[i + j].to_ascii_lowercase() != nb[j] {
                ok = false;
                break;
            }
        }
        if ok {
            return Some(i);
        }
    }
    None
}

const TITLE_KEYWORDS: [&str; 9] = [
    "official",
    "lyric",
    "lyrics",
    "audio",
    "video",
    "visualizer",
    "hd",
    "4k",
    "mv",
];

fn strip_bracketed(input: &str, open: char, close: char) -> String {
    let mut s = input.to_string();
    let mut search_from = 0usize;
    loop {
        if search_from >= s.len() {
            break;
        }
        let Some(rel_start) = s[search_from..].find(open) else {
            break;
        };
        let start = search_from + rel_start;
        let after_open = start + open.len_utf8();
        let Some(rel_end) = s[after_open..].find(close) else {
            break;
        };
        let end = after_open + rel_end;
        let inner = s[after_open..end].to_lowercase();
        if TITLE_KEYWORDS.iter().any(|k| inner.contains(k)) {
            let mut ns = String::with_capacity(s.len());
            ns.push_str(&s[..start]);
            ns.push(' ');
            ns.push_str(&s[end + close.len_utf8()..]);
            s = ns;
            search_from = start;
        } else {
            search_from = end + close.len_utf8();
        }
    }
    s
}

fn cut_at_word_feat(input: &str) -> String {
    let bytes = input.as_bytes();
    for keyword in ["featuring", "feat", "ft"] {
        let mut from = 0;
        while let Some(rel) = find_ci(&input[from..], keyword) {
            let idx = from + rel;
            let before_ok = idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric());
            if before_ok {
                let mut after = idx + keyword.len();
                if bytes.get(after) == Some(&b'.') {
                    after += 1;
                }
                if bytes
                    .get(after)
                    .map(|b| b.is_ascii_whitespace())
                    .unwrap_or(false)
                {
                    return input[..idx].to_string();
                }
            }
            from = idx + keyword.len();
            if from >= input.len() {
                break;
            }
        }
    }
    input.to_string()
}

fn strip_trailing_suffix(input: &str) -> String {
    let trimmed = input.trim_end();
    let lower = trimmed.to_lowercase();
    let endings = [
        "official music video",
        "official lyric video",
        "official video",
        "official audio",
        "official lyrics",
        "official lyric",
        "music video",
        "lyric video",
        "lyrics",
        "lyric",
        "visualizer",
        "video",
        "audio",
    ];
    for ending in endings {
        if lower.ends_with(ending) {
            let cut = trimmed.len() - ending.len();
            let before = trimmed[..cut].trim_end();
            for dash in ['-', '–', '—'] {
                if let Some(dpos) = before.rfind(dash) {
                    let prefix = before[..dpos].trim_end();
                    let between = before[dpos + dash.len_utf8()..].trim();
                    if between.is_empty() || between.eq_ignore_ascii_case("official") {
                        return prefix.to_string();
                    }
                }
            }
            if let Some(stripped) = lower.strip_suffix(ending) {
                let _ = stripped;
                let before2 = trimmed[..cut].trim_end();
                if let Some(stripped2) = before2.strip_suffix("official") {
                    let b = stripped2.trim_end();
                    if b.is_empty() {
                        return String::new();
                    }
                }
            }
        }
    }
    trimmed.to_string()
}

pub fn clean_track_title(title: &str) -> String {
    let s = strip_bracketed(title, '(', ')');
    let s = strip_bracketed(&s, '[', ']');
    let s = cut_at_word_feat(&s);
    let s = strip_trailing_suffix(&s);
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn lyrics_candidates(title: &str, artist: &str) -> (Vec<String>, Vec<String>) {
    let full = clean_track_title(title);
    let mut tracks: Vec<String> = Vec::new();
    if !full.is_empty() {
        tracks.push(full.clone());
    }
    let mut artists: Vec<String> = Vec::new();
    let dash_split = [" - ", " – ", " — "]
        .iter()
        .filter_map(|d| full.find(d).map(|i| (i, d.len())))
        .min_by_key(|(i, _)| *i);
    if let Some((idx, dlen)) = dash_split {
        let prefix = full[..idx].trim();
        let rest = full[idx + dlen..].trim();
        if !rest.is_empty() && !tracks.iter().any(|t| t == rest) {
            tracks.push(rest.to_string());
        }
        if !prefix.is_empty() && prefix.chars().count() <= 60 && !artists.iter().any(|a| a == prefix) {
            artists.push(prefix.to_string());
        }
    }
    let mut cut = artist.len();
    if let Some(i) = artist.find(',') {
        cut = cut.min(i);
    }
    if let Some(i) = artist.find('&') {
        cut = cut.min(i);
    }
    if let Some(i) = find_ci(artist, " and ") {
        cut = cut.min(i);
    }
    let first_artist = artist[..cut].trim().to_string();
    if !first_artist.is_empty() && !artists.iter().any(|a| a == &first_artist) {
        artists.insert(0, first_artist);
    }
    (tracks, artists)
}

fn curl_json(url: &str) -> Option<Value> {
    let args: Vec<String> = vec![
        "-fsSL".into(),
        "--max-time".into(),
        "12".into(),
        "-A".into(),
        "SliverDown/1.1.0 (desktop music app)".into(),
        "-H".into(),
        "Accept: application/json".into(),
        url.to_string(),
    ];
    let out = run_capture(&PathBuf::from("curl"), &args, 20_000).ok()?;
    serde_json::from_str::<Value>(out.trim()).ok()
}

fn non_empty_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
}

fn pick_lyrics(results: &[Value], duration: f64) -> Option<Value> {
    let usable: Vec<&Value> = results
        .iter()
        .filter(|r| {
            non_empty_field(r, "syncedLyrics").is_some()
                || non_empty_field(r, "plainLyrics").is_some()
        })
        .collect();
    if usable.is_empty() {
        return None;
    }
    let dist = |r: &Value| -> f64 {
        if duration > 0.0 {
            r.get("duration")
                .and_then(|d| d.as_f64())
                .map(|d| (d - duration).abs())
                .unwrap_or(999.0)
        } else {
            999.0
        }
    };
    let mut best: Option<&Value> = None;
    let mut best_score = f64::NEG_INFINITY;
    for r in &usable {
        let mut score = 0.0;
        if non_empty_field(r, "syncedLyrics").is_some() {
            score += 3.0;
        }
        if non_empty_field(r, "plainLyrics").is_some() {
            score += 1.0;
        }
        score -= (dist(r) / 10.0).min(5.0);
        if score > best_score {
            best_score = score;
            best = Some(r);
        }
    }
    let mut chosen = best?;
    if non_empty_field(chosen, "syncedLyrics").is_none() {
        let mut synced: Vec<&Value> = usable
            .iter()
            .copied()
            .filter(|r| non_empty_field(r, "syncedLyrics").is_some())
            .collect();
        if !synced.is_empty() {
            synced.sort_by(|a, b| {
                dist(a)
                    .partial_cmp(&dist(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            chosen = synced[0];
        }
    }
    Some(json!({
        "synced": non_empty_field(chosen, "syncedLyrics"),
        "plain": non_empty_field(chosen, "plainLyrics"),
        "trackName": non_empty_field(chosen, "trackName").unwrap_or(""),
        "artistName": non_empty_field(chosen, "artistName").unwrap_or(""),
        "duration": chosen.get("duration").cloned().unwrap_or(Value::Null)
    }))
}

pub fn get_lyrics(state: &AppState, item: &Value) -> Value {
    let id = value_str(item, "id");
    let title = value_str(item, "title");
    let artist = value_str(item, "artist");
    let duration = item
        .get("duration")
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(0.0);
    let key = if id.is_empty() {
        format!("{title}|{artist}")
    } else {
        id
    };
    if let Some(cached) = state.lyrics_cache.lock().unwrap().get(&key) {
        return cached.clone();
    }

    let (tracks, artists) = lyrics_candidates(&title, &artist);
    let artist_list: Vec<String> = if artists.is_empty() {
        vec![String::new()]
    } else {
        artists.clone()
    };
    let mut found: Option<Vec<Value>> = None;

    if duration > 0.0 {
        'outer: for t in &tracks {
            for a in &artist_list {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("track_name", t)
                    .append_pair("artist_name", a)
                    .append_pair("duration", &format!("{}", duration.round() as i64));
                let url = format!("https://lrclib.net/api/get?{}", ser.finish());
                if let Some(r) = curl_json(&url) {
                    if non_empty_field(&r, "syncedLyrics").is_some()
                        || non_empty_field(&r, "plainLyrics").is_some()
                    {
                        found = Some(vec![r]);
                        break 'outer;
                    }
                }
            }
        }
    }

    if found.is_none() {
        'outer2: for t in &tracks {
            for a in &artist_list {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("track_name", t);
                if !a.is_empty() {
                    ser.append_pair("artist_name", a);
                }
                let url = format!("https://lrclib.net/api/search?{}", ser.finish());
                if let Some(Value::Array(arr)) = curl_json(&url) {
                    if pick_lyrics(&arr, duration).is_some() {
                        found = Some(arr);
                        break 'outer2;
                    }
                }
            }
        }
    }

    if found.is_none() {
        let last_track = tracks.last().cloned().unwrap_or_else(|| title.clone());
        let first_artist = artists.first().cloned().unwrap_or_default();
        let q = [last_track, first_artist]
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("q", &q);
        let url = format!("https://lrclib.net/api/search?{}", ser.finish());
        if let Some(Value::Array(arr)) = curl_json(&url) {
            found = Some(arr);
        }
    }

    let result = found
        .as_deref()
        .and_then(|arr| pick_lyrics(arr, duration))
        .unwrap_or(Value::Null);
    state
        .lyrics_cache
        .lock()
        .unwrap()
        .insert(key, result.clone());
    result
}
