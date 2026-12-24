//! Draws Code Mods 0.4 `greybox` solids (docs/design/code-mods-0.4-animation.md §34):
//! boxes in one flat colour each. Their collision is `nvf_play::codemod_p4a`'s
//! (`sync_greybox_colliders`).

use bevy::prelude::*;
use nvf_play::codemod_p2a::fnv_codemod::modifiers::OwnerScope;
use nvf_play::codemod_p2a::fnv_codemod::owned_handles::HandleToken;
use nvf_play::codemod_p4a::{Phase4aBridge, Solid};
use nvf_play::space;
use std::collections::{BTreeMap, BTreeSet};

/// The drawn solids. A change draws the new ones and takes out those gone, so a mod that
/// moves one box among many (each move a new solid) leaves the others alone.
#[derive(Resource, Default)]
pub struct GreyboxVisuals {
    rev: Option<u64>,
    drawn: BTreeMap<(OwnerScope, HandleToken), (Entity, Solid)>,
    /// The box every solid is, scaled to its size.
    cube: Option<Handle<Mesh>>,
    /// A material a colour (its channels' bits), while a solid has it.
    colors: BTreeMap<[u32; 3], Handle<StandardMaterial>>,
}

/// Marks a drawn `greybox` solid.
#[derive(Component)]
pub struct GreyboxSolidVisual;

fn color_key(s: &Solid) -> [u32; 3] {
    s.color.map(f32::to_bits)
}

pub fn draw_greybox(
    mut commands: Commands,
    bridge: Option<Res<Phase4aBridge>>,
    mut state: ResMut<GreyboxVisuals>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(bridge) = bridge else { return };
    let Some((rev, solids)) = bridge.solids_since(state.rev) else { return };
    let state = &mut *state;
    state.rev = Some(rev);
    let wanted: BTreeMap<_, _> = solids.into_iter().collect();
    state.drawn.retain(|k, (e, s)| {
        let stays = wanted.get(k) == Some(s);
        if !stays {
            commands.entity(*e).try_despawn();
        }
        stays
    });
    for (k, s) in &wanted {
        if state.drawn.contains_key(k) {
            continue;
        }
        let size: [f32; 3] = std::array::from_fn(|i| s.max[i] - s.min[i]);
        let center: [f32; 3] = std::array::from_fn(|i| (s.min[i] + s.max[i]) * 0.5);
        let mesh = state.cube.get_or_insert_with(|| meshes.add(Cuboid::new(1.0, 1.0, 1.0))).clone();
        let material = state.colors.entry(color_key(s)).or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(s.color[0], s.color[1], s.color[2]),
                perceptual_roughness: 0.85,
                ..default()
            })
        });
        let e = commands
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material.clone()),
                // Game (x, y, z) is Bevy (x, z, -y): the box's sides swap y and z.
                Transform::from_translation(space::to_bevy(center)).with_scale(Vec3::new(size[0], size[2], size[1])),
                Visibility::Inherited,
                GreyboxSolidVisual,
            ))
            .id();
        state.drawn.insert(k.clone(), (e, *s));
    }
    let used: BTreeSet<_> = wanted.values().map(color_key).collect();
    state.colors.retain(|c, _| used.contains(c));
    if wanted.is_empty() {
        state.cube = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvf_play::codemod_p2a::fnv_codemod::modifiers::{InstanceGeneration, SessionEpoch, TierKind};
    use nvf_play::codemod_p2a::fnv_codemod::phase4a::{Phase4aAction, Phase4aCommand, Phase4aHost};

    /// One box of many moved (a new solid for the old): the others keep their entities,
    /// and boxes of one colour share a material.
    #[test]
    fn a_change_redraws_only_the_solids_it_changes() {
        let owner = OwnerScope::new(SessionEpoch::FIRST, "m", InstanceGeneration(1), TierKind::Gameplay);
        let t = |n| HandleToken::new(n).unwrap();
        let bridge = Phase4aBridge::default();
        let send = |command| bridge.apply_actions(&[Phase4aAction::Command { owner: owner.clone(), command }]);
        let add = |n: u64, x: f32| send(Phase4aCommand::AddSolid { token: t(n), min: [x, 0.0, 0.0], max: [x + 10.0, 20.0, 30.0], color: [0.5, 0.5, 0.5] });
        let mut app = App::new();
        app.insert_resource(bridge.clone())
            .init_resource::<GreyboxVisuals>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, draw_greybox);
        (1..=3).for_each(|n| add(n, n as f32 * 100.0));
        app.update();
        let drawn = |app: &App| -> BTreeMap<HandleToken, Entity> { app.world().resource::<GreyboxVisuals>().drawn.iter().map(|((_, t), (e, _))| (*t, *e)).collect() };
        let first = drawn(&app);
        assert_eq!((first.len(), app.world().resource::<Assets<StandardMaterial>>().len()), (3, 1));
        let shown = app.world().get::<Transform>(first[&t(1)]).unwrap();
        assert_eq!((shown.scale, shown.translation), (Vec3::new(10.0, 30.0, 20.0), space::to_bevy([105.0, 10.0, 15.0])));
        send(Phase4aCommand::RemoveSolid { token: t(3) });
        add(4, 305.0);
        app.update();
        let second = drawn(&app);
        assert_eq!((second[&t(1)], second[&t(2)]), (first[&t(1)], first[&t(2)]), "left alone");
        assert!(second.len() == 3 && second.contains_key(&t(4)) && app.world().get_entity(first[&t(3)]).is_err());
    }
}
