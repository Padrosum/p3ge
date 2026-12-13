//! Closed-loop circuit centerline tracking (`engine/world/track.js`).

use crate::schema::{SpawnData, TrackData};

/// Unit tangent `(tx, tz)` and left normal `(nx, nz)` at a track point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackFrame {
    pub tx: f64,
    pub tz: f64,
    pub nx: f64,
    pub nz: f64,
}

/// Result of projecting a world `(x, z)` point onto the track centerline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackLocation {
    pub index: usize,
    pub prev: usize,
    /// Lateral offset (`+` left of driving tangent).
    pub lateral: f64,
    pub along: f64,
    pub frame: TrackFrame,
    pub px: f64,
    pub pz: f64,
    pub dist: f64,
}

/// Stateful closed-loop track centerline (`engine/world/track.js` `Track`).
#[derive(Debug, Clone)]
pub struct Track {
    pub points: Vec<[f64; 2]>,
    pub half_width: f64,
    pub asphalt: f64,
    pub barrier: f64,
    pub length: f64,
    pub spawn: Option<SpawnData>,
    pub idx: usize,
}

impl Track {
    pub fn from_data(data: TrackData) -> Self {
        let mut length = data.length;
        if length <= 0.0 && data.points.len() >= 2 {
            let n = data.points.len();
            for i in 0..n {
                let a = data.points[i];
                let b = data.points[(i + 1) % n];
                length += (b[0] - a[0]).hypot(b[1] - a[1]);
            }
        }
        let asphalt = data.asphalt.unwrap_or(data.half_width + 1.2);
        let barrier = data.barrier.unwrap_or(data.half_width + 1.6);
        Self {
            points: data.points,
            half_width: data.half_width,
            asphalt,
            barrier,
            length,
            spawn: data.spawn,
            idx: 0,
        }
    }

    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        let data: TrackData = serde_json::from_str(raw)?;
        Ok(Self::from_data(data))
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Unit forward tangent and left normal at vertex `i` (`+left = (tz, -tx)`).
    pub fn frame(&self, i: usize) -> TrackFrame {
        let n = self.points.len();
        if n < 2 {
            return TrackFrame {
                tx: 0.0,
                tz: -1.0,
                nx: -1.0,
                nz: 0.0,
            };
        }
        let a = self.points[(i + n - 1) % n];
        let b = self.points[(i + 1) % n];
        let mut tx = b[0] - a[0];
        let mut tz = b[1] - a[1];
        let l = tx.hypot(tz).max(1e-9);
        tx /= l;
        tz /= l;
        TrackFrame {
            tx,
            tz,
            nx: tz,
            nz: -tx,
        }
    }

    /// Finds the nearest centerline point near the previous index, falling back to full scan beyond 18m.
    pub fn locate(&mut self, x: f64, z: f64) -> TrackLocation {
        let n = self.points.len();
        assert!(n > 0, "Track has no points");

        let mut best = self.idx % n;
        let mut best_d2 = f64::INFINITY;
        for k in -25_isize..=25_isize {
            let i = ((self.idx as isize + k).rem_euclid(n as isize)) as usize;
            let p = self.points[i];
            let d2 = (p[0] - x).powi(2) + (p[1] - z).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                best = i;
            }
        }
        if best_d2 > 18.0 * 18.0 {
            for (i, p) in self.points.iter().enumerate() {
                let d2 = (p[0] - x).powi(2) + (p[1] - z).powi(2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = i;
                }
            }
        }
        let prev = self.idx;
        self.idx = best;
        let p = self.points[best];
        let frame = self.frame(best);
        let dx = x - p[0];
        let dz = z - p[1];
        TrackLocation {
            index: best,
            prev,
            lateral: dx * frame.nx + dz * frame.nz,
            along: dx * frame.tx + dz * frame.tz,
            frame,
            px: p[0],
            pz: p[1],
            dist: best_d2.sqrt(),
        }
    }

    /// Like [`Track::locate`] without mutating `self.idx` (e.g., for camera queries).
    pub fn probe(&self, x: f64, z: f64) -> TrackLocation {
        let mut clone = self.clone();
        clone.locate(x, z)
    }

    /// Resets `idx` to the globally closest point to `(x, z)`.
    pub fn reset(&mut self, x: f64, z: f64) {
        let mut best = 0usize;
        let mut best_d2 = f64::INFINITY;
        for (i, p) in self.points.iter().enumerate() {
            let d2 = (p[0] - x).powi(2) + (p[1] - z).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                best = i;
            }
        }
        self.idx = best;
    }
}
