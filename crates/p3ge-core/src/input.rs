//! Unified keyboard, pointer, wheel, and touch input state with named action bindings.

use std::collections::{BTreeMap, BTreeSet};

/// Tracks live keyboard, pointer, wheel, and virtual touch input across frames.
#[derive(Debug, Default, Clone)]
pub struct InputState {
    keys_down: BTreeSet<String>,
    keys_just_pressed: BTreeSet<String>,
    keys_just_released: BTreeSet<String>,
    pub pointer_pos: [f32; 2],
    pub pointer_delta: [f32; 2],
    pub pointer_buttons: u16,
    pub pointer_locked: bool,
    pub wheel_delta: f32,
    pub touch_move: [f32; 2],
    touch_actions: BTreeSet<String>,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_key_down(&mut self, code: &str) {
        if !self.keys_down.contains(code) {
            self.keys_just_pressed.insert(code.to_string());
        }
        self.keys_down.insert(code.to_string());
    }

    pub fn on_key_up(&mut self, code: &str) {
        if self.keys_down.remove(code) {
            self.keys_just_released.insert(code.to_string());
        }
    }

    pub fn on_pointer_move(&mut self, x: f32, y: f32, dx: f32, dy: f32, buttons: u16) {
        self.pointer_pos = [x, y];
        self.pointer_delta[0] += dx;
        self.pointer_delta[1] += dy;
        self.pointer_buttons = buttons;
    }

    pub fn on_pointer_buttons(&mut self, buttons: u16) {
        self.pointer_buttons = buttons;
    }

    pub fn on_wheel(&mut self, dy: f32) {
        self.wheel_delta += dy;
    }

    pub fn set_touch_move(&mut self, x: f32, y: f32) {
        self.touch_move = [x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)];
    }

    pub fn set_touch_action(&mut self, action: &str, active: bool) {
        if active {
            self.touch_actions.insert(action.to_string());
        } else {
            self.touch_actions.remove(action);
        }
    }

    /// Clears all held keys/buttons (e.g. on window blur) so inputs never stick.
    pub fn clear_held(&mut self) {
        self.keys_down.clear();
        self.touch_actions.clear();
        self.touch_move = [0.0, 0.0];
        self.pointer_buttons = 0;
    }

    /// Resets per-frame deltas and edge triggers after all fixed steps & render finish.
    pub fn end_frame(&mut self) {
        self.keys_just_pressed.clear();
        self.keys_just_released.clear();
        self.pointer_delta = [0.0, 0.0];
        self.wheel_delta = 0.0;
    }

    pub fn is_key_down(&self, code: &str) -> bool {
        self.keys_down.contains(code)
    }

    pub fn is_key_just_pressed(&self, code: &str) -> bool {
        self.keys_just_pressed.contains(code)
    }

    pub fn is_key_just_released(&self, code: &str) -> bool {
        self.keys_just_released.contains(code)
    }

    pub fn is_mouse_down(&self, button_mask: u16) -> bool {
        (self.pointer_buttons & button_mask) != 0
    }
}

/// Maps logical game action names (`"move_forward"`, `"jump"`, etc.) to physical keys/touch inputs.
#[derive(Debug, Clone)]
pub struct ActionMap {
    bindings: BTreeMap<String, Vec<String>>,
}

impl Default for ActionMap {
    fn default() -> Self {
        Self::default_game()
    }
}

impl ActionMap {
    pub fn empty() -> Self {
        Self {
            bindings: BTreeMap::new(),
        }
    }

    pub fn default_game() -> Self {
        let mut m = Self::empty();
        m.bind("move_forward", &["KeyW", "ArrowUp"]);
        m.bind("move_back", &["KeyS", "ArrowDown"]);
        m.bind("move_left", &["KeyA", "ArrowLeft"]);
        m.bind("move_right", &["KeyD", "ArrowRight"]);
        m.bind("jump", &["Space"]);
        m.bind("sprint", &["ShiftLeft", "ShiftRight"]);
        m.bind("interact", &["KeyE", "KeyF"]);
        m.bind("reset", &["KeyR"]);
        m.bind("pause", &["Escape", "KeyP"]);
        m
    }

    pub fn bind(&mut self, action: &str, codes: &[&str]) {
        self.bindings.insert(
            action.to_string(),
            codes.iter().map(|s| (*s).to_string()).collect(),
        );
    }

    pub fn is_down(&self, input: &InputState, action: &str) -> bool {
        if input.touch_actions.contains(action) {
            return true;
        }
        self.bindings
            .get(action)
            .is_some_and(|keys| keys.iter().any(|k| input.is_key_down(k)))
    }

    pub fn is_just_pressed(&self, input: &InputState, action: &str) -> bool {
        self.bindings
            .get(action)
            .is_some_and(|keys| keys.iter().any(|k| input.is_key_just_pressed(k)))
    }

    /// Returns signed `[-1.0, 1.0]` axis from two opposing actions.
    pub fn axis(&self, input: &InputState, neg_action: &str, pos_action: &str) -> f32 {
        let neg = if self.is_down(input, neg_action) { 1.0 } else { 0.0 };
        let pos = if self.is_down(input, pos_action) { 1.0 } else { 0.0 };
        pos - neg
    }

    /// Returns normalized `[x, y]` movement vector combining keyboard actions and `input.touch_move`.
    pub fn move_2d(&self, input: &InputState) -> [f32; 2] {
        let kx = self.axis(input, "move_left", "move_right");
        let ky = self.axis(input, "move_back", "move_forward");
        let mut x = (kx + input.touch_move[0]).clamp(-1.0, 1.0);
        let mut y = (ky + input.touch_move[1]).clamp(-1.0, 1.0);
        let len2 = x * x + y * y;
        if len2 > 1.0 {
            let inv = 1.0 / len2.sqrt();
            x *= inv;
            y *= inv;
        }
        [x, y]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_state_tracks_edges_deltas_and_actions() {
        let mut inp = InputState::new();
        let map = ActionMap::default_game();

        inp.on_key_down("KeyW");
        assert!(map.is_down(&inp, "move_forward"));
        assert!(map.is_just_pressed(&inp, "move_forward"));

        inp.on_pointer_move(100.0, 50.0, 4.0, -2.0, 1);
        inp.on_wheel(120.0);
        assert_eq!(inp.pointer_delta, [4.0, -2.0]);
        assert_eq!(inp.wheel_delta, 120.0);

        // Repeat key_down while held does not retrigger just_pressed
        inp.end_frame();
        inp.on_key_down("KeyW");
        assert!(map.is_down(&inp, "move_forward"));
        assert!(!map.is_just_pressed(&inp, "move_forward"));
        assert_eq!(inp.pointer_delta, [0.0, 0.0]);
        assert_eq!(inp.wheel_delta, 0.0);

        // Touch move combines cleanly & normalizes diagonal
        inp.set_touch_move(1.0, 0.0);
        let mv = map.move_2d(&inp);
        assert!((mv[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert!((mv[1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);

        inp.clear_held();
        assert!(!map.is_down(&inp, "move_forward"));
    }
}
