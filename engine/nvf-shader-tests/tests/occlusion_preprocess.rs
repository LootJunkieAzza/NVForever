//! Two-phase GPU occlusion culling compute shader (`bevy_pbr/render/mesh_preprocess.wesl`)
//! composed through Bevy's shader cache and validated by Naga in both early and late phases.

mod support;
use support::Compiler;

#[test]
fn mesh_preprocess_occlusion_early_and_late_phases_compose_and_validate() {
    let mut compiler = Compiler::with_immediates();
    for defs in [
        &["WRITE_INDIRECT_PARAMETERS_METADATA", "INDIRECT", "FRUSTUM_CULLING", "OCCLUSION_CULLING", "EARLY_PHASE"][..],
        &["WRITE_INDIRECT_PARAMETERS_METADATA", "INDIRECT", "FRUSTUM_CULLING", "OCCLUSION_CULLING", "LATE_PHASE"][..],
    ] {
        let compiled = compiler.compile("bevy_pbr/render/mesh_preprocess.wesl", defs);
        assert!(
            compiled.module.entry_points.iter().any(|e| e.stage == naga::ShaderStage::Compute),
            "{defs:?}: missing compute entry point"
        );
    }
}
