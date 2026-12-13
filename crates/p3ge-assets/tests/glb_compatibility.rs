use p3ge_assets::{
    load_glb_bytes, validate_vehicle_asset, MetadataConvention, VehicleKind,
};
use std::path::PathBuf;

fn repo_asset(rel: &str) -> Vec<u8> {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("../..");
    p.push(rel);
    std::fs::read(&p).unwrap_or_else(|e| panic!("failed reading {}: {e}", p.display()))
}

#[test]
fn chopper_glb_matches_p3ge_contract() {
    let bytes = repo_asset("examples/drive/assets/chopper.glb");
    let glb = load_glb_bytes("chopper.glb", &bytes).expect("chopper.glb must parse");
    let report = validate_vehicle_asset(&glb);

    assert!(report.passed, "errors: {:?}", report.errors);
    assert!(report.warnings.is_empty(), "warnings: {:?}", report.warnings);
    assert_eq!(report.metadata_convention, MetadataConvention::P3ge);
    assert_eq!(report.vehicle_kind, VehicleKind::Motorcycle);
    assert_eq!(report.bone_count, 19);
    assert_eq!(report.clip_names.len(), 8);
    assert!(report.triangle_count > 15_000, "tris={}", report.triangle_count);

    let ex = report.vehicle_extras.expect("extras present");
    assert!((ex.wheelbase.unwrap() - 1.90).abs() < 0.05);
    assert_eq!(ex.steer_max_deg, Some(30.0));
    assert!(!ex.quad);
}

#[test]
fn atv_glb_matches_p3ge_quad_contract() {
    let bytes = repo_asset("examples/drive/assets/atv.glb");
    let glb = load_glb_bytes("atv.glb", &bytes).expect("atv.glb must parse");
    let report = validate_vehicle_asset(&glb);

    assert!(report.passed, "errors: {:?}", report.errors);
    assert!(report.warnings.is_empty(), "warnings: {:?}", report.warnings);
    assert_eq!(report.metadata_convention, MetadataConvention::P3ge);
    assert_eq!(report.vehicle_kind, VehicleKind::Quad);
    assert_eq!(report.bone_count, 19);
    assert_eq!(report.clip_names.len(), 8);
    assert!(report.triangle_count > 20_000, "tris={}", report.triangle_count);

    let ex = report.vehicle_extras.expect("extras present");
    assert!((ex.wheelbase.unwrap() - 1.24).abs() < 0.05);
    assert_eq!(ex.steer_max_deg, Some(32.0));
    assert!(ex.quad);
    assert!(report.detected_nodes.contains(&String::from("Knuckle_L")));
    assert!(report.detected_nodes.contains(&String::from("Wheel_FL")));
    assert!(report.detected_nodes.contains(&String::from("Wheel_FR")));
}
