//! P3GE Blender GLB asset contract validator (Section 12 & `docs/VARLIKLAR.md`).

use crate::{LoadedGlb, VehicleExtras};
use serde::{Deserialize, Serialize};

/// Expected rider animation clips defined by `blender/p3ge/rider.py` and `engine/vehicle/vehicle.js`.
pub const EXPECTED_RIDER_CLIPS: &[&str] = &[
    "Ride",
    "Steer_L",
    "Steer_R",
    "Lean_L",
    "Lean_R",
    "Tuck",
    "FootDown_L",
    "Wheelie",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataConvention {
    #[default]
    Missing,
    P3ge,
    LegacyPmg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VehicleKind {
    Motorcycle,
    Quad,
    Car,
    Generic,
}

/// Structured validation result for a loaded P3GE GLB asset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetValidationReport {
    pub asset_name: String,
    pub passed: bool,
    pub vehicle_kind: VehicleKind,
    pub metadata_convention: MetadataConvention,
    pub vehicle_extras: Option<VehicleExtras>,
    pub node_count: usize,
    pub mesh_count: usize,
    pub material_count: usize,
    pub primitive_count: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub bone_count: usize,
    pub clip_names: Vec<String>,
    pub detected_nodes: Vec<String>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Validates a loaded GLB against P3GE's Blender vehicle & rider naming/metadata contract.
pub fn validate_vehicle_asset(asset: &LoadedGlb) -> AssetValidationReport {
    let has_node = |name: &str| asset.node_by_name(name).is_some();

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let metadata_convention = asset
        .vehicle_extras
        .as_ref()
        .map(|e| e.convention)
        .unwrap_or(MetadataConvention::Missing);

    if metadata_convention == MetadataConvention::Missing {
        warnings.push(String::from(
            "Root node has neither 'p3ge' nor legacy 'pmg' extras metadata",
        ));
    }

    let vehicle_kind = match asset.vehicle_extras.as_ref() {
        Some(e) if e.car => VehicleKind::Car,
        Some(e) if e.quad => VehicleKind::Quad,
        Some(_) => VehicleKind::Motorcycle,
        None if has_node("Wheel_FL") && has_node("Wheel_FR") => VehicleKind::Quad,
        None if has_node("Wheel_Front") && has_node("Wheel_Rear") => VehicleKind::Motorcycle,
        None => VehicleKind::Generic,
    };

    let check_required = |name: &str, errs: &mut Vec<String>| {
        if !has_node(name) {
            errs.push(format!("Missing required P3GE node '{name}'"));
        }
    };

    match vehicle_kind {
        VehicleKind::Motorcycle => {
            check_required("Body", &mut errors);
            check_required("Steer", &mut errors);
            check_required("Wheel_Front", &mut errors);
            check_required("Wheel_Rear", &mut errors);
        }
        VehicleKind::Quad => {
            check_required("Body", &mut errors);
            check_required("Steer", &mut errors);
            check_required("Knuckle_L", &mut errors);
            check_required("Knuckle_R", &mut errors);
            check_required("Wheel_FL", &mut errors);
            check_required("Wheel_FR", &mut errors);
            check_required("Wheel_Rear", &mut errors);
        }
        VehicleKind::Car => {
            check_required("Body", &mut errors);
        }
        VehicleKind::Generic => {}
    }

    if let Some(ex) = &asset.vehicle_extras {
        if ex.wheelbase.unwrap_or(0.0) <= 0.0 {
            warnings.push(String::from("Vehicle extras missing positive 'wheelbase'"));
        }
        if ex.steer_max_deg.unwrap_or(0.0) <= 0.0 {
            warnings.push(String::from("Vehicle extras missing positive 'steer_max_deg'"));
        }
    }

    // Check rider rig & clips if Rider_Armature or Rider is present
    let bone_count: usize = asset.skins.iter().map(|s| s.joint_nodes.len()).sum();
    let clip_names: Vec<String> = asset.animations.iter().map(|a| a.name.clone()).collect();
    if has_node("Rider_Armature") || has_node("Rider") {
        if bone_count == 0 {
            warnings.push(String::from("Rider present without skin joints"));
        }
        for expected in EXPECTED_RIDER_CLIPS {
            if !clip_names.iter().any(|c| c == expected) {
                warnings.push(format!("Missing rider animation clip '{expected}'"));
            }
        }
    }

    let key_nodes = [
        "Body",
        "Steer",
        "Wheel_Front",
        "Wheel_Rear",
        "Knuckle_L",
        "Knuckle_R",
        "Wheel_FL",
        "Wheel_FR",
        "Rider_Armature",
        "Rider",
        "Exhaust_1",
        "Exhaust_2",
        "Headlight",
        "Taillight",
    ];
    let detected_nodes: Vec<String> = key_nodes
        .iter()
        .filter(|&&n| has_node(n))
        .map(|&n| String::from(n))
        .collect();

    AssetValidationReport {
        asset_name: asset.name.clone(),
        passed: errors.is_empty(),
        vehicle_kind,
        metadata_convention,
        vehicle_extras: asset.vehicle_extras.clone(),
        node_count: asset.nodes.len(),
        mesh_count: asset.meshes.len(),
        material_count: asset.materials.len(),
        primitive_count: asset.total_primitives(),
        vertex_count: asset.total_vertices(),
        triangle_count: asset.total_triangles(),
        bone_count,
        clip_names,
        detected_nodes,
        errors,
        warnings,
    }
}
