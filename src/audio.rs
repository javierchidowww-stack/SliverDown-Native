use std::fs::File;
use std::path::Path;
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use symphonia::core::audio::{AudioBufferRef, SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

const MAX_DECODE_RETRIES: usize = 3;

/// Fuente de audio propia sobre Symphonia.
///
/// rodio 0.20 no llama a `decoder.reset()` después de `format.seek`: el
/// "bit reservoir" del MP3 (bytes de frames anteriores que el siguiente frame
/// reutiliza) se mezclaba con el de la posición anterior y sonaba un crujido
/// tipo robot al saltar de minuto. Aquí reseteamos el decodificador en cada
/// seek, así que el salto es limpio.
struct LocalSource {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    spec: SignalSpec,
    samples: Vec<i16>,
    pos: usize,
    total_duration: Option<Duration>,
}

fn interleaved_i16(decoded: AudioBufferRef<'_>) -> (SignalSpec, Vec<i16>) {
    let spec = *decoded.spec();
    let mut buf = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
    buf.copy_interleaved_ref(decoded);
    (spec, buf.samples().to_vec())
}

impl LocalSource {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("No se pudo abrir el archivo: {e}"))?;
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
        let mut format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| "No hay pistas de audio compatibles".to_string())?;
        let track_id = track.id;
        let params = track.codec_params.clone();
        let mut decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| format!("Códec de audio no soportado: {e}"))?;
        let total_duration = params.time_base.zip(params.n_frames).map(|(base, frames)| {
            let t = base.calc_time(frames);
            Duration::from_secs_f64(t.seconds as f64 + t.frac)
        });

        // Decodificamos el primer paquete para conocer el formato real (canales/frecuencia).
        let mut retries = 0usize;
        let (spec, samples) = loop {
            let packet = format
                .next_packet()
                .map_err(|e| format!("No se pudo leer el audio: {e}"))?;
            if packet.track_id() != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(decoded) => break interleaved_i16(decoded),
                Err(SymError::DecodeError(_)) => {
                    retries += 1;
                    if retries > MAX_DECODE_RETRIES {
                        return Err("No se pudo decodificar el audio".into());
                    }
                }
                Err(e) => return Err(format!("No se pudo decodificar el audio: {e}")),
            }
        };

        Ok(Self {
            format,
            decoder,
            track_id,
            spec,
            samples,
            pos: 0,
            total_duration,
        })
    }

    /// Lee y decodifica el siguiente paquete válido de la pista (None = fin del audio).
    fn next_decoded(&mut self) -> Option<(SignalSpec, Vec<i16>)> {
        let mut retries = 0usize;
        loop {
            let packet = self.format.next_packet().ok()?;
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => return Some(interleaved_i16(decoded)),
                Err(SymError::DecodeError(_)) => {
                    retries += 1;
                    if retries > MAX_DECODE_RETRIES {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
    }

    fn decode_next(&mut self) -> bool {
        match self.next_decoded() {
            Some((spec, samples)) => {
                self.spec = spec;
                self.samples = samples;
                self.pos = 0;
                true
            }
            None => false,
        }
    }
}

impl Iterator for LocalSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        loop {
            if self.pos < self.samples.len() {
                let sample = self.samples[self.pos];
                self.pos += 1;
                return Some(sample);
            }
            if !self.decode_next() {
                return None;
            }
        }
    }
}

impl Source for LocalSource {
    fn current_frame_len(&self) -> Option<usize> {
        if self.samples.is_empty() {
            None
        } else {
            Some(self.samples.len())
        }
    }

    fn channels(&self) -> u16 {
        self.spec.channels.count() as u16
    }

    fn sample_rate(&self) -> u32 {
        self.spec.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        // Al final exacto algunos decodificadores no pueden buscar: retrocedemos un pelín.
        let time = match self.total_duration {
            Some(dur) if dur.saturating_sub(pos).as_millis() < 1 => {
                Time::from((dur.as_secs_f64() - 0.05).max(0.0))
            }
            _ => Time::from(pos.as_secs_f64()),
        };
        let seeked = self
            .format
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: None })
            .map_err(|_| {
                let err: Box<dyn std::error::Error + Send> =
                    Box::new(std::io::Error::other("no se pudo buscar la posición"));
                SeekError::Other(err)
            })?;

        // Lo importante: limpiar el estado interno del decodificador (bit reservoir del MP3).
        self.decoder.reset();

        let mut to_skip = seeked.required_ts.saturating_sub(seeked.actual_ts) as usize;
        self.samples.clear();
        self.pos = 0;
        loop {
            let Some((spec, samples)) = self.next_decoded() else {
                // No queda audio desde esa posición: la fuente termina.
                return Ok(());
            };
            let ch = spec.channels.count().max(1);
            let frames = samples.len() / ch;
            if frames > to_skip {
                self.spec = spec;
                self.samples = samples;
                self.pos = to_skip * ch;
                return Ok(());
            }
            to_skip -= frames;
        }
    }
}

pub struct AudioEngine {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
}

impl AudioEngine {
    pub fn new() -> Self {
        match OutputStream::try_default() {
            Ok((stream, handle)) => Self {
                _stream: Some(stream),
                handle: Some(handle),
                sink: None,
            },
            Err(_) => Self {
                _stream: None,
                handle: None,
                sink: None,
            },
        }
    }

    pub fn available(&self) -> bool {
        self.handle.is_some()
    }

    pub fn play_file(&mut self, path: &Path, volume: f32, speed: f32) -> Result<(), String> {
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| "No hay dispositivo de audio disponible".to_string())?;
        let source = LocalSource::open(path)?;
        let sink = Sink::try_new(handle).map_err(|e| format!("No se pudo crear el reproductor: {e}"))?;
        sink.set_volume(volume);
        sink.set_speed(speed);
        sink.append(source);
        sink.play();
        self.sink = Some(sink);
        Ok(())
    }

    pub fn pause(&self) {
        if let Some(s) = &self.sink {
            s.pause();
        }
    }

    pub fn resume(&self) {
        if let Some(s) = &self.sink {
            s.play();
        }
    }

    pub fn stop(&self) {
        if let Some(s) = &self.sink {
            s.stop();
        }
    }

    pub fn set_volume(&self, volume: f32) {
        if let Some(s) = &self.sink {
            s.set_volume(volume);
        }
    }

    pub fn set_speed(&self, speed: f32) {
        if let Some(s) = &self.sink {
            s.set_speed(speed);
        }
    }

    pub fn seek(&self, secs: f64) {
        if let Some(s) = &self.sink {
            let _ = s.try_seek(Duration::from_secs_f64(secs.max(0.0)));
        }
    }

    pub fn is_paused(&self) -> bool {
        self.sink.as_ref().map(|s| s.is_paused()).unwrap_or(true)
    }

    pub fn empty(&self) -> bool {
        self.sink.as_ref().map(|s| s.empty()).unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(src: &mut LocalSource, n: usize) -> Vec<i16> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match src.next() {
                Some(s) => out.push(s),
                None => break,
            }
        }
        out
    }

    /// Decodifica secuencialmente desde el inicio hasta `secs` (sin seek) y devuelve
    /// `n` muestras a partir de ahí.
    fn sequential_at(src: &mut LocalSource, secs: f64, n: usize) -> Vec<i16> {
        let rate = src.sample_rate() as f64;
        let ch = src.channels() as usize;
        let frames = (secs * rate).round() as usize;
        for _ in 0..frames * ch {
            if src.next().is_none() {
                break;
            }
        }
        collect(src, n)
    }

    /// Verifica que tras `try_seek` el audio decodificado sea idéntico al decodificado
    /// secuencialmente (o sea: que el bit reservoir del MP3 no ensucie el salto).
    #[test]
    fn seek_matches_sequential() {
        let Ok(p) = std::env::var("SLIVERDOWN_TEST_MP3") else {
            return;
        };
        let path = std::path::PathBuf::from(p);
        let probe = LocalSource::open(&path).unwrap();
        let total = probe.total_duration().map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let rate = probe.sample_rate() as f64;
        let ch = probe.channels() as usize;
        println!("duracion: {total:.2}s  rate={rate} ch={ch}");

        for &secs in &[5.0_f64, 60.0, 125.0] {
            if secs + 1.0 > total {
                continue;
            }
            let n = 16000usize;
            let mut seq_src = LocalSource::open(&path).unwrap();
            let seq = sequential_at(&mut seq_src, secs, n);
            let mut seek_src = LocalSource::open(&path).unwrap();
            seek_src.try_seek(Duration::from_secs_f64(secs)).unwrap();
            let got = collect(&mut seek_src, n);
            assert_eq!(seq.len(), got.len(), "longitud distinta en {secs}s");

            let win = 8000usize;
            let mut found = None;
            let mut start = 0usize;
            while start + win <= got.len() {
                if got[start..start + win] == seq[start..start + win] {
                    found = Some(start);
                    break;
                }
                start += ch.max(1);
            }
            match found {
                Some(s) => println!(
                    "seek {secs:>5.1}s: ok, coincide con el decodificado secuencial desde la muestra {s} ({:.1} ms tras el salto)",
                    s as f64 / (rate * ch as f64) * 1000.0
                ),
                None => {
                    let first = (0..got.len()).find(|&i| got[i] != seq[i]);
                    panic!(
                        "seek {secs}s: no coincide (primera diferencia en muestra {:?})",
                        first
                    );
                }
            }
        }
    }
}
