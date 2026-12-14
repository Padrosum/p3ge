//! Dynamic quality tiers (`low`, `med`, `high`) and EMA frame-time controller for P3GE Phase 5.

/// Graphics quality tier controlling CSM cascades, shadow resolution, grass density, bloom & AO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum QualityTier {
    Low,
    Med,
    High,
}

impl QualityTier {
    pub fn as_str(self) -> &'static str {
        match self {
            QualityTier::Low => "low",
            QualityTier::Med => "med",
            QualityTier::High => "high",
        }
    }

    pub fn from_str_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(QualityTier::Low),
            "med" | "medium" => Some(QualityTier::Med),
            "high" => Some(QualityTier::High),
            _ => None,
        }
    }

    pub fn settings(self) -> QualitySettings {
        match self {
            QualityTier::Low => QualitySettings {
                tier: QualityTier::Low,
                shadow_cascades: 1,
                shadow_resolution: 512,
                bloom_enabled: false,
                ao_enabled: false,
                grass_max_instances: 2048,
                grass_radius: 24.0,
                grass_density: 2.5,
                render_scale: 0.75,
                hdr_enabled: true,
            },
            QualityTier::Med => QualitySettings {
                tier: QualityTier::Med,
                shadow_cascades: 2,
                shadow_resolution: 1024,
                bloom_enabled: true,
                ao_enabled: false,
                grass_max_instances: 8192,
                grass_radius: 36.0,
                grass_density: 4.5,
                render_scale: 0.90,
                hdr_enabled: true,
            },
            QualityTier::High => QualitySettings {
                tier: QualityTier::High,
                shadow_cascades: 3,
                shadow_resolution: 2048,
                bloom_enabled: true,
                ao_enabled: true,
                grass_max_instances: 16384,
                grass_radius: 50.0,
                grass_density: 6.5,
                render_scale: 1.0,
                hdr_enabled: true,
            },
        }
    }
}

/// Concrete GPU rendering parameters derived from a [`QualityTier`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualitySettings {
    pub tier: QualityTier,
    pub shadow_cascades: u32,
    pub shadow_resolution: u32,
    pub bloom_enabled: bool,
    pub ao_enabled: bool,
    pub grass_max_instances: usize,
    pub grass_radius: f32,
    pub grass_density: f32,
    pub render_scale: f32,
    pub hdr_enabled: bool,
}

/// Automatic EMA frame-time quality controller with hysteresis cooldown.
#[derive(Debug, Clone)]
pub struct DynamicQualityController {
    tier: QualityTier,
    auto: bool,
    target_fps: f32,
    ema_ms: f32,
    cooldown_sec: f32,
    samples: u32,
}

impl DynamicQualityController {
    pub fn new(initial: QualityTier, auto: bool, mobile: bool) -> Self {
        let target_fps = if mobile { 35.0 } else { 55.0 };
        Self {
            tier: initial,
            auto,
            target_fps,
            ema_ms: 1000.0 / target_fps,
            cooldown_sec: 2.0,
            samples: 0,
        }
    }

    pub fn tier(&self) -> QualityTier {
        self.tier
    }

    pub fn is_auto(&self) -> bool {
        self.auto
    }

    pub fn settings(&self) -> QualitySettings {
        self.tier.settings()
    }

    pub fn set_manual(&mut self, tier: QualityTier) {
        self.tier = tier;
        self.auto = false;
    }

    pub fn set_auto(&mut self, enabled: bool) {
        self.auto = enabled;
        self.cooldown_sec = 1.5;
    }

    /// Feeds one frame duration in seconds. Returns `Some(new_tier)` if the tier changed.
    pub fn update(&mut self, frame_dt_sec: f32) -> Option<QualityTier> {
        let dt = frame_dt_sec.clamp(0.001, 0.25);
        let ms = dt * 1000.0;
        if self.samples == 0 {
            self.ema_ms = ms;
        } else {
            self.ema_ms += (ms - self.ema_ms) * 0.08;
        }
        self.samples = self.samples.saturating_add(1);

        if !self.auto {
            return None;
        }
        self.cooldown_sec = (self.cooldown_sec - dt).max(0.0);
        if self.cooldown_sec > 0.0 || self.samples < 20 {
            return None;
        }

        let budget_ms = 1000.0 / self.target_fps;
        let prev = self.tier;
        if self.ema_ms > budget_ms * 1.28 {
            self.tier = match self.tier {
                QualityTier::High => QualityTier::Med,
                QualityTier::Med => QualityTier::Low,
                QualityTier::Low => QualityTier::Low,
            };
        } else if self.ema_ms < budget_ms * 0.72 {
            self.tier = match self.tier {
                QualityTier::Low => QualityTier::Med,
                QualityTier::Med => QualityTier::High,
                QualityTier::High => QualityTier::High,
            };
        }

        if self.tier != prev {
            self.cooldown_sec = 3.0;
            Some(self.tier)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_tiers_match_spec() {
        let lo = QualityTier::Low.settings();
        let md = QualityTier::Med.settings();
        let hi = QualityTier::High.settings();
        assert_eq!(lo.shadow_cascades, 1);
        assert_eq!(lo.shadow_resolution, 512);
        assert!(!lo.bloom_enabled && !lo.ao_enabled);

        assert_eq!(md.shadow_cascades, 2);
        assert_eq!(md.shadow_resolution, 1024);
        assert!(md.bloom_enabled && !md.ao_enabled);

        assert_eq!(hi.shadow_cascades, 3);
        assert_eq!(hi.shadow_resolution, 2048);
        assert!(hi.bloom_enabled && hi.ao_enabled);
    }

    #[test]
    fn dynamic_controller_downshifts_and_upshifts() {
        let mut ctrl = DynamicQualityController::new(QualityTier::High, true, false);
        let mut downshifted = false;
        for _ in 0..120 {
            if let Some(t) = ctrl.update(1.0 / 25.0) {
                if t == QualityTier::Med {
                    downshifted = true;
                    break;
                }
            }
        }
        assert!(downshifted, "expected auto controller to downshift from High to Med under 25 FPS");

        let mut upshifted = false;
        for _ in 0..300 {
            if let Some(t) = ctrl.update(1.0 / 90.0) {
                if t == QualityTier::High {
                    upshifted = true;
                    break;
                }
            }
        }
        assert!(upshifted, "expected auto controller to upshift back to High at 90 FPS");
    }
}
