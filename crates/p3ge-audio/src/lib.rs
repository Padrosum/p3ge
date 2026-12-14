//! P3GE Phase 6 Audio Subsystem (`p3ge-audio`):
//! - [`EngineSound`]: Harmonic WebAudio engine synthesizer driven by RPM, throttle, and vehicle type
//! - [`SfxPlayer`]: Procedural horn, crash impact, gear shift, and hit SFX
//! - [`Radio`]: FM station cycler (`Rock FM`, `Soft FM`, `Gece FM`, `Off`) with custom station lists
//! - [`Voice`]: Web Speech API TTS wrapper with safe no-op fallback

#[cfg(target_arch = "wasm32")]
use web_sys::{AudioContext, BiquadFilterNode, BiquadFilterType, GainNode, OscillatorNode, OscillatorType};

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
        }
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
}
