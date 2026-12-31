use std::{f32::consts::FRAC_PI_2, ops::Mul, time::Duration};

use fmc::{
    audio::{AudioPlayer, Sound},
    blocks::BlockPosition,
    contact::Contact,
    items::drop_table::DropTable,
    math::{DQuat, DVec2, DVec3},
    models::{AnimationPlayer, Model, ModelBones, ModelColor, ModelSystems, Models},
    physics::{Collider, Physics},
    players::{Camera, Player},
    prelude::*,
    random::{Rng, UniformDistribution},
    time::common_conditions::on_timer,
    visibility::Visibility,
    world::{
        ChunkSubscriptions, Surface, WorldMap,
        chunk::{Chunk, ChunkPosition},
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    items::{DroppedItem, Items},
    players::{GameMode, HandHits, HandSystems, Inventory},
    skybox::Clock,
    world::blocks::Blocks,
};

pub mod chicken;
pub mod cow;
pub mod creeper;
mod pathfinding;
pub mod pig;
pub mod sheep;
pub mod skeleton;
pub mod spider;
pub mod zombie;

const MIN_DISTANCE: f64 = 24.0 * 24.0;
// TODO: Should this use the simulation distance? There's really no use in having
// random mobs be simulated far away, and if fills up the mob cap so there won't be any
// near players.
const MAX_DISTANCE: f64 = (Chunk::SIZE as f64 * 4.0) * (Chunk::SIZE as f64 * 4.0);

pub struct MobsPlugin;
impl Plugin for MobsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Mobs::default())
            .insert_resource(RandomMobs::default())
            .add_message::<MobDamageEvent>()
            .add_plugins(zombie::ZombiePlugin)
            .add_plugins(skeleton::SkeletonPlugin)
            .add_plugins(cow::CowPlugin)
            .add_plugins(sheep::SheepPlugin)
            .add_plugins(pig::PigPlugin)
            .add_plugins(chicken::ChickenPlugin)
            .add_plugins(creeper::CreeperPlugin)
            .add_plugins(spider::SpiderPlugin)
            .add_systems(
                Update,
                (
                    spawn_hostile_random_mobs.run_if(on_timer(Duration::from_secs(1))),
                    spawn_friendly_random_mobs.run_if(on_timer(Duration::from_secs(20))),
                    increment_mob_caps.before(MobSystems::Despawn),
                    remove_despawned_mobs.in_set(MobSystems::Despawn),
                    despawn_mobs
                        .run_if(on_timer(Duration::from_secs(1)))
                        .after(MobSystems::Despawn),
                    handle_hand_hits.after(HandSystems),
                    damage_mobs.after(MobSystems::Despawn),
                    play_random_sound,
                    look_around,
                    wander,
                    targeting,
                ),
            )
            .add_systems(PostUpdate, play_mob_animations.before(ModelSystems));
    }
}

#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum MobSystems {
    Despawn,
}

pub type MobId = usize;

#[derive(Component)]
#[require(Transform, Contact)]
pub struct Mob {
    pub id: MobId,
    pub despawn: bool,
    // The below fields are set dynamically.
    //
    // Each mob gets assigned an owner whose mobcap they count towards.
    owner: Entity,
    // If the mob spawns below y < 0
    underground: bool,
}

impl Mob {
    pub fn new(id: MobId) -> Self {
        Self {
            id,
            despawn: false,
            owner: Entity::PLACEHOLDER,
            underground: false,
        }
    }
}

#[derive(Component)]
#[require(AnimationPlayer)]
pub struct MobAnimations {
    pub idle: &'static str,
    pub walk: &'static str,
    pub transition_time: f32,
    playing: Option<u32>,
}

impl MobAnimations {
    pub fn new(idle: &'static str, walk: &'static str, transition_time: f32) -> Self {
        Self {
            idle,
            walk,
            transition_time,
            playing: None,
        }
    }

    pub fn set(&mut self, idle: &'static str, walk: &'static str, transition_time: f32) {
        self.idle = idle;
        self.walk = walk;
        self.transition_time = transition_time;
    }
}

impl Default for MobAnimations {
    fn default() -> Self {
        Self::new("idle", "walk", 0.15)
    }
}

fn play_mob_animations(
    models: Res<Models>,
    mut mobs: Query<
        (
            &Model,
            &pathfinding::PathFinder,
            &MobHealth,
            &mut MobAnimations,
            &mut AnimationPlayer,
        ),
        Or<(
            Changed<pathfinding::PathFinder>,
            Changed<MobAnimations>,
            Changed<MobHealth>,
        )>,
    >,
) {
    for (model, path_finder, health, mut animations, mut animation_player) in mobs.iter_mut() {
        let Model::Asset(model_id) = model else {
            continue;
        };

        // TODO: Mobs should have a separate "damage" animation. Play it on repeat until
        // invincibility is over. If dead, only play it once.
        let name = if path_finder.has_goal() || (health.is_invincible() && !health.is_dead()) {
            animations.walk
        } else {
            animations.idle
        };
        let animation = models.get_config(model_id).animations[name];

        match animations.playing {
            Some(playing) if playing == animation => continue,
            Some(playing) => {
                animation_player
                    .play(animation)
                    .repeat()
                    .transition(playing, animations.transition_time);
            }
            None => {
                animation_player.play(animation).repeat();
            }
        }

        animations.playing = Some(animation);
    }
}

#[derive(Clone, Copy)]
pub enum MobKind {
    Friendly,
    Hostile,
}

pub struct MobConfig {
    pub kind: MobKind,
    pub spawn_function: Box<dyn Fn(&mut EntityCommands) + Send + Sync + 'static>,
    pub sounds: MobSoundCollection,
    pub drop_tables: Vec<DropTable>,
}

#[derive(Resource, Default)]
pub struct Mobs {
    configs: Vec<MobConfig>,
}

impl Mobs {
    pub fn add_mob(&mut self, mob_config: MobConfig) -> MobId {
        let id = self.configs.len();
        self.configs.push(mob_config);
        id
    }

    pub fn get_config(&self, mob_id: MobId) -> &MobConfig {
        &self.configs[mob_id]
    }
}

// A *loose* cap on how many mobs can be spawned near a player. Each player has its own MobCap.
// When two players are within the simulation distance of each other their caps are added together.
#[derive(Component, Default, Clone, Copy)]
pub struct MobCap {
    friendly: MobCount,
    hostile: MobCount,
}

#[derive(Default, Clone, Copy)]
struct MobCount {
    surface: u32,
    underground: u32,
}

impl MobCount {
    fn get(&self, underground: bool) -> u32 {
        if underground {
            self.underground
        } else {
            self.surface
        }
    }

    fn get_mut(&mut self, underground: bool) -> &mut u32 {
        if underground {
            &mut self.underground
        } else {
            &mut self.surface
        }
    }
}

impl MobCap {
    const FRIENDLY_CAPACITY: MobCount = MobCount {
        surface: 12,
        underground: 0,
    };
    const HOSTILE_CAPACITY: MobCount = MobCount {
        surface: 35,
        underground: 35,
    };

    fn add(&mut self, kind: MobKind, underground: bool) {
        match kind {
            MobKind::Friendly => *self.friendly.get_mut(underground) += 1,
            MobKind::Hostile => *self.hostile.get_mut(underground) += 1,
        }
    }

    fn remove(&mut self, kind: MobKind, underground: bool) {
        let count = match kind {
            MobKind::Friendly => self.friendly.get_mut(underground),
            MobKind::Hostile => self.hostile.get_mut(underground),
        };
        *count = count.saturating_sub(1);
    }

    fn at_capacity(&self, kind: MobKind, underground: bool) -> bool {
        let (count, capacity) = match kind {
            MobKind::Friendly => (self.friendly, Self::FRIENDLY_CAPACITY),
            MobKind::Hostile => (self.hostile, Self::HOSTILE_CAPACITY),
        };
        count.get(underground) >= capacity.get(underground)
    }

    // TODO: This should probably be within some simulation distance and not render distance
    //
    // When players get within render distance of each other, their mob caps are combined so as to not
    // spawn double the mobs when they are close to each other.
    fn combined(
        chunk_subscriptions: &ChunkSubscriptions,
        mob_caps: &Query<&MobCap>,
        chunk_position: &ChunkPosition,
    ) -> Self {
        let mut combined = Self::default();

        if let Some(subscribers) = chunk_subscriptions.get_subscribers(chunk_position) {
            for mob_cap in mob_caps.iter_many(subscribers).matched() {
                combined.friendly.surface += mob_cap.friendly.surface;
                combined.friendly.underground += mob_cap.friendly.underground;
                combined.hostile.surface += mob_cap.hostile.surface;
                combined.hostile.underground += mob_cap.hostile.underground;
            }
        }

        combined
    }
}

#[derive(Resource, Default)]
pub struct RandomMobs {
    hostile: Vec<(u32, MobId)>,
    friendly: Vec<(u32, MobId)>,
}

impl RandomMobs {
    fn add_hostile(&mut self, count: u32, mob_id: MobId) {
        self.hostile.push((count, mob_id));
    }

    fn add_friendly(&mut self, count: u32, mob_id: MobId) {
        self.friendly.push((count, mob_id));
    }

    fn choose_friendly(&self, rng: &mut Rng) -> (u32, MobId) {
        let index = rng.next_usize() % self.friendly.len();
        self.friendly[index]
    }

    fn choose_hostile(&self, rng: &mut Rng) -> (u32, MobId) {
        let index = rng.next_usize() % self.hostile.len();
        self.hostile[index]
    }
}

fn spawn_friendly_random_mobs(
    mut commands: Commands,
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    mobs: Res<Mobs>,
    clock: Res<Clock>,
    random_mobs: Res<RandomMobs>,
    chunk_subscriptions: Res<ChunkSubscriptions>,
    players: Query<(&Transform, &ChunkPosition), With<Player>>,
    mob_caps: Query<&MobCap>,
    mut rng: Local<Rng>,
) {
    if clock.is_night() {
        return;
    }

    let grass = blocks.get_id("grass");
    let air = blocks.get_id("air");

    for (_, chunk_position) in players.iter() {
        let combined_cap = MobCap::combined(&chunk_subscriptions, &mob_caps, chunk_position);
        if combined_cap.at_capacity(MobKind::Friendly, false) {
            continue;
        }

        let chunk_size = Chunk::SIZE as i32;
        let chunk_x = rng.next_i32() % 4 * chunk_size;
        let chunk_z = rng.next_i32() % 4 * chunk_size;
        let center_x = rng.next_usize() % Chunk::SIZE;
        let center_z = rng.next_usize() % Chunk::SIZE;

        let Some((spawn_chunk, surface)) = (-4..=4).rev().find_map(|chunk_y| {
            let spawn_chunk =
                *chunk_position + ChunkPosition::new(chunk_x, chunk_y * chunk_size, chunk_z);

            // To avoid creating a surface for chunks we know can't spawn a mob we only check the
            // surface capacity for friendly mobs. We have to guard against spawning underground or
            // they would be able to spawn forever.
            if spawn_chunk.y < 0 {
                return None;
            }

            let chunk = world_map.get_chunk(&spawn_chunk)?;
            let surface = Surface::new(chunk, &[grass], air);
            if surface[[center_x, center_z]].is_some() {
                Some((spawn_chunk, surface))
            } else {
                None
            }
        }) else {
            continue;
        };

        let (group_size, mob_id) = random_mobs.choose_friendly(&mut rng);

        let mob_config = mobs.get_config(mob_id);

        for _ in 0..group_size {
            let x = (center_x as i32 + rng.next_i32() % 4).clamp(0, chunk_size - 1);
            let z = (center_z as i32 + rng.next_i32() % 4).clamp(0, chunk_size - 1);

            let Some((y, _)) = surface[[x as usize, z as usize]] else {
                continue;
            };

            let block_position =
                BlockPosition::from(spawn_chunk) + BlockPosition::new(x, y as i32 + 1, z);
            let spawn_position = block_position.as_dvec3() + DVec3::new(0.5, 0.0, 0.5);

            let nearest_player = chunk_subscriptions
                .get_subscribers(&spawn_chunk)
                .into_iter()
                .flatten()
                .filter_map(|player| players.get(*player).ok())
                .map(|(transform, _)| transform.translation.distance_squared(spawn_position))
                .fold(f64::MAX, f64::min);
            if nearest_player < MIN_DISTANCE || nearest_player >= MAX_DISTANCE {
                continue;
            }

            let mut entity_commands = commands.spawn((
                Mob::new(mob_id),
                Transform::from_translation(spawn_position),
            ));

            (mob_config.spawn_function)(&mut entity_commands);
        }
    }
}

fn spawn_hostile_random_mobs(
    mut commands: Commands,
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    mobs: Res<Mobs>,
    clock: Res<Clock>,
    random_mobs: Res<RandomMobs>,
    chunk_subscriptions: Res<ChunkSubscriptions>,
    players: Query<(&Transform, &ChunkPosition), With<Player>>,
    mob_caps: Query<&MobCap>,
    mut rng: Local<Rng>,
) {
    for (_, chunk_position) in players.iter() {
        let combined_cap = MobCap::combined(&chunk_subscriptions, &mob_caps, chunk_position);

        let range = UniformDistribution::<i32>::new(-3, 3);
        let offset = IVec3::new(
            range.sample(&mut rng),
            range.sample(&mut rng),
            range.sample(&mut rng),
        );
        let spawn_chunk = *chunk_position + ChunkPosition::from(offset * Chunk::SIZE as i32);
        let underground = spawn_chunk.y < 0;

        // Hostile mobs are only spawned if they're underground or it's night time
        if !underground && !clock.is_night() {
            continue;
        }

        if combined_cap.at_capacity(MobKind::Hostile, underground) {
            continue;
        }

        let Some(chunk) = world_map.get_chunk(&spawn_chunk) else {
            continue;
        };

        let grass = blocks.get_id("grass");
        let stone = blocks.get_id("stone");
        let air = blocks.get_id("air");
        let surface_blocks = [grass, stone];
        let surface = Surface::new(chunk, &surface_blocks, air);

        let (group_size, mob_id) = random_mobs.choose_hostile(&mut rng);

        let mob_config = mobs.get_config(mob_id);

        for _ in 0..group_size {
            let x = rng.next_usize() % Chunk::SIZE;
            let z = rng.next_usize() % Chunk::SIZE;

            let Some((y, _)) = surface[[x, z]] else {
                continue;
            };

            let block_position = BlockPosition::from(spawn_chunk)
                + BlockPosition::new(x as i32, y as i32 + 1, z as i32);
            if world_map.get_block(block_position + IVec3::Y) != Some(air) {
                continue;
            }

            let spawn_position = block_position.as_dvec3() + DVec3::new(0.5, 0.0, 0.5);

            let nearest_player = chunk_subscriptions
                .get_subscribers(&spawn_chunk)
                .into_iter()
                .flatten()
                .filter_map(|player| players.get(*player).ok())
                .map(|(transform, _)| transform.translation.distance_squared(spawn_position))
                .fold(f64::MAX, f64::min);
            if nearest_player < MIN_DISTANCE || nearest_player >= MAX_DISTANCE {
                continue;
            }

            let mut entity_commands = commands.spawn((
                Mob::new(mob_id),
                Transform::from_translation(spawn_position),
            ));

            (mob_config.spawn_function)(&mut entity_commands);
        }
    }
}

// Assigns new mobs to the closest player's cap for the lifetime of the mob.
fn increment_mob_caps(
    mobs: Res<Mobs>,
    chunk_subscriptions: Res<ChunkSubscriptions>,
    mut mob_query: Query<(&mut Mob, &Transform), Added<Mob>>,
    mut player_query: Query<(&Transform, &mut MobCap), With<Player>>,
) {
    for (mut mob, mob_transform) in mob_query.iter_mut() {
        let chunk_position = ChunkPosition::from(mob_transform.translation);

        let mut closest_player = None;
        let mut closest_distance = f64::MAX;
        for player_entity in chunk_subscriptions
            .get_subscribers(&chunk_position)
            .into_iter()
            .flatten()
        {
            let Ok((player_transform, _)) = player_query.get(*player_entity) else {
                continue;
            };
            let distance = player_transform
                .translation
                .distance_squared(mob_transform.translation);
            if distance < closest_distance {
                closest_player = Some(*player_entity);
                closest_distance = distance;
            }
        }

        let Some(owner) = closest_player else {
            continue;
        };

        mob.owner = owner;
        mob.underground = chunk_position.y < 0;

        let (_, mut mob_cap) = player_query.get_mut(owner).unwrap();
        mob_cap.add(mobs.get_config(mob.id).kind, mob.underground);
    }
}

fn despawn_mobs(
    chunk_subscriptions: Res<ChunkSubscriptions>,
    mut mob_query: Query<(&mut Mob, &Transform)>,
    player_query: Query<&Transform, With<Player>>,
) {
    'outer: for (mut mob, mob_transform) in mob_query.iter_mut() {
        let chunk_position = ChunkPosition::from(mob_transform.translation);
        let Some(subscribers) = chunk_subscriptions.get_subscribers(&chunk_position) else {
            // If there are no subscribers, the chunk isn't loaded anymore, instantly despawn
            mob.despawn = true;
            continue;
        };

        for player_entity in subscribers {
            let player_transform = player_query.get(*player_entity).unwrap();
            let distance = player_transform
                .translation
                .distance_squared(mob_transform.translation);

            if distance < MAX_DISTANCE {
                continue 'outer;
            }
        }

        mob.despawn = true;
    }
}

fn remove_despawned_mobs(
    mut commands: Commands,
    mobs: Res<Mobs>,
    mob_query: Query<(Entity, &Mob), Changed<Mob>>,
    mut mob_caps: Query<&mut MobCap>,
) {
    for (entity, mob) in mob_query.iter() {
        if !mob.despawn {
            continue;
        }

        if let Ok(mut mob_cap) = mob_caps.get_mut(mob.owner) {
            mob_cap.remove(mobs.get_config(mob.id).kind, mob.underground);
        }

        commands.entity(entity).despawn();
    }
}

#[derive(Default)]
pub struct MobSoundCollection {
    random: Vec<String>,
    damage: Vec<String>,
    death: Vec<String>,
}

/// Plays a random sound from the mob's [MobSoundCollection] at random intervals
#[derive(Component)]
pub struct MobRandomSound {
    rng: Rng,
    timer: Timer,
}

impl Default for MobRandomSound {
    fn default() -> Self {
        let mut new = Self {
            rng: Rng::default(),
            timer: Timer::default(),
        };
        new.reset_timer();
        new
    }
}

impl MobRandomSound {
    fn reset_timer(&mut self) {
        self.timer = Timer::from_seconds(
            UniformDistribution::new(6.0, 9.0).sample(&mut self.rng),
            TimerMode::Once,
        );
    }
}

#[derive(Component, Serialize, Deserialize, Clone)]
pub struct MobHealth {
    hearts: u32,
    max: u32,
    invincibility: Option<Timer>,
}

impl MobHealth {
    fn new(hearts: u32) -> Self {
        Self {
            hearts,
            max: hearts,
            invincibility: None,
        }
    }

    fn heal(&mut self, healing: u32) {
        self.hearts = self.hearts.saturating_add(healing).min(self.max);
    }

    fn damage(&mut self, damage: u32) {
        self.hearts = self.hearts.saturating_sub(damage);
    }

    pub fn is_dead(&self) -> bool {
        self.hearts == 0
    }

    fn is_invincible(&self) -> bool {
        self.invincibility.is_some()
    }

    pub fn damageable(&self) -> bool {
        !self.is_dead() && !self.is_invincible()
    }

    fn tick_invincibility(&mut self, delta: Duration) -> bool {
        if let Some(timer) = &mut self.invincibility {
            timer.tick(delta);
            if timer.just_finished() {
                self.invincibility = None;
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    fn set_invincible(&mut self, time: f32) {
        self.invincibility = Some(Timer::from_seconds(time, TimerMode::Once));
    }
}

fn handle_hand_hits(
    items: Res<Items>,
    player_inventory_query: Query<(&Inventory, &Camera), With<Player>>,
    mob_hits: Query<(Entity, &HandHits), (With<Mob>, Changed<HandHits>)>,
    mut damage_events: MessageWriter<MobDamageEvent>,
) {
    for (mob_entity, hits) in mob_hits.iter() {
        for player in hits.iter() {
            let (inventory, camera) = player_inventory_query.get(player).unwrap();
            let damage = if let Some(item) = inventory.held_item_stack().item() {
                items.get_config(&item.id).damage.unwrap_or(5)
            } else {
                5
            };

            let horizontal = camera.forward().xz().normalize() * 5.0;
            let knock_back = DVec3::new(horizontal.x, 7.0, horizontal.y);

            damage_events.write(MobDamageEvent {
                mob_entity,
                damage,
                knock_back: Some(knock_back),
            });
        }
    }
}

#[derive(Message)]
pub struct MobDamageEvent {
    pub mob_entity: Entity,
    pub damage: u32,
    pub knock_back: Option<DVec3>,
}

const INVINCIBILITY_TIME: f64 = 0.5;

fn damage_mobs(
    mut commands: Commands,
    audio: AudioPlayer,
    time: Res<Time>,
    mobs: Res<Mobs>,
    mut mob_query: Query<(
        &mut Mob,
        &mut MobHealth,
        &mut Transform,
        &mut ModelColor,
        &mut Physics,
    )>,
    mut damage_events: MessageReader<MobDamageEvent>,
    mut rng: Local<Rng>,
) {
    for (mut mob, mut health, mut mob_transform, mut color, _) in mob_query.iter_mut() {
        if !health.is_invincible() {
            continue;
        };

        let finished = health.tick_invincibility(time.delta());

        if health.is_dead()
            && let Some(timer) = &health.invincibility
        {
            let config = mobs.get_config(mob.id);

            let delta = (timer.elapsed_secs_f64() / 0.25).min(1.0);
            let mut r = mob_transform.rotation;
            r.z = 0.0;
            r.x = 0.0;
            r = r.normalize();
            mob_transform.rotation = r.slerp(
                r * DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2),
                delta,
            );
        }

        if finished {
            if health.is_dead() {
                mob.despawn = true;
            }

            color.remove("damage");
        }
    }

    for damage_event in damage_events.read() {
        let Ok((mob, mut health, transform, mut color, mut physics)) =
            mob_query.get_mut(damage_event.mob_entity)
        else {
            continue;
        };

        if !health.damageable() {
            continue;
        }

        if let Some(knock_back) = damage_event.knock_back {
            physics.velocity = knock_back;
        }

        health.damage(damage_event.damage);

        let config = mobs.get_config(mob.id);

        if health.is_dead() {
            // Use the invincibility to keep the entity alive so the death animation can be shown.
            health.set_invincible(1.0);

            for drop_table in &config.drop_tables {
                let Some(mut dropped) = drop_table.drop(&mut rng) else {
                    continue;
                };

                while let Some(item_stack) = dropped.pop() {
                    let random_direction = (rng.next_f32() * std::f32::consts::TAU) as f64;
                    let velocity_x = random_direction.sin() as f64 * 3.5 * rng.next_f32() as f64;
                    let velocity_z = random_direction.cos() as f64 * 3.5 * rng.next_f32() as f64;
                    let velocity_y = 8.5;
                    commands.spawn((
                        DroppedItem::new(item_stack),
                        transform.clone(),
                        Physics {
                            velocity: DVec3::new(velocity_x, velocity_y, velocity_z),
                            ..default()
                        },
                    ));
                }
            }
        } else {
            health.set_invincible(INVINCIBILITY_TIME as f32);
        }

        color.set("damage", Vec4::new(1.0, 0.52, 0.52, 1.0));

        if health.is_dead() && !config.sounds.death.is_empty() {
            let sound_index = rng.next_usize() % config.sounds.death.len();
            audio.play_at(
                transform.translation,
                Sound::new(&config.sounds.death[sound_index])
                    .with_speed(0.8 + 0.4 * rng.next_f32()),
            );
        } else if !config.sounds.damage.is_empty() {
            let sound_index = rng.next_usize() % config.sounds.damage.len();
            audio.play_at(
                transform.translation,
                Sound::new(&config.sounds.damage[sound_index])
                    .with_speed(0.8 + 0.4 * rng.next_f32()),
            );
        }
    }
}

fn play_random_sound(
    audio: AudioPlayer,
    time: Res<Time>,
    mobs: Res<Mobs>,
    mut mob_query: Query<(&Mob, &GlobalTransform, &Visibility, &mut MobRandomSound)>,
) {
    for (mob, transform, visibility, mut random_sound) in mob_query.iter_mut() {
        if !visibility.is_visible() {
            continue;
        }

        let mob_config = mobs.get_config(mob.id);

        random_sound.timer.tick(time.delta());
        if random_sound.timer.just_finished() {
            random_sound.reset_timer();

            let sounds = &mob_config.sounds.random;

            if sounds.is_empty() {
                warn!(
                    "MobSoundPlayer is added to an entity, but the SoundHandle attached doesn't have any random sounds registered."
                );
                continue;
            }

            let sound_index = random_sound.rng.next_usize() % sounds.len();
            audio.play_at(transform.translation(), Sound::new(&sounds[sound_index]));
        }
    }
}

#[derive(Component, Default)]
struct MobHead {
    position: DVec3,
    target: Option<DVec3>,
    // Max rotation for the head
    max_yaw: f32,
    max_pitch: f32,
    follow_player: bool,
    // Goal rotation
    goal_yaw: f32,
    goal_pitch: f32,
    // Current head rotation
    yaw: f32,
    pitch: f32,
}

impl MobHead {
    pub fn new(head_position: DVec3, max_yaw: f32, max_pitch: f32) -> Self {
        Self {
            position: head_position,
            target: None,
            max_yaw,
            max_pitch,
            follow_player: false,
            goal_yaw: 0.0,
            goal_pitch: 0.0,
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    pub fn look_at(&mut self, position: Option<DVec3>) {
        self.target = position;
    }
}

fn look_around(
    time: Res<Time>,
    models: Res<Models>,
    mut mob_query: Query<(
        &mut Transform,
        &mut MobHead,
        &Physics,
        &Model,
        &mut ModelBones,
        &MobHealth,
        Option<&Target>,
    )>,
    mut rng: Local<Rng>,
) {
    for (mut transform, mut head, physics, model, mut model_bones, health, maybe_target) in
        mob_query.iter_mut()
    {
        if health.is_dead() {
            continue;
        }

        let target = if let Some(target) = head.target {
            // If the head is explicitly set to look at something, that takes precedence.
            Some(target)
        } else if let Some(target) = maybe_target
            && target.get().is_some()
        {
            // Otherwise if the mob has a target we look at that instead.
            Some(target.last_position)
        } else {
            None
        };

        // First we determine which way the head should be rotated. If the mob is standing still,
        // we also rotate the body.
        if let Some(target) = target {
            let head_position = transform.translation + transform.rotation * head.position;
            let mut head_transform = Transform::from_translation(head_position);
            head_transform.look_at(target, DVec3::Y);
            let (yaw, pitch, _) = head_transform.rotation.to_euler(EulerRot::YXZ);
            head.goal_yaw = yaw as f32;
            head.goal_pitch = (pitch as f32).clamp(-head.max_pitch, head.max_pitch);
        } else if rng.next_f32() < time.delta_secs() / 0.5 {
            if physics.velocity == DVec3::ZERO {
                let head_yaw = UniformDistribution::new(-FRAC_PI_2, FRAC_PI_2).sample(&mut rng);
                head.goal_yaw += head_yaw;
                head.goal_pitch = 0.0;
            } else {
                // While the mob is moving, rotate the head in random directions
                let (yaw, _, _) = transform.rotation.to_euler(EulerRot::YXZ);
                let head_yaw =
                    UniformDistribution::new(-head.max_yaw, head.max_yaw).sample(&mut rng);

                head.goal_yaw = yaw as f32 + head_yaw;
                head.goal_pitch = 0.0;
            }
        }

        // Determine the amount of rotation needed to arrive at the goal.
        let remaining_yaw = transform
            // We want the rotation relative to [1.0, 0.0]
            .right()
            .xz()
            .as_vec2()
            // Vec3 rotate clockwise because -Vec3::Z is forwards while Vec2 rotates counter
            // clockwise, so it needs to be inverted.
            .mul(Vec2::new(1.0, -1.0))
            .angle_to(Vec2::from_angle(head.goal_yaw - head.yaw));
        let remaining_pitch = head.goal_pitch - head.pitch;

        if remaining_yaw.abs() < f32::EPSILON && remaining_pitch.abs() < f32::EPSILON {
            continue;
        }

        // Limit the amount of rotation per tick
        let yaw = (time.delta_secs() * std::f32::consts::PI)
            .min(remaining_yaw.abs())
            .copysign(remaining_yaw);
        let pitch = (time.delta_secs() * std::f32::consts::PI)
            .min(remaining_pitch.abs())
            .copysign(remaining_pitch);

        if (head.yaw + yaw < head.max_yaw && head.yaw + yaw > -head.max_yaw)
            || head.pitch.abs() < head.goal_pitch.abs()
        {
            head.yaw = (head.yaw + yaw).clamp(-head.max_yaw, head.max_yaw);
            head.pitch = (head.pitch + pitch).clamp(-head.max_pitch, head.max_pitch);

            let Model::Asset(model_id) = model else {
                unreachable!()
            };

            let model_config = models.get_config(model_id);

            let Some(bone) = model_config.bones.get("head") else {
                warn!("Missing 'head' bone");
                continue;
            };

            let rotation =
                DQuat::from_rotation_y(head.yaw as f64) * DQuat::from_rotation_x(head.pitch as f64);

            model_bones.set_transform(*bone, Transform::from_rotation(rotation));
        } else if physics.velocity == DVec3::ZERO {
            transform.rotation = transform.rotation * DQuat::from_rotation_y(yaw as f64);
        }
    }
}

#[derive(Component)]
struct Wanderer {
    timer: Timer,
    min_time: f32,
    max_time: f32,
    rng: Rng,
}

impl Wanderer {
    fn new(min_time: f32, max_time: f32) -> Self {
        let mut wanderer = Self {
            timer: Timer::default(),
            min_time,
            max_time,
            rng: Rng::default(),
        };
        wanderer.reset_timer();

        wanderer
    }

    fn disable(&mut self) {
        self.timer.finish();
    }

    fn enable(&mut self) {
        self.reset_timer();
    }

    fn reset_timer(&mut self) {
        self.timer = Timer::from_seconds(
            UniformDistribution::new(self.min_time, self.max_time).sample(&mut self.rng),
            TimerMode::Once,
        );
    }
}

fn wander(
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    time: Res<Time>,
    mut wanderers: Query<(
        &mut Wanderer,
        &mut pathfinding::PathFinder,
        &GlobalTransform,
    )>,
    mut rng: Local<Rng>,
) {
    for (mut wanderer, mut path_finder, transform) in wanderers.iter_mut() {
        if path_finder.has_goal() || wanderer.timer.is_finished() {
            continue;
        }

        wanderer.timer.tick(time.delta());
        if wanderer.timer.just_finished() {
            wanderer.reset_timer();
        } else {
            continue;
        }

        let grass_id = blocks.get_id("grass");

        let wander_distance = UniformDistribution::new(-8i32, 8);

        let mut potential_blocks = Vec::with_capacity(10);
        let forward = transform.forward().xz();
        for _ in 0..10 {
            let mut x = wander_distance.sample(&mut rng);
            let y = wander_distance.sample(&mut rng);
            let mut z = wander_distance.sample(&mut rng);

            // Only wander in the direction(180 degrees) the mob is looking
            if forward.dot(DVec2::new(x as f64, z as f64)) < 0.0 {
                x = -x;
                z = -z;
            }

            let block_position =
                BlockPosition::from(transform.translation()) + BlockPosition::new(x, y, z);

            let chunk_position = ChunkPosition::from(block_position);
            let Some(chunk) = world_map.get_chunk(&chunk_position) else {
                continue;
            };

            // TODO: This is much the same as [fmc::world::Surface]. It is too expensive to
            // construct for each position, but maybe it should be precomputed and stored in the
            // chunk? There are many things that make use of it.
            let chunk_index_xz = block_position.as_chunk_index() & !0b1111;
            for y in (0..Chunk::SIZE).rev() {
                let chunk_index = chunk_index_xz | y;
                let block_id = chunk[chunk_index];

                if !blocks.get_config(&block_id).is_solid() {
                    continue;
                }

                let mut score = 0;
                if block_id == grass_id {
                    score += 1
                };

                // Stay out of caves and water
                if chunk_position.y + y as i32 > 0 {
                    score += 2;
                }

                let position = BlockPosition::from(chunk_position)
                    + BlockPosition::from(chunk_index)
                    + BlockPosition::new(0, 1, 0);
                potential_blocks.push((score, position));
                break;
            }
        }

        potential_blocks.sort_by_key(|(score, _)| *score);
        let Some((_, best_position)) = potential_blocks.last() else {
            return;
        };

        let goal = best_position.as_dvec3() + DVec3::new(0.5, 0.0, 0.5);
        path_finder.find_path(&world_map, &blocks, transform.translation(), goal);
    }
}

#[derive(Component, Default)]
struct Target {
    // Last position the target was seen at
    last_position: DVec3,
    target: Option<Entity>,
    in_line_of_sight: bool,
}

impl Target {
    fn get(&self) -> Option<Entity> {
        self.target
    }

    fn set(&mut self, target: Option<Entity>) {
        self.in_line_of_sight = target.is_some();
        self.target = target;
    }
}

fn targeting(
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    player_query: Query<(Entity, &GameMode, &Transform, &Camera), With<Player>>,
    mob_query: Query<(Entity, &Transform, &MobHead), With<Mob>>,
    mut target_query: Query<(&mut Target, &Transform, &MobHead)>,
) {
    fn has_line_of_sight(
        head_position: &DVec3,
        other_head_position: &DVec3,
        world_map: &WorldMap,
        blocks: &Blocks,
    ) -> bool {
        const MAX_DISTANCE: f64 = 16.0;
        if head_position.distance(*other_head_position) > MAX_DISTANCE {
            return false;
        }

        let mut head = Transform {
            translation: *head_position,
            ..default()
        };
        head.look_at(*other_head_position, DVec3::Y);

        let other_block_position = BlockPosition::from(*other_head_position);

        let mut raycast = world_map.raycast(&head, MAX_DISTANCE);
        while let Some(block_id) = raycast.next_block() {
            if blocks.get_config(&block_id).is_solid() {
                return false;
            } else if raycast.position() == other_block_position {
                return true;
            }
        }

        // Might be some precision error?
        return false;
    }

    for (mut target, transform, mob_head) in target_query.iter_mut() {
        if let Some(target_entity) = target.get() {
            // If it already has a target, check that it's still a viable target and then check if
            // there's a line of sight to it.
            let head_position = transform.translation + mob_head.position;

            let other_head_position = if let Ok((_, game_mode, player_transform, camera)) =
                player_query.get(target_entity)
            {
                if *game_mode != GameMode::Survival {
                    target.set(None);
                    continue;
                }

                player_transform.translation + camera.offset
            } else if let Ok((_, other_transform, other_mob_head)) = mob_query.get(target_entity) {
                other_transform.translation + other_mob_head.position
            } else {
                // Mob despawned or player disconnected
                target.set(None);
                continue;
            };

            // Lose interest if distance greater than 20 blocks
            if head_position.distance_squared(other_head_position) > 400.0 {
                target.set(None);
                continue;
            }

            if has_line_of_sight(&head_position, &other_head_position, &world_map, &blocks) {
                target.in_line_of_sight = true;
                target.last_position = other_head_position;
            } else {
                target.in_line_of_sight = false;
            }
        } else {
            let head_position = transform.translation + mob_head.position;
            // TODO: Only test the players that are subscribed to the chunk the mob is in
            for (player_entity, game_mode, player_transform, camera) in player_query.iter() {
                if *game_mode != GameMode::Survival
                    || player_transform
                        .translation
                        .distance_squared(transform.translation)
                        > 400.0
                    || transform
                        .forward()
                        .dot(player_transform.translation - transform.translation)
                        < 0.0
                {
                    // Target if in survival mode, less than 20 blocks away, facing the player
                    continue;
                }

                let player_head_position = player_transform.translation + camera.offset;
                if has_line_of_sight(&head_position, &player_head_position, &world_map, &blocks) {
                    target.set(Some(player_entity));
                    target.last_position = player_head_position;
                    break;
                }
            }
        }
    }
}
