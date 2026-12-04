//! Utilities for combining [`AsBindGroup`] implementations

use alloc::borrow::Cow;
use core::any::TypeId;
use std::sync::{OnceLock, RwLock};

use bevy_ecs::system::SystemParamItem;
use bevy_platform::{
    collections::{HashMap, HashSet},
    hash::FixedHasher,
};
use wgpu::{BindGroupLayoutEntry, BindingType, BufferBindingType, Features, Limits, ShaderStages};

use crate::{
    material_bind_groups::material_uses_bindless_resources,
    render_resource::{
        AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout, BindlessDescriptor,
        BindlessResourceType, BindlessSlabResourceLimit,
    },
    renderer::RenderDevice,
};

const STAGES: [ShaderStages; 3] = [
    ShaderStages::VERTEX,
    ShaderStages::FRAGMENT,
    ShaderStages::COMPUTE,
];

#[derive(Clone, Copy, Default)]
struct StageBindings {
    storage_buffers: u32,
    sampled_textures: u32,
    samplers: u32,
    array_elements: u32,
    array_sampler_elements: u32,
}

/// Per-stage counts for layouts bound alongside a combined material. Wgpu
/// applies separate limits to regular bindings and to binding-array elements.
#[derive(Clone, Copy, Default)]
pub struct MaterialBindingBudget([StageBindings; 3]);

impl MaterialBindingBudget {
    /// Accounts for a layout bound at the same time as the layouts already counted.
    pub fn add_layout(&mut self, entries: &[BindGroupLayoutEntry]) {
        for entry in entries {
            for (visibility, stage) in STAGES.into_iter().zip(self.0.iter_mut()) {
                if !entry.visibility.contains(visibility) {
                    continue;
                }
                if let Some(count) = entry.count {
                    stage.array_elements += count.get();
                    if matches!(entry.ty, BindingType::Sampler(_)) {
                        stage.array_sampler_elements += count.get();
                    }
                } else {
                    match entry.ty {
                        BindingType::Buffer {
                            ty: BufferBindingType::Storage { .. },
                            ..
                        } => stage.storage_buffers += 1,
                        BindingType::Texture { .. } => stage.sampled_textures += 1,
                        BindingType::Sampler(_) => stage.samplers += 1,
                        BindingType::ExternalTexture => {
                            stage.sampled_textures += 4;
                            stage.samplers += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Keeps the peak requirement across alternative pipeline layouts.
    pub fn include_alternative(&mut self, other: Self) {
        for (peak, candidate) in self.0.iter_mut().zip(other.0) {
            peak.storage_buffers = peak.storage_buffers.max(candidate.storage_buffers);
            peak.sampled_textures = peak.sampled_textures.max(candidate.sampled_textures);
            peak.samplers = peak.samplers.max(candidate.samplers);
            peak.array_elements = peak.array_elements.max(candidate.array_elements);
            peak.array_sampler_elements = peak
                .array_sampler_elements
                .max(candidate.array_sampler_elements);
        }
    }

    fn allows(self, material: Self, limits: &Limits) -> bool {
        // Only compare categories consumed by this material. For example its
        // texture arrays do not spend the ordinary sampled-texture budget of
        // the view, and choosing ordinary bindings would increase that usage.
        let fits = |reserved: u32, required: u32, limit: u32| {
            required == 0 || required <= limit.saturating_sub(reserved)
        };
        self.0
            .into_iter()
            .zip(material.0)
            .all(|(reserved, material)| {
                fits(
                    reserved.storage_buffers,
                    material.storage_buffers,
                    limits.max_storage_buffers_per_shader_stage,
                ) && fits(
                    reserved.sampled_textures,
                    material.sampled_textures,
                    limits.max_sampled_textures_per_shader_stage,
                ) && fits(
                    reserved.samplers,
                    material.samplers,
                    limits.max_samplers_per_shader_stage,
                ) && fits(
                    reserved.array_elements,
                    material.array_elements,
                    limits.max_binding_array_elements_per_shader_stage,
                ) && fits(
                    reserved.array_sampler_elements,
                    material.array_sampler_elements,
                    limits.max_binding_array_sampler_elements_per_shader_stage,
                )
            })
    }
}

#[derive(Default)]
pub(crate) struct CombinedBindlessState {
    pub(crate) budget: OnceLock<MaterialBindingBudget>,
    decisions: RwLock<HashMap<TypeId, bool>>,
}

/// Checks the actual merged bindless layout against the device and the
/// non-material layout budget installed by the mesh renderer. Cache the result
/// per material type and device so draw preparation does not build layouts.
pub fn bindless_supported<B: AsBindGroup + 'static, E: AsBindGroup + 'static>(
    render_device: &RenderDevice,
) -> bool {
    let state = &render_device.combined_bindless;
    let Some(budget) = state.budget.get() else {
        return false;
    };
    let key = TypeId::of::<(B, E)>();
    if let Some(supported) = state
        .decisions
        .read()
        .expect("bindless decisions")
        .get(&key)
    {
        return *supported;
    }
    let supported = both_use_bindless::<B, E>(render_device)
        && render_device
            .features()
            .contains(Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING)
        && {
            let entries = combine_bind_group_layout_entries(
                B::bind_group_layout_entries(render_device, false),
                E::bind_group_layout_entries(render_device, false),
            );
            let mut material = MaterialBindingBudget::default();
            material.add_layout(&entries);
            budget.allows(material, &render_device.limits())
        };
    state
        .decisions
        .write()
        .expect("bindless decisions")
        .insert(key, supported);
    supported
}

/// Combines [`AsBindGroup::bindless_slot_count`] implementations from base `B` and extension `E` by choosing the smallest count
pub fn bindless_slot_count<B: AsBindGroup, E: AsBindGroup>() -> Option<BindlessSlabResourceLimit> {
    // We only enable bindless if both the base material and its extension
    // are bindless. If we do enable bindless, we choose the smaller of the
    // two slab size limits.
    Some(combine_bindless_slot_count(
        B::bindless_slot_count()?,
        E::bindless_slot_count()?,
    ))
}

/// Combines two [`BindlessSlabResourceLimit`]s, choosing the smallest limit
fn combine_bindless_slot_count(
    base: BindlessSlabResourceLimit,
    extension: BindlessSlabResourceLimit,
) -> BindlessSlabResourceLimit {
    match (base, extension) {
        (BindlessSlabResourceLimit::Auto, BindlessSlabResourceLimit::Auto) => {
            BindlessSlabResourceLimit::Auto
        }
        (BindlessSlabResourceLimit::Auto, BindlessSlabResourceLimit::Custom(limit))
        | (BindlessSlabResourceLimit::Custom(limit), BindlessSlabResourceLimit::Auto) => {
            BindlessSlabResourceLimit::Custom(limit)
        }
        (
            BindlessSlabResourceLimit::Custom(base_limit),
            BindlessSlabResourceLimit::Custom(extended_limit),
        ) => BindlessSlabResourceLimit::Custom(base_limit.min(extended_limit)),
    }
}

/// Combines [`AsBindGroup::bind_group_data`] implementations from base `B` and extension `E`
pub fn bind_group_data<B: AsBindGroup, E: AsBindGroup>(
    base: &B,
    extension: &E,
) -> CombinedBindGroupData<B::Data, E::Data> {
    CombinedBindGroupData {
        base: base.bind_group_data(),
        extension: extension.bind_group_data(),
    }
}

/// Combines [`AsBindGroup::build_bind_group`] implementations from base `B` and extension `E` by concatenating their bindings
pub fn build_bind_group<B: AsBindGroup, E: AsBindGroup>(
    base: &B,
    extension: &E,
    layout: &BindGroupLayout,
    render_device: &RenderDevice,
    (base_param, extended_param): &mut SystemParamItem<'_, '_, (B::Param, E::Param)>,
    force_no_bindless: bool,
    output: &mut BindGroupBuilder,
) -> Result<(), AsBindGroupError> {
    let force_no_bindless = force_no_bindless || !both_use_bindless::<B, E>(render_device);

    B::build_bind_group(
        base,
        layout,
        render_device,
        base_param,
        force_no_bindless,
        output,
    )?;
    E::build_bind_group(
        extension,
        layout,
        render_device,
        extended_param,
        force_no_bindless,
        output,
    )?;

    Ok(())
}

/// Combines [`AsBindGroup::bind_group_layout_entries`] implementations from base `B` and extension `E` by deduplicatinig identical bindings
pub fn bind_group_layout_entries<B: AsBindGroup, E: AsBindGroup>(
    render_device: &RenderDevice,
    force_no_bindless: bool,
) -> Vec<BindGroupLayoutEntry> {
    let force_no_bindless = force_no_bindless || !both_use_bindless::<B, E>(render_device);

    let base_entries = B::bind_group_layout_entries(render_device, force_no_bindless);
    let extension_entries = E::bind_group_layout_entries(render_device, force_no_bindless);

    combine_bind_group_layout_entries(base_entries, extension_entries)
}

fn both_use_bindless<B: AsBindGroup, E: AsBindGroup>(render_device: &RenderDevice) -> bool {
    // wgpu rejects a uniform buffer next to a binding array, so a failure
    // of either component also forces ordinary bindings for the other.
    material_uses_bindless_resources::<B>(render_device)
        && material_uses_bindless_resources::<E>(render_device)
}

/// Combines two sets of [`BindGroupLayoutEntry`]s, deduplicating identical bindings
pub fn combine_bind_group_layout_entries(
    base_entries: Vec<BindGroupLayoutEntry>,
    extension_entries: Vec<BindGroupLayoutEntry>,
) -> Vec<BindGroupLayoutEntry> {
    // Add together the bindings of the base material and the extension
    // material, skipping duplicate bindings. Duplicate bindings will occur
    // when bindless mode is on, because of the common bindless resource
    // arrays, and we need to eliminate the duplicates or `wgpu` will
    // complain.
    let mut seen_bindings = HashSet::<u32>::with_hasher(FixedHasher);

    base_entries
        .into_iter()
        .chain(extension_entries)
        .filter(|entry| seen_bindings.insert(entry.binding))
        .collect()
}

/// Combines [`AsBindGroup::bindless_descriptor`] implementations from base `B` and extension `E` by merging their contents together
pub fn bindless_descriptor<B: AsBindGroup, E: AsBindGroup>() -> Option<BindlessDescriptor> {
    let base_bindless_descriptor = B::bindless_descriptor()?;
    let extended_bindless_descriptor = E::bindless_descriptor()?;

    Some(combine_bindless_descriptors(
        base_bindless_descriptor,
        extended_bindless_descriptor,
    ))
}

/// Combines two [`BindlessDescriptor`]s by merging their contents together
pub fn combine_bindless_descriptors(
    base_bindless_descriptor: BindlessDescriptor,
    extended_bindless_descriptor: BindlessDescriptor,
) -> BindlessDescriptor {
    // Combining the buffers and index tables is straightforward.
    let mut buffers = base_bindless_descriptor.buffers.to_vec();
    let mut index_tables = base_bindless_descriptor.index_tables.to_vec();

    buffers.extend(extended_bindless_descriptor.buffers.iter().cloned());
    index_tables.extend(extended_bindless_descriptor.index_tables.iter().cloned());

    // Combining the resources is a little trickier because the resource
    // array is indexed by bindless index, so we have to merge the two
    // arrays, not just concatenate them.
    let max_bindless_index = base_bindless_descriptor
        .resources
        .len()
        .max(extended_bindless_descriptor.resources.len());
    let mut resources = Vec::with_capacity(max_bindless_index);
    for bindless_index in 0..max_bindless_index {
        // In the event of a conflicting bindless index, we choose the
        // base's binding.
        match base_bindless_descriptor.resources.get(bindless_index) {
            None | Some(&BindlessResourceType::None) => resources.push(
                extended_bindless_descriptor
                    .resources
                    .get(bindless_index)
                    .copied()
                    .unwrap_or(BindlessResourceType::None),
            ),
            Some(&resource_type) => resources.push(resource_type),
        }
    }

    BindlessDescriptor {
        resources: Cow::Owned(resources),
        buffers: Cow::Owned(buffers),
        index_tables: Cow::Owned(index_tables),
    }
}

/// The [`AsBindGroup::Data`] used for combining two [`AsBindGroup`] implementations
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
#[repr(C, packed)]
pub struct CombinedBindGroupData<B, E> {
    pub base: B,
    pub extension: E,
}
