//! P3GE Audio Subsystem (`p3ge-audio`):
//! - [`EngineSound`]: Harmonic WebAudio engine synthesizer driven by RPM, throttle, and vehicle type
//! - [`SfxPlayer`]: Procedural horn, crash impact, gear shift, and hit SFX
//! - Sample playback (`register_pcm_mono` / `decode_audio_bytes`) & 3D spatial `PannerNode` audio (Faz T6)
//! - [`Radio`]: FM station cycler (`Rock FM`, `Soft FM`, `Gece FM`, `Off`) with custom station lists
//! - [`Voice`]: Web Speech API TTS wrapper with safe no-op fallback

use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use web_sys::{
    AudioBuffer, AudioContext, BiquadFilterNode, BiquadFilterType, DistanceModelType, GainNode,
    OscillatorNode, OscillatorType, PanningModelType,
};

/// 3D world pose of the audio listener (typically matching the active camera).
#[derive(Debug, Clone, Copy)]
pub struct ListenerPose {
    pub pos: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

impl Default for ListenerPose {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        }
    }
}

/// 3D positional playback configuration for [`AudioEngine::play_sample_at`].
#[derive(Debug, Clone, Copy)]
pub struct SpatialParams {
    pub pos: [f32; 3],
    pub ref_distance: f32,
    pub max_distance: f32,
    pub rolloff: f32,
    pub volume: f32,
    pub pitch: f32,
    pub looped: bool,
}

impl Default for SpatialParams {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0, 0.0],
            ref_distance: 2.0,
            max_distance: 60.0,
            rolloff: 1.0,
            volume: 1.0,
            pitch: 1.0,
            looped: false,
        }
    }
}

/// Inverse-distance spatial attenuation curve matching WebAudio's `DistanceModelType::Inverse`.
pub fn compute_spatial_attenuation(
    listener_pos: [f32; 3],
    source_pos: [f32; 3],
    ref_distance: f32,
    max_distance: f32,
    rolloff: f32,
) -> f32 {
    let dx = source_pos[0] - listener_pos[0];
    let dy = source_pos[1] - listener_pos[1];
    let dz = source_pos[2] - listener_pos[2];
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    let ref_d = ref_distance.max(0.01);
    let max_d = max_distance.max(ref_d);
    if d >= max_d {
        return 0.0;
    }
    let clamped = d.max(ref_d);
    let denom = ref_d + rolloff.max(0.0) * (clamped - ref_d);
    (ref_d / denom.max(1e-4)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
struct SampleMeta {
    #[allow(dead_code)]
    sample_rate: u32,
    #[allow(dead_code)]
    frame_count: usize,
}

/// Computed synthesis parameters for one frame of engine audio (testable on host & wasm32).
#[derive(Debug, Clone, Copy, Default)]
pub struct EngineSynthParams {
    pub fundamental_hz: f32,
    pub sub_hz: f32,
    pub filter_hz: f32,
    pub gain: f32,
}

/// Computes harmonic frequencies and lowpass cutoff from engine RPM, throttle, and vehicle class.
pub fn compute_engine_synth(rpm: f32, redline: f32, throttle: f32, quad: bool) -> EngineSynthParams {
    let r = (rpm / redline.max(1000.0)).clamp(0.05, 1.15);
    let base = if quad { 44.0 } else { 36.0 };
    let span = if quad { 145.0 } else { 118.0 };
    let fundamental_hz = base + r * span;
    let sub_hz = fundamental_hz * 0.5;
    let filter_hz = 220.0 + r * 1400.0 + throttle.clamp(0.0, 1.0) * 650.0;
    let gain = 0.045 + r * 0.055 + throttle.clamp(0.0, 1.0) * 0.04;
    EngineSynthParams {
        fundamental_hz,
        sub_hz,
        filter_hz,
        gain,
    }
}

/// Procedural FM Radio station manager matching legacy `engine/audio/radio.js`.
#[derive(Debug, Clone)]
pub struct Radio {
    stations: Vec<String>,
    /// `None` = Off, `Some(i)` = active station index.
    active: Option<usize>,
    pub volume: f32,
}

impl Default for Radio {
    fn default() -> Self {
        Self::new(vec![
            String::from("Rock FM"),
            String::from("Soft FM"),
            String::from("Gece FM"),
        ])
    }
}

impl Radio {
    pub fn new(stations: Vec<String>) -> Self {
        Self {
            stations,
            active: None,
            volume: 0.35,
        }
    }

    pub fn station_name(&self) -> Option<&str> {
        self.active.and_then(|i| self.stations.get(i).map(|s| s.as_str()))
    }

    /// Advances to the next station, cycling through `Off` at the end (matches `radio.js`).
    pub fn next(&mut self) -> Option<&str> {
        if self.stations.is_empty() {
            self.active = None;
            return None;
        }
        self.active = match self.active {
            None => Some(0),
            Some(i) if i + 1 < self.stations.len() => Some(i + 1),
            Some(_) => None,
        };
        self.station_name()
    }

    pub fn stop(&mut self) {
        self.active = None;
    }

    pub fn stations(&self) -> &[String] {
        &self.stations
    }
}

/// Unified P3GE WebAudio engine sound + SFX + FM Radio + TTS controller.
pub struct AudioEngine {
    pub muted: bool,
    pub last_engine: EngineSynthParams,
    pub radio: Radio,
    pub sfx_count: u32,
    pub last_spoken: Option<String>,
    pub listener: ListenerPose,
    pub last_spatial_gain: f32,
    samples_meta: BTreeMap<String, SampleMeta>,
    #[cfg(target_arch = "wasm32")]
    ctx: Option<AudioContext>,
    #[cfg(target_arch = "wasm32")]
    osc_main: Option<OscillatorNode>,
    #[cfg(target_arch = "wasm32")]
    osc_sub: Option<OscillatorNode>,
    #[cfg(target_arch = "wasm32")]
    filter: Option<BiquadFilterNode>,
    #[cfg(target_arch = "wasm32")]
    engine_gain: Option<GainNode>,
    #[cfg(target_arch = "wasm32")]
    buffers: BTreeMap<String, AudioBuffer>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            muted: false,
            last_engine: EngineSynthParams::default(),
            radio: Radio::default(),
            sfx_count: 0,
            last_spoken: None,
            listener: ListenerPose::default(),
            last_spatial_gain: 0.0,
            samples_meta: BTreeMap::new(),
            #[cfg(target_arch = "wasm32")]
            ctx: None,
            #[cfg(target_arch = "wasm32")]
            osc_main: None,
            #[cfg(target_arch = "wasm32")]
            osc_sub: None,
            #[cfg(target_arch = "wasm32")]
            filter: None,
            #[cfg(target_arch = "wasm32")]
            engine_gain: None,
            #[cfg(target_arch = "wasm32")]
            buffers: BTreeMap::new(),
        }
    }

    pub fn sample_count(&self) -> usize {
        self.samples_meta.len()
    }

    pub fn has_sample(&self, name: &str) -> bool {
        self.samples_meta.contains_key(name)
    }

    /// Registers a mono `f32` PCM buffer directly (useful for procedural clips & deterministic tests).
    pub fn register_pcm_mono(&mut self, name: &str, sample_rate: u32, samples: &[f32]) -> bool {
        if samples.is_empty() || sample_rate == 0 {
            return false;
        }
        self.samples_meta.insert(
            name.to_string(),
            SampleMeta {
                sample_rate,
                frame_count: samples.len(),
            },
        );
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(ctx) = &self.ctx {
                if let Ok(buf) = ctx.create_buffer(1, samples.len() as u32, sample_rate as f32) {
                    let _ = buf.copy_to_channel(samples, 0);
                    self.buffers.insert(name.to_string(), buf);
                }
            }
        }
        true
    }

    /// Decodes browser-supported audio bytes (`.ogg`, `.wav`, `.mp3`) via WebAudio `decodeAudioData`.
    #[cfg(target_arch = "wasm32")]
    pub async fn decode_audio_bytes(&mut self, name: &str, encoded: &[u8]) -> Result<(), String> {
        self.unlock();
        let ctx = self
            .ctx
            .as_ref()
            .ok_or_else(|| String::from("AudioContext unavailable"))?;
        let arr = js_sys::Uint8Array::from(encoded);
        let ab = arr.buffer();
        let promise = ctx
            .decode_audio_data(&ab)
            .map_err(|e| format!("decode_audio_data failed: {e:?}"))?;
        let val = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| format!("audio decode rejected: {e:?}"))?;
        let buf = val
            .dyn_into::<AudioBuffer>()
            .map_err(|_| String::from("decoded value is not AudioBuffer"))?;
        self.samples_meta.insert(
            name.to_string(),
            SampleMeta {
                sample_rate: buf.sample_rate() as u32,
                frame_count: buf.length() as usize,
            },
        );
        self.buffers.insert(name.to_string(), buf);
        Ok(())
    }

    /// Updates the 3D audio listener position & orientation (call each frame from active camera).
    pub fn set_listener(&mut self, pose: ListenerPose) {
        self.listener = pose;
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(ctx) = &self.ctx {
                let l = ctx.listener();
                l.set_position(pose.pos[0] as f64, pose.pos[1] as f64, pose.pos[2] as f64);
                l.set_orientation(
                    pose.forward[0] as f64,
                    pose.forward[1] as f64,
                    pose.forward[2] as f64,
                    pose.up[0] as f64,
                    pose.up[1] as f64,
                    pose.up[2] as f64,
                );
            }
        }
    }

    /// Plays a registered sample non-spatially (UI, 2D SFX, music).
    pub fn play_sample(&mut self, name: &str, volume: f32, pitch: f32, looped: bool) -> bool {
        if !self.samples_meta.contains_key(name) {
            return false;
        }
        self.sfx_count += 1;
        #[cfg(target_arch = "wasm32")]
        {
            if !self.muted {
                if let (Some(ctx), Some(buf)) = (&self.ctx, self.buffers.get(name)) {
                    if let (Ok(src), Ok(gn)) = (ctx.create_buffer_source(), ctx.create_gain()) {
                        src.set_buffer(Some(buf));
                        src.set_loop(looped);
                        src.playback_rate().set_value(pitch.clamp(0.25, 4.0));
                        gn.gain().set_value(volume.clamp(0.0, 2.0));
                        let _ = src.connect_with_audio_node(&gn);
                        let _ = gn.connect_with_audio_node(&ctx.destination());
                        let _ = src.start();
                    }
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (volume, pitch, looped);
        true
    }

    /// Plays a registered sample positioned in 3D world space using WebAudio `PannerNode`.
    pub fn play_sample_at(&mut self, name: &str, params: SpatialParams) -> bool {
        if !self.samples_meta.contains_key(name) {
            return false;
        }
        self.sfx_count += 1;
        let att = compute_spatial_attenuation(
            self.listener.pos,
            params.pos,
            params.ref_distance,
            params.max_distance,
            params.rolloff,
        );
        self.last_spatial_gain = (att * params.volume).clamp(0.0, 2.0);
        #[cfg(target_arch = "wasm32")]
        {
            if !self.muted {
                if let (Some(ctx), Some(buf)) = (&self.ctx, self.buffers.get(name)) {
                    if let (Ok(src), Ok(panner), Ok(gn)) = (
                        ctx.create_buffer_source(),
                        ctx.create_panner(),
                        ctx.create_gain(),
                    ) {
                        src.set_buffer(Some(buf));
                        src.set_loop(params.looped);
                        src.playback_rate().set_value(params.pitch.clamp(0.25, 4.0));
                        panner.set_panning_model(PanningModelType::Hrtf);
                        panner.set_distance_model(DistanceModelType::Inverse);
                        panner.set_ref_distance(params.ref_distance.max(0.01) as f64);
                        panner.set_max_distance(params.max_distance.max(1.0) as f64);
                        panner.set_rolloff_factor(params.rolloff.max(0.0) as f64);
                        panner.set_position(params.pos[0] as f64, params.pos[1] as f64, params.pos[2] as f64);
                        gn.gain().set_value(params.volume.clamp(0.0, 2.0));
                        let _ = src.connect_with_audio_node(&panner);
                        let _ = panner.connect_with_audio_node(&gn);
                        let _ = gn.connect_with_audio_node(&ctx.destination());
                        let _ = src.start();
                    }
                }
            }
        }
        true
    }

    /// Lazily initializes WebAudio `AudioContext` on first user gesture (no-op on host).
    pub fn unlock(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            if self.ctx.is_none() {
                if let Ok(ctx) = AudioContext::new() {
                    if let (Ok(o1), Ok(o2), Ok(flt), Ok(gn)) = (
                        ctx.create_oscillator(),
                        ctx.create_oscillator(),
                        ctx.create_biquad_filter(),
                        ctx.create_gain(),
                    ) {
                        o1.set_type(OscillatorType::Sawtooth);
                        o2.set_type(OscillatorType::Triangle);
                        flt.set_type(BiquadFilterType::Lowpass);
                        gn.gain().set_value(0.0);
                        let _ = o1.connect_with_audio_node(&flt);
                        let _ = o2.connect_with_audio_node(&flt);
                        let _ = flt.connect_with_audio_node(&gn);
                        let _ = gn.connect_with_audio_node(&ctx.destination());
                        let _ = o1.start();
                        let _ = o2.start();
                        self.osc_main = Some(o1);
                        self.osc_sub = Some(o2);
                        self.filter = Some(flt);
                        self.engine_gain = Some(gn);
                    }
                    self.ctx = Some(ctx);
                }
            }
            if let Some(ctx) = &self.ctx {
                let _ = ctx.resume();
            }
        }
    }

    /// Updates continuous engine synthesizer from current vehicle telemetry.
    pub fn update_engine(&mut self, rpm: f32, redline: f32, throttle: f32, quad: bool) {
        let p = compute_engine_synth(rpm, redline, throttle, quad);
        self.last_engine = p;

        #[cfg(target_arch = "wasm32")]
        {
            if let (Some(ctx), Some(o1), Some(o2), Some(flt), Some(gn)) = (
                &self.ctx,
                &self.osc_main,
                &self.osc_sub,
                &self.filter,
                &self.engine_gain,
            ) {
                let now = ctx.current_time();
                let target_g = if self.muted { 0.0 } else { p.gain };
                let _ = o1.frequency().set_target_at_time(p.fundamental_hz, now, 0.04);
                let _ = o2.frequency().set_target_at_time(p.sub_hz, now, 0.04);
                let _ = flt.frequency().set_target_at_time(p.filter_hz, now, 0.05);
                let _ = gn.gain().set_target_at_time(target_g, now, 0.05);
            }
        }
    }

    pub fn play_horn(&mut self) {
        self.sfx_count += 1;
        self.play_tone_burst(392.0, 493.88, 0.24, 0.14);
    }

    pub fn play_crash(&mut self, intensity: f32) {
        self.sfx_count += 1;
        let g = (0.12 + intensity.clamp(0.0, 1.0) * 0.16).min(0.28);
        self.play_tone_burst(110.0, 52.0, 0.22, g);
    }

    pub fn play_shift(&mut self) {
        self.sfx_count += 1;
        self.play_tone_burst(220.0, 160.0, 0.07, 0.06);
    }

    pub fn next_radio_station(&mut self) -> Option<&str> {
        let _ = self.radio.next();
        if self.radio.station_name().is_some() {
            self.play_tone_burst(520.0, 660.0, 0.08, 0.05);
        }
        self.radio.station_name()
    }

    /// Speaks a short phrase via browser Web Speech API (`speechSynthesis`) when available.
    pub fn speak(&mut self, text: &str, lang: &str) {
        self.last_spoken = Some(String::from(text));
        #[cfg(target_arch = "wasm32")]
        {
            if self.muted {
                return;
            }
            if let Some(win) = web_sys::window() {
                if let Ok(synth) = win.speech_synthesis() {
                    if let Ok(utt) = web_sys::SpeechSynthesisUtterance::new_with_text(text) {
                        utt.set_lang(lang);
                        utt.set_rate(1.05);
                        synth.speak(&utt);
                    }
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = lang;
    }

    #[allow(unused_variables)]
    fn play_tone_burst(&self, f0: f32, f1: f32, dur: f64, gain_peak: f32) {
        #[cfg(target_arch = "wasm32")]
        {
            if self.muted {
                return;
            }
            let Some(ctx) = &self.ctx else {
                return;
            };
            if let (Ok(osc), Ok(gn)) = (ctx.create_oscillator(), ctx.create_gain()) {
                let now = ctx.current_time();
                osc.set_type(OscillatorType::Triangle);
                osc.frequency().set_value(f0);
                let _ = osc.frequency().exponential_ramp_to_value_at_time(f1.max(20.0), now + dur);
                gn.gain().set_value(gain_peak);
                let _ = gn.gain().exponential_ramp_to_value_at_time(0.001, now + dur);
                let _ = osc.connect_with_audio_node(&gn);
                let _ = gn.connect_with_audio_node(&ctx.destination());
                let _ = osc.start_with_when(now);
                let _ = osc.stop_with_when(now + dur + 0.02);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_cycles_through_stations_and_off() {
        let mut r = Radio::default();
        assert_eq!(r.station_name(), None);
        assert_eq!(r.next(), Some("Rock FM"));
        assert_eq!(r.next(), Some("Soft FM"));
        assert_eq!(r.next(), Some("Gece FM"));
        assert_eq!(r.next(), None);
        assert_eq!(r.next(), Some("Rock FM"));
    }

    #[test]
    fn engine_synth_scales_with_rpm_and_throttle() {
        let idle = compute_engine_synth(1200.0, 8000.0, 0.0, false);
        let full = compute_engine_synth(7500.0, 8000.0, 1.0, false);
        assert!(full.fundamental_hz > idle.fundamental_hz * 2.0);
        assert!(full.filter_hz > idle.filter_hz * 3.0);
        assert!(full.gain > idle.gain);
    }

    #[test]
    fn audio_engine_records_sfx_and_speech_on_host() {
        let mut au = AudioEngine::new();
        au.play_horn();
        au.play_crash(0.8);
        au.speak("Yol açık", "tr-TR");
        assert_eq!(au.sfx_count, 2);
        assert_eq!(au.last_spoken.as_deref(), Some("Yol açık"));
    }

    #[test]
    fn sound_bank_and_3d_spatial_attenuation_work() {
        let mut au = AudioEngine::new();
        assert!(au.register_pcm_mono("ping", 44100, &[0.0, 0.5, -0.5, 0.0]));
        assert_eq!(au.sample_count(), 1);
        assert!(au.has_sample("ping"));
        assert!(!au.play_sample("missing", 1.0, 1.0, false));
        assert!(au.play_sample("ping", 0.8, 1.0, false));

        au.set_listener(ListenerPose {
            pos: [0.0, 1.6, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        });
        assert!(au.play_sample_at(
            "ping",
            SpatialParams {
                pos: [0.0, 1.6, -2.0],
                ref_distance: 2.0,
                max_distance: 50.0,
                rolloff: 1.0,
                volume: 1.0,
                ..Default::default()
            },
        ));
        let near_gain = au.last_spatial_gain;
        assert!(au.play_sample_at(
            "ping",
            SpatialParams {
                pos: [0.0, 1.6, -20.0],
                ref_distance: 2.0,
                max_distance: 50.0,
                rolloff: 1.0,
                volume: 1.0,
                ..Default::default()
            },
        ));
        let far_gain = au.last_spatial_gain;
        assert!(near_gain > 0.95 && far_gain < 0.2 && far_gain > 0.0);
    }
}
