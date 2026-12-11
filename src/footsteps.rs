use std::collections::HashMap;

use fmc::{
    audio::{AudioPlayer, Sound},
    blocks::BlockPosition,
    math::DVec3,
    players::Player,
    prelude::*,
    random::Rng,
    world::WorldMap,
};

use crate::{mobs::Mob, players::GameMode, world::blocks::Blocks};

const STEP_LENGTH: f64 = 1.5;

pub struct FootstepsPlugin;
impl Plugin for FootstepsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, play_step_sounds);
    }
}

fn play_step_sounds(
    audio: AudioPlayer,
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    walkers: Query<
        (Entity, &Transform, Option<&GameMode>),
        (Or<(With<Player>, With<Mob>)>, Changed<Transform>),
    >,
    mut removed: RemovedComponents<Transform>,
    mut steps: Local<HashMap<Entity, (DVec3, f64)>>,
    mut rng: Local<Rng>,
) {
    for entity in removed.read() {
        steps.remove(&entity);
    }

    for (entity, transform, maybe_game_mode) in walkers.iter() {
        let position = transform.translation;
        let (last_position, distance) = steps.entry(entity).or_insert((position, 0.0));
        let moved = position.xz().distance(last_position.xz());
        *last_position = position;

        if maybe_game_mode == Some(&GameMode::Spectator) {
            continue;
        }

        *distance += moved;
        if *distance < STEP_LENGTH {
            continue;
        }
        *distance = 0.0;

        let block_position = BlockPosition::from(position - DVec3::Y * 0.05);
        let Some(block_id) = world_map.get_block(block_position) else {
            continue;
        };

        let step_sounds = blocks.get_config(&block_id).sound.steps();
        if step_sounds.is_empty() {
            continue;
        }

        let step_sound = &step_sounds[rng.next_usize() % step_sounds.len()];
        audio.play_at_except(position, entity, Sound::new(step_sound).with_volume(0.8));
    }
}
