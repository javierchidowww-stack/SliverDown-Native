//! Pipeline de audio en Rust puro (sin ffmpeg/ffprobe):
//! decodificar con Symphonia, codificar a MP3 con LAME y escribir etiquetas/portada con id3.

use std::fs::{self, File};
use std::mem::MaybeUninit;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use id3::frame::{Content, Picture, PictureType};
use id3::{Frame, Tag, TagLike, Version};
use mp3lame_encoder::{
    Bitrate, Builder, FlushNoGap, InterleavedPcm, MonoPcm, Quality, VbrMode,
};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::tools::run_capture;

pub struct DecodedAudio {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
    pub channels: u8,
}

fn open_format(
    path: &Path,
) -> Result<Box<dyn symphonia::core::formats::FormatReader>, String> {
    let file = File::open(path).map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Formato de audio no soportado: {e}"))?;
    Ok(probed.format)
}

/// Decodifica cualquier formato soportado (m4a/aac, mp3, ogg/vorbis, flac, wav)
/// a PCM entrelazado i16.
pub fn decode_audio(path: &Path) -> Result<DecodedAudio, String> {
    let mut format = open_format(path)?;
    let track = format
        .default_track()
        .ok_or_else(|| "No se encontró pista de audio".to_string())?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Códec de audio no soportado: {e}"))?;

    let mut samples: Vec<i16> = Vec::new();
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut channels: u8 = 0;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::IoError(_)) => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("Error leyendo audio: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                if spec.rate > 0 {
                    sample_rate = spec.rate;
                }
                let ch = spec.channels.count();
                if ch == 0 || ch > 2 {
                    continue;
                }
                channels = ch as u8;
                let mut buf = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
                buf.copy_interleaved_ref(decoded);
                samples.extend_from_slice(buf.samples());
            }
            Err(SymError::DecodeError(_)) => continue,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("Error decodificando audio: {e}")),
        }
    }

    if samples.is_empty() || channels == 0 || sample_rate == 0 {
        return Err("No se pudo decodificar el audio".into());
    }
    Ok(DecodedAudio {
        samples,
        sample_rate,
        channels,
    })
}

fn append_bytes(out: &mut Vec<u8>, buf: &[MaybeUninit<u8>], n: usize) {
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
    out.extend_from_slice(bytes);
}

/// Codifica PCM a MP3 con LAME (VBR máxima para "0", o CBR para 320K/256K/192K/128K).
pub fn encode_mp3(
    decoded: &DecodedAudio,
    quality: &str,
    out_path: &Path,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let channels = decoded.channels;
    let sample_rate = decoded.sample_rate;

    let mut builder =
        Builder::new().ok_or_else(|| "LAME: no se pudo crear el encoder".to_string())?;
    builder = builder
        .with_num_channels(channels)
        .map_err(|e| format!("LAME canales: {e:?}"))?;
    builder = builder
        .with_sample_rate(sample_rate)
        .map_err(|e| format!("LAME frecuencia {sample_rate}: {e:?}"))?;
    builder = builder
        .with_quality(Quality::Best)
        .map_err(|e| format!("LAME calidad: {e:?}"))?;
    match quality.trim() {
        "320K" => {
            builder = builder
                .with_brate(Bitrate::Kbps320)
                .map_err(|e| format!("LAME bitrate: {e:?}"))?;
        }
        "256K" => {
            builder = builder
                .with_brate(Bitrate::Kbps256)
                .map_err(|e| format!("LAME bitrate: {e:?}"))?;
        }
        "192K" => {
            builder = builder
                .with_brate(Bitrate::Kbps192)
                .map_err(|e| format!("LAME bitrate: {e:?}"))?;
        }
        "128K" => {
            builder = builder
                .with_brate(Bitrate::Kbps128)
                .map_err(|e| format!("LAME bitrate: {e:?}"))?;
        }
        _ => {
            builder = builder
                .with_vbr_mode(VbrMode::Mtrh)
                .map_err(|e| format!("LAME VBR: {e:?}"))?
                .with_vbr_quality(Quality::Best)
                .map_err(|e| format!("LAME VBR calidad: {e:?}"))?
                .with_to_write_vbr_tag(true)
                .map_err(|e| format!("LAME VBR tag: {e:?}"))?;
        }
    }
    let mut encoder = builder.build().map_err(|e| format!("LAME: {e:?}"))?;

    let mut encoded: Vec<u8> = Vec::new();
    let chunk_frames = 1152usize * 8;
    let ch = channels as usize;
    let total_samples = decoded.samples.len();
    let mut idx = 0usize;

    while idx < total_samples {
        if cancelled.load(Ordering::SeqCst) {
            return Err("__cancelled__".into());
        }
        let remaining_frames = (total_samples - idx) / ch;
        if remaining_frames == 0 {
            break;
        }
        let frames = remaining_frames.min(chunk_frames);
        let take = frames * ch;
        let chunk = &decoded.samples[idx..idx + take];
        idx += take;

        let cap = mp3lame_encoder::max_required_buffer_size(take);
        let mut buf: Vec<MaybeUninit<u8>> = vec![MaybeUninit::uninit(); cap];
        let n = if channels == 1 {
            encoder.encode(MonoPcm(chunk), &mut buf)
        } else {
            encoder.encode(InterleavedPcm(chunk), &mut buf)
        }
        .map_err(|e| format!("Error codificando MP3: {e:?}"))?;
        append_bytes(&mut encoded, &buf, n);
    }

    let mut flush_buf: Vec<MaybeUninit<u8>> = vec![MaybeUninit::uninit(); 7200];
    let n = encoder
        .flush::<FlushNoGap>(&mut flush_buf)
        .map_err(|e| format!("Error finalizando MP3: {e:?}"))?;
    append_bytes(&mut encoded, &flush_buf, n);

    let boundary = encoder.id3v2_tag_size();
    let mut final_bytes: Vec<u8>;
    if encoder.lame_tag_size() > 0 && boundary <= encoded.len() {
        let mut lame_buf: Vec<MaybeUninit<u8>> = vec![MaybeUninit::uninit(); 1024];
        if let Some(tag_size) = encoder.lame_tag_encode(&mut lame_buf) {
            let tn = tag_size.get();
            let tag_bytes = unsafe { std::slice::from_raw_parts(lame_buf.as_ptr() as *const u8, tn) };
            final_bytes = Vec::with_capacity(encoded.len() + tn);
            final_bytes.extend_from_slice(&encoded[..boundary]);
            final_bytes.extend_from_slice(tag_bytes);
            final_bytes.extend_from_slice(&encoded[boundary..]);
        } else {
            final_bytes = encoded;
        }
    } else {
        final_bytes = encoded;
    }

    fs::write(out_path, &final_bytes).map_err(|e| format!("No se pudo escribir el MP3: {e}"))?;
    Ok(())
}

/// Descarga la portada (jpg) del video con curl a un archivo temporal y la devuelve en memoria.
pub fn fetch_cover(video_id: &str, tmp_dir: &Path) -> Option<Vec<u8>> {
    if video_id.is_empty() {
        return None;
    }
    let _ = fs::create_dir_all(tmp_dir);
    let tmp = tmp_dir.join(format!(".cover-{video_id}.jpg"));
    let url = format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg");
    let args = vec![
        "-fsSL".to_string(),
        "--max-time".into(),
        "15".into(),
        "-o".into(),
        tmp.to_string_lossy().to_string(),
        url,
    ];
    let ok = run_capture(Path::new("curl"), &args, 20_000).is_ok();
    let bytes = if ok { fs::read(&tmp).ok() } else { None };
    let _ = fs::remove_file(&tmp);
    bytes.filter(|b| !b.is_empty())
}

/// Escribe etiquetas ID3v2.4 (título, artista y portada) al MP3.
pub fn embed_tags(
    path: &Path,
    title: &str,
    artist: &str,
    cover: Option<&[u8]>,
) -> Result<(), String> {
    let mut tag = Tag::new();
    if !title.trim().is_empty() {
        tag.set_title(title.trim());
    }
    if !artist.trim().is_empty() {
        tag.set_artist(artist.trim());
    }
    if let Some(bytes) = cover {
        if !bytes.is_empty() {
            tag.add_frame(Frame::with_content(
                "APIC",
                Content::Picture(Picture {
                    mime_type: "image/jpeg".to_string(),
                    picture_type: PictureType::CoverFront,
                    description: String::new(),
                    data: bytes.to_vec(),
                }),
            ));
        }
    }
    tag.write_to_path(path, Version::Id3v24)
        .map_err(|e| format!("No se pudieron escribir las etiquetas: {e}"))
}

/// Duración (segundos) usando Symphonia: primero metadatos, si no decodificando.
pub fn probe_duration(path: &Path) -> Option<f64> {
    let mut format = open_format(path).ok()?;
    let track = format.default_track()?;
    let track_id = track.id;
    let params_sample_rate = track.codec_params.sample_rate;
    if let (Some(n), Some(rate)) = (track.codec_params.n_frames, params_sample_rate) {
        if rate > 0 && n > 0 {
            return Some(n as f64 / rate as f64);
        }
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;
    let mut frames = 0u64;
    let mut rate = params_sample_rate.unwrap_or(0);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        if let Ok(decoded) = decoder.decode(&packet) {
            let spec = decoded.spec();
            if rate == 0 {
                rate = spec.rate;
            }
            frames += decoded.frames() as u64;
        }
    }
    if rate > 0 && frames > 0 {
        Some(frames as f64 / rate as f64)
    } else {
        None
    }
}

/// Lee título, artista y duración (redondeada) de un archivo de audio.
pub fn read_tags(path: &Path) -> (String, String, Option<u64>) {
    let mut title = String::new();
    let mut artist = String::new();
    if let Ok(tag) = Tag::read_from_path(path) {
        if let Some(t) = tag.title() {
            title = t.trim().to_string();
        }
        if let Some(a) = tag.artist() {
            artist = a.trim().to_string();
        }
    }
    let duration = probe_duration(path).map(|d| d.round() as u64).filter(|d| *d > 0);
    (title, artist, duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_tags_works() {
        let Ok(p) = std::env::var("SLIVERDOWN_TEST_MP3") else {
            return;
        };
        let path = std::path::PathBuf::from(p);
        let (title, artist, duration) = read_tags(&path);
        println!("title={title:?} artist={artist:?} duration={duration:?}");
        assert!(!title.is_empty());
        assert!(duration.unwrap_or(0) > 100);
    }

    #[test]
    fn order_import_compiles() {
        let _ = Ordering::SeqCst;
    }
}
