//! Compacted cloud trace for the main view's tiled mode.

use super::{CloudVolumeUniform, DISTANCE_FORMAT, FAR_FORMAT, MediumTraceUniform, TraceGroupKey};
use crate::volumetric_clouds_lightvol::gpu::LV_DEF;
use bevy::prelude::*;
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    CachedComputePipelineId, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineCache, Sampler, SamplerBindingType, ShaderStages, StorageTextureAccess,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewId, UniformBuffer,
    binding_types::{
        sampler, texture_2d, texture_2d_array, texture_3d, texture_storage_2d, uniform_buffer,
    },
};
use bevy::render::renderer::{RenderAdapter, RenderContext, RenderDevice};

pub(super) use bevy::core_pipeline::mip_generation::experimental::depth::ViewDepthPyramid;

#[derive(Resource, Default)]
pub(super) struct ComputeTrace(pub(super) Option<Pipelines>);

pub(super) struct Pipelines {
    trace: [BindGroupLayoutDescriptor; 2],
    output: BindGroupLayoutDescriptor,
    variants: [CachedComputePipelineId; 2],
    dummy_depth: TextureView,
}

type InputKey = (TraceGroupKey, Option<[TextureViewId; 2]>);
type OutputKey = (TextureViewId, [TextureViewId; 2]);

#[derive(Default)]
pub(super) struct Groups {
    input: Option<(InputKey, BindGroup)>,
    output: Option<(OutputKey, BindGroup)>,
}

const OUTPUT_USAGE: TextureUsages = TextureUsages::RENDER_ATTACHMENT
    .union(TextureUsages::TEXTURE_BINDING)
    .union(TextureUsages::STORAGE_BINDING);

/// Queue both forms during loading. The render path can start as soon as either
/// form is ready and uses the fragment trace when compute is unavailable.
pub(super) fn prewarm(
    mut trace: ResMut<ComputeTrace>,
    device: Res<RenderDevice>,
    adapter: Res<RenderAdapter>,
    cache: Res<PipelineCache>,
    assets: Res<AssetServer>,
    mut done: Local<bool>,
) {
    if *done {
        return;
    }
    *done = true;
    let limits = device.limits();
    if !adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        || limits.max_storage_textures_per_shader_stage < 2
        || limits.max_compute_workgroup_size_x < 8
        || limits.max_compute_workgroup_size_y < 8
        || limits.max_compute_invocations_per_workgroup < 64
        || limits.max_compute_workgroup_storage_size < 65 * 4
        || ![FAR_FORMAT, DISTANCE_FORMAT].into_iter().all(|format| {
            let reported = adapter.get_texture_format_features(format);
            let legal = if device
                .features()
                .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
            {
                reported
            } else {
                format.guaranteed_format_features(device.features())
            };
            [reported, legal].into_iter().all(|features| {
                features.allowed_usages.contains(OUTPUT_USAGE)
                    && features
                        .flags
                        .contains(wgpu::TextureFormatFeatureFlags::STORAGE_WRITE_ONLY)
            })
        })
    {
        return;
    }

    let bindings = || {
        (
            uniform_buffer::<MediumTraceUniform>(false),
            uniform_buffer::<CloudVolumeUniform>(false),
            texture_3d(TextureSampleType::Float { filterable: true }),
            sampler(SamplerBindingType::Filtering),
            texture_3d(TextureSampleType::Float { filterable: true }),
        )
    };
    let (medium, volume, base, filtering, erosion) = bindings();
    let fronts = || texture_2d_array(TextureSampleType::Float { filterable: true });
    let layouts = [
        BindGroupLayoutDescriptor::new(
            "medium_trace_compute_input",
            &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, bindings()),
        ),
        BindGroupLayoutDescriptor::new(
            "medium_trace_compute_volume_input",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (medium, volume, base, filtering, erosion, fronts(), fronts()),
            ),
        ),
    ];
    let output = BindGroupLayoutDescriptor::new(
        "medium_trace_compute_output",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_storage_2d(FAR_FORMAT, StorageTextureAccess::WriteOnly),
                texture_storage_2d(DISTANCE_FORMAT, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let shader = assets.load("embedded://nvforever/medium_trace_compute.wesl");
    let variants = [false, true].map(|light_volume| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(
                if light_volume {
                    "medium_trace_compute_volume"
                } else {
                    "medium_trace_compute"
                }
                .into(),
            ),
            layout: vec![layouts[usize::from(light_volume)].clone(), output.clone()],
            shader: shader.clone(),
            shader_defs: if light_volume {
                vec![LV_DEF.into()]
            } else {
                vec![]
            },
            entry_point: Some("medium_trace_tiles_compute".into()),
            zero_initialize_workgroup_memory: false,
            ..default()
        })
    });
    let dummy_depth = device
        .create_texture(&TextureDescriptor {
            label: Some("medium_trace_dummy_depth"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&default());
    trace.0 = Some(Pipelines {
        trace: layouts,
        output,
        variants,
        dummy_depth,
    });
}

type Inputs<'a> = (
    &'a UniformBuffer<MediumTraceUniform>,
    &'a UniformBuffer<CloudVolumeUniform>,
    &'a [TextureView; 2],
    &'a Sampler,
);

impl Pipelines {
    pub(super) fn dispatch<'a>(
        &self,
        groups: &mut Groups,
        (cache, device): (&'a PipelineCache, &RenderDevice),
        (medium, volume, [base, erosion], sampler): Inputs<'_>,
        fronts: Option<[&TextureView; 2]>,
        pyramid: Option<&ViewDepthPyramid>,
        outputs: [&TextureView; 2],
    ) -> Option<(&'a ComputePipeline, [BindGroup; 2])> {
        let variant = usize::from(fronts.is_some());
        let pipeline = cache.get_compute_pipeline(self.variants[variant])?;
        let input_key = (
            (
                medium.buffer()?.id(),
                volume.buffer()?.id(),
                base.id(),
                sampler.id(),
                erosion.id(),
            ),
            fronts.map(|[near, far]| [near.id(), far.id()]),
        );
        if groups
            .input
            .as_ref()
            .is_none_or(|(key, _)| *key != input_key)
        {
            let layout = cache.get_bind_group_layout(&self.trace[variant]);
            let common = (medium.binding()?, volume.binding()?, base, sampler, erosion);
            let group = if let Some([near, far]) = fronts {
                let (t, c, b, s, e) = common;
                device.create_bind_group(
                    "medium_trace_compute_volume",
                    &layout,
                    &BindGroupEntries::sequential((t, c, b, s, e, near, far)),
                )
            } else {
                device.create_bind_group(
                    "medium_trace_compute_input",
                    &layout,
                    &BindGroupEntries::sequential(common),
                )
            };
            groups.input = Some((input_key, group));
        }
        let depth = pyramid.map_or(&self.dummy_depth, |p| &p.all_mips);
        let [light, distance] = outputs;
        let output_key = (depth.id(), [light.id(), distance.id()]);
        if groups
            .output
            .as_ref()
            .is_none_or(|(key, _)| *key != output_key)
        {
            let layout = cache.get_bind_group_layout(&self.output);
            let group = device.create_bind_group(
                "medium_trace_compute_output",
                &layout,
                &BindGroupEntries::sequential((depth, light, distance)),
            );
            groups.output = Some((output_key, group));
        }
        Some((
            pipeline,
            [
                groups.input.as_ref()?.1.clone(),
                groups.output.as_ref()?.1.clone(),
            ],
        ))
    }
}

pub(super) fn encode(
    ctx: &mut RenderContext,
    pipeline: &ComputePipeline,
    input: &BindGroup,
    output: &BindGroup,
    tiles: UVec2,
) {
    let mut pass = ctx
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some("medium_trace_tiles_compute"),
            timestamp_writes: None,
        });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, input, &[]);
    pass.set_bind_group(1, output, &[]);
    pass.dispatch_workgroups(tiles.x.div_ceil(8), tiles.y.div_ceil(8), 1);
}

/// Max reverse-Z depth that the opaque sky can write anywhere in a symmetric
/// perspective view. An unsupported projection disables geometry rejection.
pub(super) fn sky_depth_limit(clip: Mat4) -> f32 {
    let (x, y, z, w) = (clip.x_axis, clip.y_axis, clip.z_axis, clip.w_axis);
    if x.x <= 0.0
        || y.y <= 0.0
        || w.z <= 0.0
        || !clip.is_finite()
        || x != Vec4::X * x.x
        || y != Vec4::Y * y.y
        || z != Vec4::NEG_W
        || w != Vec4::Z * w.z
    {
        return 0.0;
    }
    let ray_length = Vec3::new(x.x.recip(), y.y.recip(), 1.0).length();
    (w.z * ray_length / crate::sky::SKY_DEPTH_FROM).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::CameraProjection;
    use bevy::shader::{Shader, ShaderCache, ShaderCacheSource};
    use wgpu::naga;

    const COMPUTE: &str = include_str!("../medium_trace_compute.wesl");
    const RESOLVE: &str = include_str!("../medium_resolve.wesl");

    #[test]
    fn cloud_compute_and_resolve_compose_and_validate() {
        let mut cache = ShaderCache::new((), |_, source, _| {
            let ShaderCacheSource::Wgsl(wgsl) = source else {
                panic!("expected composed WGSL")
            };
            let module = naga::front::wgsl::parse_str(&wgsl)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&wgsl)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&wgsl)));
            Ok(module)
        });
        let mut assets = Assets::default();
        let mut register = |name, source| {
            let shader = Shader::from_wesl(source, format!("embedded://{name}"));
            let handle = assets.add(shader.clone());
            cache.set_shader(handle.id(), shader);
            handle
        };
        let _light = register(
            "nvforever/volumetric_clouds_light.wesl",
            include_str!("../volumetric_clouds_light.wesl"),
        );
        let _march = register(
            "nvforever/volumetric_clouds_march.wesl",
            include_str!("../volumetric_clouds_march.wesl"),
        );
        let _fullscreen = register(
            "bevy_core_pipeline/fullscreen_vertex_shader.wesl",
            include_str!("../../../vendor/bevy_core_pipeline/src/fullscreen_vertex_shader.wesl"),
        );
        let compute = register("nvforever/medium_trace_compute.wesl", COMPUTE);
        let resolve = register("nvforever/medium_resolve.wesl", RESOLVE);
        for defs in [vec![], vec![LV_DEF.into()]] {
            let module = cache.get(0, compute.id(), &defs).unwrap();
            let entry = &module.entry_points[0];
            assert_eq!(entry.name, "medium_trace_tiles_compute");
            assert_eq!(entry.workgroup_size, [8, 8, 1]);
            assert_eq!(entry.stage, naga::ShaderStage::Compute);
            let mut barriers = 0;
            for statement in entry.function.body.iter() {
                match statement {
                    naga::Statement::ControlBarrier(flags)
                        if flags.contains(naga::Barrier::WORK_GROUP) =>
                    {
                        barriers += 1
                    }
                    naga::Statement::If { accept, .. } if barriers < 2 => {
                        assert!(
                            !accept
                                .iter()
                                .any(|stmt| matches!(stmt, naga::Statement::Return { .. }))
                        );
                    }
                    _ => {}
                }
            }
            assert_eq!(barriers, 2);
            let formats: Vec<_> = module
                .global_variables
                .iter()
                .filter_map(|(_, global)| {
                    let binding = global.binding.as_ref()?;
                    let naga::TypeInner::Image {
                        class: naga::ImageClass::Storage { format, access },
                        ..
                    } = module.types[global.ty].inner
                    else {
                        return None;
                    };
                    Some((binding.group, binding.binding, format, access))
                })
                .collect();
            assert!(formats.contains(&(
                1,
                1,
                naga::StorageFormat::Rgba16Float,
                naga::StorageAccess::STORE
            )));
            assert!(formats.contains(&(
                1,
                2,
                naga::StorageFormat::R32Float,
                naga::StorageAccess::STORE
            )));
        }
        assert_eq!(
            cache.get(0, resolve.id(), &[]).unwrap().entry_points[0].stage,
            naga::ShaderStage::Fragment
        );
    }

    #[test]
    fn cloud_compute_and_fragment_use_the_same_ray_setup() {
        fn function(source: &str, name: &str) -> String {
            let start = source.find(&format!("fn {name}(")).unwrap();
            let end = start + source[start..].find("\n}").unwrap();
            source[start..end]
                .lines()
                .map(|line| line.split("//").next().unwrap())
                .flat_map(str::split_whitespace)
                .collect()
        }

        let fragment = include_str!("../medium_trace.wesl").replace("\r\n", "\n");
        let compute = COMPUTE.replace("\r\n", "\n");
        for name in ["medium_ray_dir", "medium_corner", "medium_offset"] {
            assert_eq!(
                function(&compute, name),
                function(&fragment, name),
                "{name}"
            );
        }
    }

    #[test]
    fn cloud_compute_keeps_occlusion_and_empty_outputs_distinct() {
        assert!(COMPUTE.contains("const OCCLUDED_DISTANCE: f32 = -2.0;"));
        assert!(RESOLVE.contains("const OCCLUDED_DISTANCE: f32 = -2.0;"));
        assert!(COMPUTE.contains("const EMPTY_DISTANCE: f32 = -1.0;"));
        assert!(COMPUTE.contains("write_dist = OCCLUDED_DISTANCE;"));
        assert!(COMPUTE.contains("vec4<f32>(write_dist, 0.0, 0.0, 0.0)"));
        assert!(COMPUTE.contains("let margin = f32(side) + 2.0;"));
        assert!(COMPUTE.contains("let mip = min(4u, textureNumLevels(depth_pyramid) - 1u);"));
        assert!(RESOLVE.contains("if own_d == OCCLUDED_DISTANCE"));
        assert!(RESOLVE.contains("if td == OCCLUDED_DISTANCE"));
        assert!(RESOLVE.contains(
            "valid = a.x != OCCLUDED_DISTANCE && medium_history_footprint_clear(prev_uv, fsize);"
        ));
        assert_eq!(super::super::CLEAR_DISTANCE.r, -1.0);
        assert_eq!(
            super::super::CLEAR_LIGHT,
            wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0
            }
        );
    }

    #[test]
    fn cloud_fractional_history_rejects_occluded_bilinear_and_cubic_taps() {
        // At y=0 the clamp-to-edge footprint reduces to the horizontal pair.
        // This scalar mirror computes the color only if the whole pair is valid.
        fn history_tap(position: f32, history: &[(f32, f32)]) -> Option<f32> {
            let first = position.floor() as isize;
            let index = |x: isize| x.clamp(0, history.len() as isize - 1) as usize;
            let [(left, left_d), (right, right_d)] =
                [history[index(first)], history[index(first + 1)]];
            if left_d == -2.0 || right_d == -2.0 {
                return None;
            }
            let fraction = position - position.floor();
            Some(left * (1.0 - fraction) + right * fraction)
        }

        let cloud = (0.8, 15.0);
        let occluded = (0.0, -2.0);
        let empty = (0.0, -1.0);
        let current = 0.8;
        // The old nearest-texel test accepted this sample and gave the clear
        // color 25% weight. The full footprint falls back to the current ray.
        let position = 0.25;
        let old_color = cloud.0 * 0.75 + occluded.0 * 0.25;
        assert!(old_color < current);
        assert_eq!(
            history_tap(position, &[cloud, occluded]).unwrap_or(current),
            current
        );
        assert_eq!(history_tap(position, &[cloud, empty]), Some(old_color));

        // The center is clean, but the cubic right tap spans the boundary.
        let history = [cloud, cloud, occluded];
        let center = history_tap(position, &history);
        assert_eq!(center, Some(current));
        assert_eq!(history_tap(position - 1.0, &history), center);
        assert_eq!(history_tap(position + 1.0, &history), None);
        assert_eq!(history_tap(-0.25, &[cloud, occluded]), Some(current));

        let source = RESOLVE.replace("\r\n", "\n");
        let footprint = source
            .split("fn medium_history_footprint_clear")
            .nth(1)
            .unwrap()
            .split("\n}")
            .next()
            .unwrap();
        assert_eq!(footprint.matches("!= OCCLUDED_DISTANCE").count(), 4);
        let cubic = source
            .split("fn medium_history_cubic")
            .nth(1)
            .unwrap()
            .split("\n}")
            .next()
            .unwrap();
        for tap in ["left_uv", "right_uv", "up_uv", "down_uv"] {
            assert!(cubic.contains(&format!("medium_history_footprint_clear({tap}, size)")));
            assert!(cubic.contains(&format!(
                "textureSampleLevel(history_light, history_sampler, {tap}, 0.0)"
            )));
        }
        assert!(cubic.rfind("return centre;").unwrap() < cubic.find("textureSampleLevel").unwrap());

        // Read the polarity of the shader's early return so the numerical
        // fixture exercises the actual guard. At y=0 the vertical weight is zero.
        let all_clear = "medium_history_footprint_clear(left_uv,size)&&medium_history_footprint_clear(right_uv,size)&&medium_history_footprint_clear(up_uv,size)&&medium_history_footprint_clear(down_uv,size)";
        let cubic_output = |cubic: &str| {
            let compact: String = cubic.split_whitespace().collect();
            let footprints_clear = [position - 1.0, position, position + 1.0]
                .into_iter()
                .all(|p| history_tap(p, &history).is_some());
            let return_centre = if compact.contains(&format!("if!({all_clear}){{returncentre;}}")) {
                !footprints_clear
            } else if compact.contains(&format!("if({all_clear}){{returncentre;}}")) {
                footprints_clear
            } else {
                panic!("unexpected cubic footprint guard");
            };
            if return_centre {
                return current;
            }

            let sampled_history = history.map(|(color, _)| (color, 15.0));
            let left = history_tap(position - 1.0, &sampled_history).unwrap();
            let right = history_tap(position + 1.0, &sampled_history).unwrap();
            let weight = 0.5 * position * (1.0 - position);
            (current + weight * (2.0 * current - left - right)).clamp(0.5, 0.9)
        };
        assert_eq!(cubic_output(cubic), current, "occluded cubic tap changed history");

        // The old footprint-only assertions allowed this mutation. The clamp
        // must leave room for the leaked signal so it cannot hide the failure.
        let reversed = cubic.replacen("if !(medium_history_footprint_clear", "if (medium_history_footprint_clear", 1);
        assert!((cubic_output(&reversed) - 0.81875).abs() < 1e-6);
    }

    #[test]
    fn cloud_hiz_depth_bound_keeps_the_opaque_dome() {
        for aspect_ratio in [0.75, 16.0 / 9.0, 3440.0 / 1369.0] {
            let projection = PerspectiveProjection {
                fov: 75f32.to_radians(),
                aspect_ratio,
                near: 5.0,
                ..default()
            }
            .get_clip_from_view();
            let cutoff = sky_depth_limit(projection);
            assert!(cutoff > 0.0);
            for ndc in [Vec2::ZERO, Vec2::ONE, Vec2::new(-0.7, 0.3)] {
                let ray = Vec3::new(
                    ndc.x / projection.x_axis.x,
                    ndc.y / projection.y_axis.y,
                    -1.0,
                )
                .normalize();
                let depth = |distance: f32| {
                    let clip = projection * (ray * distance).extend(1.0);
                    clip.z / clip.w
                };
                assert!(depth(crate::sky::SKY_DEPTH_FROM * 1.05) <= cutoff);
                assert!(depth(3000.0) > cutoff);
            }
        }
        assert_eq!(sky_depth_limit(Mat4::IDENTITY), 0.0);
    }
}
