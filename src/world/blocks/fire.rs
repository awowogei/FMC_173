use std::{collections::HashMap, time::Duration};

use fmc::{
    blocks::{BlockFace, BlockId, BlockPosition, BlockRotation, BlockState},
    contact::{BlockContact, BlockContactRegistry, ContactKind, ContactSystems},
    math::DVec3,
    particles::Particle,
    players::Player,
    prelude::*,
    random::Rng,
    world::{BlockUpdate, ChangedBlockEvent, ScheduledTick, TickSchedule, WorldMap},
};

use crate::{
    mobs::{Mob, MobDamageEvent},
    players::PlayerDamageEvent,
};

use super::{Blocks, Flammable};

const TICK_INTERVAL: f32 = 1.0;

pub struct FirePlugin;
impl Plugin for FirePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Ignition>()
            .add_block_contact::<Fire>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (
                    ignite,
                    update_fire,
                    block_burn,
                    entity_burn.after(ContactSystems),
                ),
            );
    }
}

#[derive(Message)]
pub struct Ignition {
    pub position: BlockPosition,
}

#[derive(Component)]
pub struct Burn {
    pub remaining: Duration,
    damage_timer: Duration,
    particles: Vec<Entity>,
}

#[derive(Resource)]
struct FireConfig {
    air: BlockId,
    faces_to_block: HashMap<Fire, (BlockId, BlockRotation)>,
    block_to_faces: HashMap<(BlockId, BlockRotation), Fire>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
struct Fire {
    sides: [bool; 4],
    ceiling: bool,
}

impl Fire {
    fn update(self, is_burning: impl Fn(BlockFace) -> Option<bool>) -> Self {
        let [back, left, front, right] = self.sides;

        let sides = match is_burning(BlockFace::Bottom) {
            Some(true) => [true; 4],
            Some(false) => [
                is_burning(BlockFace::Back).unwrap_or(back),
                is_burning(BlockFace::Left).unwrap_or(left),
                is_burning(BlockFace::Front).unwrap_or(front),
                is_burning(BlockFace::Right).unwrap_or(right),
            ],
            None => self.sides,
        };

        Self {
            sides,
            ceiling: is_burning(BlockFace::Top).unwrap_or(self.ceiling),
        }
    }
}

fn setup(
    mut commands: Commands,
    blocks: Res<Blocks>,
    mut tick_schedule: ResMut<TickSchedule>,
    mut contact_registry: ResMut<BlockContactRegistry>,
) {
    let mut config = FireConfig {
        air: blocks.get_id("air"),
        faces_to_block: HashMap::new(),
        block_to_faces: HashMap::new(),
    };

    for (name, sides, ceiling) in [
        ("fire_1", [true, false, false, false], false),
        ("fire_2_adjacent", [true, true, false, false], false),
        ("fire_2_opposite", [true, false, true, false], false),
        ("fire_3", [true, true, true, false], false),
        ("fire_4", [true; 4], false),
        ("fire_ceiling", [false; 4], true),
        ("fire_1_ceiling", [true, false, false, false], true),
        ("fire_2_adjacent_ceiling", [true, true, false, false], true),
        ("fire_2_opposite_ceiling", [true, false, true, false], true),
        ("fire_3_ceiling", [true, true, true, false], true),
        ("fire_4_ceiling", [true; 4], true),
    ] {
        let block_id = blocks.get_id(name);
        tick_schedule.tick_on_load(block_id);
        contact_registry.register::<Fire>(block_id);
        config.add(block_id, Fire { sides, ceiling });
    }

    commands.insert_resource(config);
}

impl FireConfig {
    fn add(&mut self, block_id: BlockId, faces: Fire) {
        for rotation in [
            BlockRotation::Front,
            BlockRotation::Right,
            BlockRotation::Back,
            BlockRotation::Left,
        ] {
            let mut rotated = faces;
            rotated.sides.rotate_right(rotation as usize);

            self.block_to_faces.insert((block_id, rotation), rotated);
            self.faces_to_block
                .entry(rotated)
                .or_insert((block_id, rotation));
        }
    }

    fn fire_at(
        &self,
        blocks: &Blocks,
        world_map: &WorldMap,
        position: BlockPosition,
    ) -> Option<(BlockId, Option<BlockState>)> {
        let faces = Fire::default().update(|direction| {
            Some(
                world_map
                    .get_block(position + direction.offset())
                    .is_some_and(|block_id| get_flammable(blocks, block_id, direction).is_some()),
            )
        });

        self.to_block(faces)
    }

    fn from_block(&self, block_id: BlockId, block_state: Option<BlockState>) -> Option<Fire> {
        let rotation = block_state.map_or(BlockRotation::Front, BlockRotation::from);
        self.block_to_faces.get(&(block_id, rotation)).copied()
    }

    fn to_block(&self, faces: Fire) -> Option<(BlockId, Option<BlockState>)> {
        let (block_id, rotation) = *self.faces_to_block.get(&faces)?;
        Some((block_id, Some(BlockState::new().with_rotation(rotation))))
    }
}

fn get_flammable(
    blocks: &Blocks,
    block_id: BlockId,
    direction_from_fire: BlockFace,
) -> Option<&Flammable> {
    let flammable = blocks.get_config(&block_id).flammable.as_ref()?;

    let can_burn = match direction_from_fire {
        BlockFace::Top => flammable.bottom,
        BlockFace::Bottom => flammable.top,
        _ => flammable.sides,
    };

    can_burn.then_some(flammable)
}

fn entity_burn(
    mut commands: Commands,
    time: Res<Time>,
    mut burning: Query<(Entity, Option<&mut Burn>, Has<Player>, Has<Mob>)>,
    mut contacts: MessageReader<BlockContact<Fire>>,
    mut player_damage_events: MessageWriter<PlayerDamageEvent>,
    mut mob_damage_events: MessageWriter<MobDamageEvent>,
) {
    for contact in contacts.read() {
        if contact.kind != ContactKind::Inside {
            continue;
        }

        let Ok((entity, burn, is_player, is_mob)) = burning.get_mut(contact.entity) else {
            continue;
        };

        if is_player {
            player_damage_events.write(PlayerDamageEvent {
                player_entity: entity,
                damage: 1,
                knock_back: None,
            });
        } else if is_mob {
            mob_damage_events.write(MobDamageEvent {
                mob_entity: entity,
                damage: 1,
            });
        }

        if let Some(mut burn) = burn {
            burn.remaining = burn.remaining.max(Duration::from_secs(8));
        } else {
            let particles = [
                (0.8, 0.8, 0.09),
                (1.13, 0.64, 0.06),
                (1.47, 0.48, 0.03),
                (1.8, 0.32, 0.0),
            ]
            .into_iter()
            .map(|(height, width, depth)| {
                commands
                    .spawn((
                        Particle {
                            texture: "blocks/fire_0.png".to_owned(),
                            color: Vec4::ONE,
                            animation_duration: Some(3.2),
                            vertical_billboard: true,
                            unlit: true,
                        },
                        Transform {
                            translation: DVec3::new(0.0, height, depth),
                            scale: DVec3::new(width, 1.6, 1.0),
                            ..default()
                        },
                        ChildOf(entity),
                    ))
                    .id()
            })
            .collect();

            commands.entity(entity).try_insert(Burn {
                remaining: Duration::from_secs(8),
                damage_timer: Duration::ZERO,
                particles,
            });
        }
    }

    for (entity, burn, is_player, is_mob) in burning.iter_mut() {
        let Some(mut burn) = burn else {
            continue;
        };

        if burn.damage_timer.is_zero() {
            if is_player {
                player_damage_events.write(PlayerDamageEvent {
                    player_entity: entity,
                    damage: 1,
                    knock_back: None,
                });
            } else if is_mob {
                mob_damage_events.write(MobDamageEvent {
                    mob_entity: entity,
                    damage: 1,
                });
            }

            burn.damage_timer = Duration::from_secs(1);
        }

        burn.damage_timer = burn.damage_timer.saturating_sub(time.delta());
        burn.remaining = burn.remaining.saturating_sub(time.delta());

        if burn.remaining.is_zero() {
            for particle in &burn.particles {
                commands.entity(*particle).despawn();
            }
            commands.entity(entity).remove::<Burn>();
        }
    }
}

fn tick_delay(rng: &mut Rng) -> Duration {
    Duration::from_secs_f32(TICK_INTERVAL * (0.5 + rng.next_f32()))
}

fn ignite(
    blocks: Res<Blocks>,
    config: Res<FireConfig>,
    world_map: Res<WorldMap>,
    mut ignitions: MessageReader<Ignition>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for ignition in ignitions.read() {
        if world_map.get_block(ignition.position) != Some(config.air) {
            continue;
        }

        let Some((block_id, block_state)) = config.fire_at(&blocks, &world_map, ignition.position)
        else {
            continue;
        };

        block_update_writer.write(BlockUpdate::Replace {
            position: ignition.position,
            block_id,
            block_state,
            block_data: None,
        });
    }
}

fn update_fire(
    blocks: Res<Blocks>,
    config: Res<FireConfig>,
    mut tick_schedule: ResMut<TickSchedule>,
    mut changed_blocks: MessageReader<ChangedBlockEvent>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
    mut rng: Local<Rng>,
) {
    for changed_block in changed_blocks.read() {
        for fire_offset in [
            IVec3::ZERO,
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Y,
            IVec3::NEG_Y,
            IVec3::Z,
            IVec3::NEG_Z,
        ] {
            let Some((block_id, block_state)) = changed_block[fire_offset] else {
                continue;
            };
            let Some(current) = config.from_block(block_id, block_state) else {
                continue;
            };

            let is_burning = |direction: BlockFace| -> Option<bool> {
                let offset = fire_offset + direction.offset();
                if offset.abs().max_element() > 1 {
                    return None;
                }

                let (neighbour_id, _) = changed_block[offset]?;
                Some(get_flammable(&blocks, neighbour_id, direction).is_some())
            };

            let faces = current.update(is_burning);
            let position = changed_block.position + fire_offset;

            let (new_id, new_state) = config.to_block(faces).unwrap_or((config.air, None));

            if new_id != block_id || new_state != block_state {
                block_update_writer.write(BlockUpdate::Replace {
                    position,
                    block_id: new_id,
                    block_state: new_state,
                    block_data: None,
                });
            } else if !tick_schedule.is_scheduled(position) {
                tick_schedule.schedule(position, block_id, tick_delay(&mut rng));
            }
        }
    }
}

fn block_burn(
    blocks: Res<Blocks>,
    config: Res<FireConfig>,
    world_map: Res<WorldMap>,
    mut tick_schedule: ResMut<TickSchedule>,
    mut ticks: MessageReader<ScheduledTick>,
    mut ignition_writer: MessageWriter<Ignition>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
    mut rng: Local<Rng>,
) {
    for tick in ticks.read() {
        if config.from_block(tick.block_id, None).is_none() {
            continue;
        }

        for direction in BlockFace::iter() {
            let position = tick.position + direction.offset();

            let Some(block_id) = world_map.get_block(position) else {
                continue;
            };
            let Some(flammable) = get_flammable(&blocks, block_id, direction) else {
                continue;
            };

            let Some(burn_time) = flammable.burn_time else {
                continue;
            };

            let burn_chance = TICK_INTERVAL / burn_time;

            if rng.next_f32() < flammable.spread * burn_chance {
                let offset = IVec3::new(
                    (rng.next_usize() % 3) as i32 - 1,
                    (rng.next_usize() % 3) as i32 - 1,
                    (rng.next_usize() % 3) as i32 - 1,
                );
                ignition_writer.write(Ignition {
                    position: tick.position + offset,
                });
            }

            if rng.next_f32() < burn_chance {
                let fire = if flammable.burns_into == config.air {
                    config.fire_at(&blocks, &world_map, position)
                } else {
                    None
                };

                let (block_id, block_state) = fire.unwrap_or((flammable.burns_into, None));

                block_update_writer.write(BlockUpdate::Replace {
                    position,
                    block_id,
                    block_state,
                    block_data: None,
                });
            }
        }

        tick_schedule.schedule(tick.position, tick.block_id, tick_delay(&mut rng));
    }
}
