use fmc::{
    blocks::BlockPosition,
    math::DVec3,
    models::{AnimationPlayer, Model, ModelId, ModelSystems, Models},
    networking::{NetworkMessage, Server},
    physics::Friction,
    physics::{Collider, shapes::Aabb},
    players::{Camera, Player},
    plugins::PluginMessage,
    prelude::*,
    protocol::{messages, plugins::PluginPacket},
    visibility::EntityMap,
    world::{
        ChangedBlockEvent, ChunkLoadEvent, ChunkSubscriptions, WorldMap,
        chunk::{Chunk, ChunkPosition},
    },
};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::world::blocks::Blocks;

pub(super) struct MovementPlugin;
impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugin_message::<MovementUpdate>()
            .add_systems(Update, (send_setup, movement_animations, update_velocity))
            .add_systems(Last, send_block_models.after(ModelSystems));
    }
}

/// Velocity of the player, measured from the position updates the client sends.
#[derive(Component)]
pub struct PlayerVelocity {
    pub velocity: DVec3,
    last_position: DVec3,
    last_update: std::time::Instant,
}

impl Default for PlayerVelocity {
    fn default() -> Self {
        Self {
            velocity: DVec3::ZERO,
            last_position: DVec3::MIN,
            last_update: std::time::Instant::now(),
        }
    }
}

pub(super) fn update_velocity(
    mut player_query: Query<&mut PlayerVelocity, With<Player>>,
    mut position_events: MessageReader<NetworkMessage<messages::PlayerPosition>>,
    mut latest_positions: Local<HashMap<Entity, (DVec3, bool)>>,
) {
    for position_update in position_events.read() {
        latest_positions
            .entry(position_update.player_entity)
            .and_modify(|(position, has_stopped)| {
                *has_stopped = position_update.position == *position;
                *position = position_update.position;
            })
            .or_insert((position_update.position, false));
    }

    for (player_entity, (position, has_stopped)) in latest_positions.drain() {
        let Ok(mut player_velocity) = player_query.get_mut(player_entity) else {
            continue;
        };

        let now = std::time::Instant::now();
        let velocity = (position - player_velocity.last_position)
            / now
                .duration_since(player_velocity.last_update)
                .as_secs_f64();

        player_velocity.velocity = if velocity.is_finite() && !has_stopped {
            velocity
        } else {
            DVec3::ZERO
        };
        player_velocity.last_position = position;
        player_velocity.last_update = now;
    }
}

#[derive(Deserialize)]
enum MovementUpdate {
    Moving(bool),
}

impl PluginPacket for MovementUpdate {
    const PLUGIN: &'static str = "movement";
}

fn movement_animations(
    models: Res<Models>,
    mut animation_players: Query<&mut AnimationPlayer, With<Player>>,
    mut updates: MessageReader<PluginMessage<MovementUpdate>>,
) {
    let model = models.get_config_by_name("player").unwrap();
    let walk = model.animations["walk"];
    let idle = model.animations["idle"];

    for update in updates.read() {
        let Ok(mut animation_player) = animation_players.get_mut(update.player_entity) else {
            continue;
        };

        match update.message {
            MovementUpdate::Moving(true) => {
                animation_player.play(walk).repeat().transition(idle, 0.3);
            }
            MovementUpdate::Moving(false) => {
                animation_player.play(idle).repeat().transition(walk, 0.3);
            }
        }
    }
}

#[derive(Serialize)]
pub enum MovementPluginPacket<'a> {
    Setup {
        blocks: Vec<CollisionConfig>,
        camera_offset: Vec3,
    },
    /// Changes the player's velocity
    Velocity(Vec3),
    /// Notifies the plugin of which models it should collide with.
    Models(&'a HashMap<ModelId, CollisionConfig>),
    /// Changes the game mode
    GameMode(u32),
}

impl PluginPacket for MovementPluginPacket<'_> {
    const PLUGIN: &'static str = "movement";
}

#[derive(Serialize)]
pub struct CollisionConfig {
    collider: Vec3Collider,
    friction: Vec3Friction,
    density: f32,
    force: Vec3,
    climbable: bool,
    is_model: bool,
    step_sounds: Vec<String>,
}

#[derive(Serialize)]
enum Vec3Collider {
    Single(Vec3Aabb),
    Multi(Vec<Vec3Aabb>),
}

impl From<&Collider> for Vec3Collider {
    fn from(collider: &Collider) -> Self {
        match collider {
            Collider::Single(aabb) => Vec3Collider::Single(aabb.into()),
            Collider::Multi(aabbs) => {
                Vec3Collider::Multi(aabbs.iter().map(|aabb| aabb.into()).collect())
            }
        }
    }
}

#[derive(Serialize)]
struct Vec3Aabb {
    center: Vec3,
    half_extents: Vec3,
}

impl From<&Aabb> for Vec3Aabb {
    fn from(aabb: &Aabb) -> Self {
        Vec3Aabb {
            center: aabb.center.as_vec3(),
            half_extents: aabb.half_extents.as_vec3(),
        }
    }
}

#[derive(Serialize)]
enum Vec3Friction {
    Surface {
        front: f32,
        back: f32,
        right: f32,
        left: f32,
        top: f32,
        bottom: f32,
    },
    Drag(f32),
}

impl From<&Friction> for Vec3Friction {
    fn from(friction: &Friction) -> Self {
        match friction {
            Friction::Surface {
                front,
                back,
                right,
                left,
                top,
                bottom,
            } => Vec3Friction::Surface {
                front: front.unwrap_or(0.0) as f32,
                back: back.unwrap_or(0.0) as f32,
                right: right.unwrap_or(0.0) as f32,
                left: left.unwrap_or(0.0) as f32,
                top: top.unwrap_or(0.0) as f32,
                bottom: bottom.unwrap_or(0.0) as f32,
            },
            Friction::Drag(drag) => Vec3Friction::Drag(*drag as f32),
        }
    }
}

fn send_setup(
    net: Res<Server>,
    blocks: Res<Blocks>,
    new_players: Query<(Entity, &Camera), Added<Player>>,
) {
    for (player_entity, camera) in new_players.iter() {
        // TODO: These can be pre-computed
        let block_collision_configs = blocks
            .configs()
            .iter()
            .map(|config| CollisionConfig {
                collider: Vec3Collider::from(&config.collider),
                friction: Vec3Friction::from(&config.friction),
                density: config.density as f32,
                force: config.force.as_vec3(),
                climbable: &config.name == "ladder",
                is_model: config.model.is_some(),
                step_sounds: config.sound.steps().to_vec(),
            })
            .collect();

        net.send_one(
            player_entity,
            MovementPluginPacket::Setup {
                blocks: block_collision_configs,
                camera_offset: camera.offset.as_vec3(),
            }
            .to_message(),
        );
    }
}

fn send_block_models(
    net: Res<Server>,
    blocks: Res<Blocks>,
    world_map: Res<WorldMap>,
    entity_map: Res<EntityMap>,
    chunk_subscriptions: Res<ChunkSubscriptions>,
    block_model_query: Query<&BlockPosition, With<Model>>,
    players: Query<(Entity, Ref<ChunkPosition>), With<Player>>,
    mut changed_blocks: MessageReader<ChangedBlockEvent>,
    mut loaded_chunks: MessageReader<ChunkLoadEvent>,
    mut nearby_models: Local<HashMap<ModelId, CollisionConfig>>,
) {
    let gather_models =
        |chunk_position: ChunkPosition, nearby_models: &mut HashMap<ModelId, CollisionConfig>| {
            nearby_models.clear();

            for chunk_position in chunk_position.neighbourhood() {
                for model_entity in entity_map.iter_entities(&chunk_position) {
                    // TODO: restricted to block models for now, but should include all models
                    let Ok(block_position) = block_model_query.get(model_entity) else {
                        continue;
                    };
                    let block_id = world_map.get_block(*block_position).unwrap();
                    let block_config = blocks.get_config(&block_id);

                    if block_config.is_solid() {
                        nearby_models.insert(
                            model_entity.index_u32() as ModelId,
                            CollisionConfig {
                                collider: Vec3Collider::from(&block_config.collider),
                                friction: Vec3Friction::from(&block_config.friction),
                                density: block_config.density as f32,
                                force: block_config.force.as_vec3(),
                                climbable: false,
                                is_model: true,
                                step_sounds: block_config.sound.steps().to_vec(),
                            },
                        );
                    }
                }
            }
        };

    // When a player moves over a chunk boundary
    for (player_entity, player_chunk_position) in players.iter() {
        if !player_chunk_position.is_changed() {
            continue;
        }

        gather_models(*player_chunk_position, &mut nearby_models);

        if nearby_models.is_empty() {
            continue;
        }

        net.send_one(
            player_entity,
            MovementPluginPacket::Models(&nearby_models).to_message(),
        )
    }

    for block_update in changed_blocks.read() {
        let from = blocks.get_config(&block_update.from.0);
        let to = blocks.get_config(&block_update.to.0);

        if from.model.is_none() && to.model.is_none() {
            continue;
        }

        let model_chunk_position = ChunkPosition::from(block_update.position);
        let Some(subscribers) = chunk_subscriptions.get_subscribers(&model_chunk_position) else {
            continue;
        };

        for player_entity in subscribers.iter() {
            let (_, player_chunk_position) = players.get(*player_entity).unwrap();
            if (*player_chunk_position - model_chunk_position)
                .abs()
                .cmple(IVec3::splat(Chunk::SIZE as i32))
                .all()
            {
                gather_models(*player_chunk_position, &mut nearby_models);
                net.send_one(
                    *player_entity,
                    MovementPluginPacket::Models(&nearby_models).to_message(),
                )
            }
        }
    }

    for new_chunk in loaded_chunks.read() {
        let Some(subscribers) = chunk_subscriptions.get_subscribers(&new_chunk.position) else {
            continue;
        };

        for player_entity in subscribers.iter() {
            let (_, player_chunk_position) = players.get(*player_entity).unwrap();
            if (*player_chunk_position - new_chunk.position)
                .abs()
                .cmple(IVec3::splat(Chunk::SIZE as i32))
                .all()
            {
                gather_models(*player_chunk_position, &mut nearby_models);
                net.send_one(
                    *player_entity,
                    MovementPluginPacket::Models(&nearby_models).to_message(),
                )
            }
        }
    }
}
