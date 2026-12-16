//! Parametric dynamic atmosphere & day/night/weather system for P3GE (Faz T5).
//!
//! Default [`AtmosphereConfig::golden_hour()`] reproduces P3GE's original golden-hour look exactly,
//! while [`AtmosphereConfig::from_time_of_day`] and presets (`noon`, `sunset`, `midnight`, `rainy`)
//! drive sky gradients, sun/moon arc, sun radiance, ambient scale, and atmospheric fog live.

use core::f32::consts::TAU;
use p3ge_math::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherKind {
    Clear,
    Overcast,
    Rain,
    Foggy,
}

impl WeatherKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Overcast => "overcast",
            Self::Rain => "rain",
            Self::Foggy => "foggy",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "clear" => Some(Self::Clear),
            "overcast" | "cloudy" => Some(Self::Overcast),
            "rain" | "rainy" => Some(Self::Rain),
            "fog" | "foggy" => Some(Self::Foggy),
            _ => None,
        }
    }
}

/// Complete lighting, sky gradient, and fog parameters passed into `FrameUniforms`.
#[derive(Debug, Clone, Copy)]
pub struct AtmosphereConfig {
    pub time_of_day: f32,
    pub weather: WeatherKind,
    pub sun_dir: Vec3,
    pub sun_color: [f32; 3],
    pub sun_intensity: f32,
    pub sky_zenith: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ambient_scale: f32,
    pub exposure: f32,
    pub fog_density: f32,
}

impl Default for AtmosphereConfig {
    fn default() -> Self {
        Self::golden_hour()
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

impl AtmosphereConfig {
    /// Original P3GE golden-hour atmosphere (exact backward-compatible default).
    pub fn golden_hour() -> Self {
        Self {
            time_of_day: 17.2,
            weather: WeatherKind::Clear,
            sun_dir: Vec3::new(0.62, 0.36, -0.70).normalize(),
            sun_color: [1.24, 0.99, 0.80],
            sun_intensity: 2.85,
            sky_zenith: [0.09, 0.23, 0.48],
            sky_horizon: [0.92, 0.64, 0.44],
            ambient_scale: 1.0,
            exposure: 1.18,
            fog_density: 0.011,
        }
    }

    pub fn noon() -> Self {
        Self::from_time_of_day(12.5, WeatherKind::Clear)
    }

    pub fn sunset() -> Self {
        Self::from_time_of_day(18.6, WeatherKind::Clear)
    }

    pub fn midnight() -> Self {
        Self::from_time_of_day(0.5, WeatherKind::Clear)
    }

    pub fn rainy() -> Self {
        Self::from_time_of_day(14.0, WeatherKind::Rain)
    }

    /// Computes a physically plausible sky, sun/moon direction, lighting & fog state for `hour` in `[0, 24)`.
    pub fn from_time_of_day(hour: f32, weather: WeatherKind) -> Self {
        let h = hour.rem_euclid(24.0);
        // Sun arc: 6:00 sunrise (0 rad), 12:00 zenith (PI/2), 18:00 sunset (PI)
        let angle = ((h - 6.0) / 24.0) * TAU;
        let elev = angle.sin();
        let horiz = angle.cos();

        // Keep light direction above horizon for CSM shadows (moonlight at night)
        let is_day = elev >= -0.05;
        let raw_dir = if is_day {
            Vec3::new(horiz * 0.72, elev.max(0.14), -0.58).normalize()
        } else {
            Vec3::new(-horiz * 0.65, (-elev).max(0.22), 0.55).normalize()
        };

        // Smooth day/twilight/night weights
        let day_t = ((elev + 0.05) / 0.45).clamp(0.0, 1.0);
        let noon_t = ((elev - 0.35) / 0.55).clamp(0.0, 1.0);
        let twilight_t = (1.0 - (elev.abs() / 0.28).clamp(0.0, 1.0)) * (if elev > -0.25 { 1.0 } else { 0.0 });

        let night_zenith = [0.015, 0.028, 0.068];
        let night_horizon = [0.04, 0.065, 0.13];
        let golden_zenith = [0.09, 0.23, 0.48];
        let golden_horizon = [0.92, 0.60, 0.38];
        let noon_zenith = [0.11, 0.32, 0.68];
        let noon_horizon = [0.68, 0.80, 0.92];

        let mut zenith = lerp3(night_zenith, lerp3(golden_zenith, noon_zenith, noon_t), day_t);
        let mut horizon = lerp3(night_horizon, lerp3(golden_horizon, noon_horizon, noon_t), day_t);
        // Warm glow near sunrise/sunset
        horizon = lerp3(horizon, [0.98, 0.50, 0.26], twilight_t * 0.55);

        let night_sun = [0.45, 0.58, 0.85];
        let golden_sun = [1.24, 0.92, 0.68];
        let noon_sun = [1.10, 1.06, 0.98];
        let mut sun_color = lerp3(night_sun, lerp3(golden_sun, noon_sun, noon_t), day_t);
        let mut sun_intensity = 0.55 + day_t * (2.25 + noon_t * 0.55);
        let mut ambient_scale = 0.34 + day_t * 0.72;
        let mut exposure = 1.02 + day_t * 0.16;
        let mut fog_density = 0.011;

        match weather {
            WeatherKind::Clear => {}
            WeatherKind::Overcast => {
                let gray = [0.36 * ambient_scale, 0.40 * ambient_scale, 0.45 * ambient_scale];
                zenith = lerp3(zenith, gray, 0.62);
                horizon = lerp3(horizon, [gray[0] * 1.3, gray[1] * 1.3, gray[2] * 1.35], 0.55);
                sun_color = lerp3(sun_color, [0.90, 0.94, 1.0], 0.5);
                sun_intensity *= 0.55;
                fog_density = 0.016;
            }
            WeatherKind::Rain => {
                let storm = [0.14 * ambient_scale, 0.18 * ambient_scale, 0.24 * ambient_scale];
                zenith = lerp3(zenith, storm, 0.78);
                horizon = lerp3(horizon, [storm[0] * 1.5, storm[1] * 1.55, storm[2] * 1.65], 0.70);
                sun_color = lerp3(sun_color, [0.76, 0.84, 0.96], 0.65);
                sun_intensity *= 0.38;
                ambient_scale *= 0.78;
                exposure *= 0.94;
                fog_density = 0.024;
            }
            WeatherKind::Foggy => {
                let mist = [0.58 * ambient_scale, 0.62 * ambient_scale, 0.66 * ambient_scale];
                zenith = lerp3(zenith, mist, 0.50);
                horizon = lerp3(horizon, mist, 0.75);
                sun_intensity *= 0.60;
                fog_density = 0.032;
            }
        }

        Self {
            time_of_day: h,
            weather,
            sun_dir: raw_dir,
            sun_color,
            sun_intensity,
            sky_zenith: zenith,
            sky_horizon: horizon,
            ambient_scale,
            exposure,
            fog_density,
        }
    }

    /// Advances `time_of_day` by `delta_hours` and recomputes atmosphere parameters.
    pub fn advance_time(&mut self, delta_hours: f32) {
        *self = Self::from_time_of_day(self.time_of_day + delta_hours, self.weather);
    }

    pub fn sky_zenith_uniform(&self) -> [f32; 4] {
        [
            self.sky_zenith[0],
            self.sky_zenith[1],
            self.sky_zenith[2],
            self.ambient_scale,
        ]
    }

    pub fn sky_horizon_uniform(&self) -> [f32; 4] {
        [
            self.sky_horizon[0],
            self.sky_horizon[1],
            self.sky_horizon[2],
            self.time_of_day,
        ]
    }

    pub fn sun_color_uniform(&self) -> [f32; 4] {
        [
            self.sun_color[0],
            self.sun_color[1],
            self.sun_color[2],
            self.sun_intensity,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmosphere_presets_and_day_night_cycle_behave_plausibly() {
        let gh = AtmosphereConfig::golden_hour();
        assert!((gh.fog_density - 0.011).abs() < 1e-5);
        assert!((gh.exposure - 1.18).abs() < 1e-5);

        let noon = AtmosphereConfig::noon();
        let night = AtmosphereConfig::midnight();
        let rain = AtmosphereConfig::rainy();

        assert!(noon.sun_intensity > night.sun_intensity * 3.0);
        assert!(noon.sky_zenith[2] > night.sky_zenith[2] * 3.0);
        assert!(rain.fog_density > noon.fog_density * 1.8);

        let mut dyn_atmo = AtmosphereConfig::noon();
        dyn_atmo.advance_time(12.0);
        assert!(dyn_atmo.time_of_day < 2.0);
        assert!(dyn_atmo.sun_intensity < noon.sun_intensity * 0.5);
    }
}
