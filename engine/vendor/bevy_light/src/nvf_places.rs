//! NVForever places (#5771, engine/vendor/README.md "NVForever places"): which render layers
//! mark which place, for the seamless doors' placed view.

use bevy_camera::visibility::{RenderLayers, DEFAULT_LAYERS};
use bevy_ecs::resource::Resource;

/// NVForever places: the table that gives an entity its place code from its render layers,
/// 0 for no place, 1, 2 and 3 for the place slots A, B and C. `bevy_pbr` reads it in the
/// render world when it extracts a mesh (its `MeshFlags`) and prepares the lights (their GPU
/// flags), and its shaders cut and light each fragment by the code (`nvf_places.wesl`).
///
/// `bevy_pbr` inserts the default table, empty (every code 0), into the render app when its
/// mesh plugin is built; the application inserts its own there while its plugins are built,
/// before anything is extracted, as a mesh keeps the code it was extracted with until it is
/// extracted again. Upstream has no such table.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct NvfPlaceLayers {
    /// An entity holding any of these layers reads 0 whatever else it holds (an actor or a
    /// shot straddling the doorway).
    pub no_mask: RenderLayers,
    /// The layers of the slots A, B and C (codes 1, 2 and 3): an entity reads the first slot
    /// whose layers it shares, 0 when it shares none.
    pub slots: [RenderLayers; 3],
}

impl Default for NvfPlaceLayers {
    /// The empty table: every code 0.
    fn default() -> Self {
        Self {
            no_mask: RenderLayers::none(),
            slots: [RenderLayers::none(), RenderLayers::none(), RenderLayers::none()],
        }
    }
}

impl NvfPlaceLayers {
    /// The place code of an entity with `layers` (`None`: none, Bevy's layer 0).
    pub fn code(&self, layers: Option<&RenderLayers>) -> u32 {
        let layers = layers.unwrap_or(DEFAULT_LAYERS);
        if layers.intersects(&self.no_mask) {
            return 0;
        }
        self.slots
            .iter()
            .position(|slot| layers.intersects(slot))
            .map_or(0, |slot| slot as u32 + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_first_slot_shared_and_the_no_mask_layer_wins() {
        let table = NvfPlaceLayers {
            no_mask: RenderLayers::layer(34),
            slots: [
                RenderLayers::from_layers(&[0, 1, 12, 9]),
                RenderLayers::from_layers(&[5, 6, 24]),
                RenderLayers::from_layers(&[27, 32, 33]),
            ],
        };
        let code = |layers: &[usize]| table.code(Some(&RenderLayers::from_layers(layers)));
        assert_eq!(table.code(None), 1, "no component: layer 0, slot A");
        assert_eq!(code(&[9]), 1, "an outdoor-only layer of slot A");
        assert_eq!((code(&[6]), code(&[33]), code(&[24, 3])), (2, 3, 2));
        assert_eq!(code(&[3, 40]), 0, "no place layer");
        assert_eq!(code(&[5, 34]), 0, "straddling");
        assert_eq!(code(&[]), 0, "no layers at all");
        assert_eq!(NvfPlaceLayers::default().code(None), 0, "the empty table");
        assert_eq!(NvfPlaceLayers::default().code(Some(&RenderLayers::from_layers(&[5, 27]))), 0);
    }
}
