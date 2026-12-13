//! Runs standardized fixed-step vehicle input tapes and emits JSON trajectories
//! for automated JS (`engine/vehicle/vehicle.js`) vs Rust (`p3ge-vehicle`) parity testing.

use p3ge_vehicle::{GroundSample, Vehicle, VehicleEvent, VehicleInput, VehicleSpec};
use serde::Serialize;

#[derive(Serialize)]
struct StepTrace {
    step: usize,
    x: f64,
    z: f64,
    speed: f64,
    yaw: f64,
    lean: f64,
    pitch: f64,
    rpm: f64,
    gear: u8,
    reverse: bool,
    crashed: bool,
    events: Vec<String>,
}

#[derive(Serialize)]
struct ScenarioOutput {
    name: String,
    steps: Vec<StepTrace>,
}

fn event_tag(ev: &VehicleEvent) -> String {
    match ev {
        VehicleEvent::Shift => String::from("shift"),
        VehicleEvent::Downshift => String::from("downshift"),
        VehicleEvent::Reverse => String::from("reverse"),
        VehicleEvent::Land => String::from("land"),
        VehicleEvent::WheelieEnd { .. } => String::from("wheelie"),
        VehicleEvent::Crash(r) => format!("crash:{r}"),
        VehicleEvent::WallHit => String::from("hit"),
        VehicleEvent::LandingImpulse(_) => String::from("landing_impulse"),
    }
}

fn run_scenario<I, G>(name: &str, spec: VehicleSpec, total_steps: usize, input_fn: I, ground_fn: G) -> ScenarioOutput
where
    I: Fn(usize) -> VehicleInput,
    G: Fn(usize, f64, f64) -> GroundSample,
{
    let mut v = Vehicle::new(spec);
    v.place(0.0, 0.0, 0.0, 0.0);
    let dt = 1.0 / 60.0;
    let mut steps = Vec::with_capacity(total_steps);

    for i in 0..total_steps {
        let inp = input_fn(i);
        v.step(dt, inp, |x, z| ground_fn(i, x, z));
        steps.push(StepTrace {
            step: i,
            x: v.x,
            z: v.z,
            speed: v.speed,
            yaw: v.yaw,
            lean: v.lean,
            pitch: v.pitch,
            rpm: v.rpm,
            gear: v.gear,
            reverse: v.reverse,
            crashed: v.crashed > 0.0,
            events: v.events.iter().map(event_tag).collect(),
        });
    }
    ScenarioOutput {
        name: String::from(name),
        steps,
    }
}

fn main() {
    let flat = |_: usize, _: f64, _: f64| GroundSample::default();

    let scenarios = vec![
        // 1. Chopper full throttle 0 -> top speed (600 steps = 10s)
        run_scenario(
            "chopper_accel_and_gears",
            VehicleSpec::chopper(),
            600,
            |_| VehicleInput { gas: 1.0, ..Default::default() },
            flat,
        ),
        // 2. Chopper slalom steering lean
        run_scenario(
            "chopper_slalom_lean",
            VehicleSpec::chopper(),
            600,
            |i| {
                let steer = if i < 120 {
                    0.0
                } else if i < 240 {
                    0.8
                } else if i < 380 {
                    -0.85
                } else if i < 500 {
                    0.5
                } else {
                    0.0
                };
                VehicleInput { gas: 0.75, steer, ..Default::default() }
            },
            flat,
        ),
        // 3. Chopper wheelie with assist + smooth touchdown
        run_scenario(
            "chopper_wheelie_hold_and_land",
            VehicleSpec::chopper(),
            600,
            |i| VehicleInput {
                gas: if i < 420 { 1.0 } else { 0.0 },
                lift: if (30..270).contains(&i) { 1.0 } else { 0.0 },
                brake: if i >= 480 { 0.7 } else { 0.0 },
                ..Default::default()
            },
            flat,
        ),
        // 4. Chopper unassisted wheelie loop-out crash
        run_scenario(
            "chopper_wheelie_loop_crash",
            {
                let mut s = VehicleSpec::chopper();
                s.assist = false;
                s
            },
            300,
            |_| VehicleInput { gas: 1.0, lift: 1.0, ..Default::default() },
            flat,
        ),
        // 5. Chopper accelerate -> hard brake -> reverse engage -> reverse turn
        run_scenario(
            "chopper_brake_and_reverse",
            VehicleSpec::chopper(),
            600,
            |i| {
                if i < 150 {
                    VehicleInput { gas: 0.9, ..Default::default() }
                } else if i < 360 {
                    VehicleInput { brake: 1.0, ..Default::default() }
                } else if i < 510 {
                    VehicleInput { brake: 1.0, steer: 0.7, ..Default::default() }
                } else {
                    VehicleInput { gas: 0.8, ..Default::default() }
                }
            },
            flat,
        ),
        // 6. ATV quad slalom + uphill grade + rough terrain
        run_scenario(
            "atv_slalom_and_grade",
            VehicleSpec::atv(),
            600,
            |i| {
                let steer = if i < 90 {
                    0.0
                } else if i < 240 {
                    0.9
                } else if i < 420 {
                    -0.9
                } else {
                    0.2
                };
                VehicleInput { gas: 0.95, steer, ..Default::default() }
            },
            |i, _, _| GroundSample {
                height: 0.0,
                grade: if (200..400).contains(&i) { 0.12 } else { 0.0 },
                roughness: if i >= 350 { 1.0 } else { 0.0 },
                grip: 1.0,
            },
        ),
    ];

    println!("{}", serde_json::to_string(&scenarios).expect("serialize traces"));
}
