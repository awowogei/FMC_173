use std::collections::HashMap;

use fmc_client_api::{
    self as fmc,
    math::{DVec3, Mat3, Vec3Swizzles},
    prelude::*,
};
use serde::{Deserialize, Serialize};

// sqrt(2 * gravity * wanted height(1.4)) + some for drag resistance
const JUMP_VELOCITY: f32 = 9.5;
const GRAVITY: Vec3 = Vec3::new(0.0, -32.0, 0.0);
// TODO: I think this should be a thing only if you hold space. If you are skilled you can press
// space again as soon as you land if you have released it in the meantime.
// TODO: It feels nice when you jump up a block, but when jumping down it does nothing, feels like
// bouncing. Maybe replace with a jump timer when you land so it's constant? I feel like it would
// be better if you could jump faster when jumping downwards, but not as much as now.
//
// This is needed so that whenever you land early you can't just instantly jump again.
// v_t = v_0 * at => (v_t - v_0) / a = t
const JUMP_TIME: f32 = JUMP_VELOCITY * 1.7 / -GRAVITY.y;
const FLIGHT_DRAG: Vec3 = Vec3::new(4.0, 10.0, 4.0);
const WALK_SPEED: f32 = 5.0;
const SWIM_SPEED: f32 = 2.25;
const PLAYER_DENSITY: f32 = 2.0;
const PLAYER_HEIGHT: f32 = 1.8;
const STEP_LENGTH: f32 = 1.8;

type ModelId = u32;

#[derive(Default)]
struct MovementPlugin {
    state: PlayerState,
    // Caching delta time to reduce interface hits
    delta_time: f32,
    // Because of custom models we have to have unique collision configs for each model.
    models: HashMap<ModelId, CollisionConfig>,
    block_configs: Vec<CollisionConfig>,
    // state
    camera_offset: Vec3,
    velocity_offset: f32,
    crouch_offset: f32,
    moving: bool,
    sent_moving: bool,
    initialized: bool,
}

#[derive(Serialize)]
enum MovementUpdate {
    Moving(bool),
}

impl PluginPacket for MovementUpdate {
    const PLUGIN: &'static str = "movement";
}

#[derive(Default)]
struct PlayerState {
    game_mode: GameMode,
    acceleration: Vec3,
    velocity: Vec3,
    climbing: ClimbingState,
    is_swimming: bool,
    grounded: Vec3,
    is_flying: bool,
    last_spacebar: f32,
    last_jump: f32,
    friction: Vec3,
    drag: f32,
    buoyancy: f32,
    submerged: f32,
    force: Vec3,
    crouching: bool,
    step_distance: f32,
    bob_amplitude: f32,
    was_walking: bool,
    last_step_sound: usize,
    rng: Rng,
}

#[derive(Default)]
struct ClimbingState {
    active: bool,
    contact: bool,
    facing: Option<Vec3>,
}

#[derive(Default)]
struct Rng {
    seed: u64,
}

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let seed = self.seed.wrapping_add(0x2d35_8dcc_aa6c_78a5);
        self.seed = seed;
        let t = u128::from(seed) * u128::from(seed ^ 0x8bb8_4b93_962e_acc9);
        ((t as u64) ^ (t >> 64) as u64) as u32
    }
}

impl PlayerState {
    fn is_grounded(&self) -> bool {
        self.grounded.y == -1.0
    }

    fn is_walking(&self) -> bool {
        self.is_grounded() && !self.is_flying && !self.climbing.active
    }

    fn against_wall(&self, direction: Vec3) -> bool {
        self.grounded.x * direction.x > 0.0 || self.grounded.z * direction.z > 0.0
    }

    fn accelerate(&self, direction: Vec3, speed: f32) -> Vec3 {
        let grip = if self.is_swimming {
            self.friction.y + self.drag
        } else if self.is_grounded() {
            self.friction.y
        } else {
            self.drag
        };
        direction * speed * grip
    }

    fn apply_acceleration(&mut self, delta_time: f32) {
        let decay = if self.is_flying {
            FLIGHT_DRAG
        } else {
            Vec3::splat(self.drag)
                + Vec3::new(
                    self.friction.y.max(self.friction.z),
                    self.friction.x.max(self.friction.z),
                    self.friction.x.max(self.friction.y),
                )
        };
        let acceleration = self.acceleration + self.force;
        let factor = (-decay * delta_time).exp();
        self.velocity = self.velocity * factor
            + Vec3::select(
                decay.cmpeq(Vec3::ZERO),
                acceleration * delta_time,
                acceleration * (1.0 - factor) / decay,
            );

        if self.is_flying {
            return;
        }

        for axis in 0..3 {
            if self.friction[axis] == 0.0 {
                continue;
            }

            let mut tangent = self.velocity;
            tangent[axis] = 0.0;
            let speed = tangent.length();
            if speed == 0.0 || speed > 0.25 {
                continue;
            }

            let new_speed = (speed - self.friction[axis] * 0.25 * delta_time).max(0.0);
            self.velocity -= tangent * (1.0 - new_speed / speed);
        }
    }
}

#[derive(Default, PartialEq)]
enum GameMode {
    #[default]
    Survival,
    Creative,
    Spectator,
}

fmc::register_plugin!(MovementPlugin);

impl fmc::Plugin for MovementPlugin {
    fn update(&mut self) {
        if !self.initialized {
            return;
        }
        self.delta_time = fmc::delta_time();
        self.state.last_jump += self.delta_time;
        self.state.last_spacebar += self.delta_time;
        let keyboard = fmc::get_keyboard();
        self.toggle_flight(&keyboard);
        match self.state.game_mode {
            GameMode::Spectator => {
                self.flight_controller(&keyboard);
                self.no_collision();
            }
            GameMode::Creative => {
                if self.state.is_flying {
                    self.flight_controller(&keyboard);
                } else {
                    self.walking_controller(&keyboard);
                }
                self.collision();
            }
            GameMode::Survival => {
                self.walking_controller(&keyboard);
                self.collision();
            }
        }
        self.step();
        self.animate_view();

        if self.moving != self.sent_moving {
            self.sent_moving = self.moving;
            fmc::send_server_data(MovementUpdate::Moving(self.moving).to_message());
        }
    }

    fn handle_server_data(&mut self, data: PluginData) {
        #[derive(Deserialize)]
        enum Packet {
            Setup {
                blocks: Vec<CollisionConfig>,
                camera_offset: Vec3,
            },
            /// Changes the player's velocity
            Velocity(Vec3),
            /// Notifies the plugin of which models it should collide with.
            Models(HashMap<ModelId, CollisionConfig>),
            /// Changes the game mode.
            Mode(u32),
        }

        impl PluginPacket for Packet {
            const PLUGIN: &'static str = "movement";
        }

        let Some(packet) = Packet::from_message(&data) else {
            fmc::log("'Movement' plugin received malformed data from the server");
            return;
        };

        match packet {
            Packet::Setup {
                blocks,
                camera_offset,
            } => {
                self.block_configs = blocks;
                self.camera_offset = camera_offset;
                fmc::camera::set_transform(Transform {
                    translation: camera_offset,
                    ..fmc::camera::get_transform()
                });
                self.initialized = true;
            }
            Packet::Velocity(velocity) => self.state.velocity += velocity,
            Packet::Models(models) => {
                self.models.clear();
                self.models.extend(models);
            }
            Packet::Mode(mode) => match mode {
                0 => {
                    self.state.game_mode = GameMode::Survival;
                    self.state.is_flying = false;
                }
                1 => self.state.game_mode = GameMode::Creative,
                2 => {
                    self.state.game_mode = GameMode::Spectator;
                    self.state.is_flying = true;
                }
                _ => (),
            },
        }
    }

    fn set_update_frequency(&mut self) -> Option<f32> {
        Some(1.0 / 60.0)
    }

    fn new() -> Self
    where
        Self: Sized,
    {
        Self::default()
    }
}

impl MovementPlugin {
    fn animate_view(&mut self) {
        let camera_transform = fmc::camera::get_transform();

        let (camera_bob, hand_bob) = self.bob(&camera_transform);
        let (camera_velocity, hand_velocity) = self.velocity_offset();

        fmc::camera::set_transform(Transform {
            translation: self.camera_offset + camera_bob + camera_velocity + self.crouch_offset(),
            ..camera_transform
        });

        fmc::camera::set_model_transform(Transform::from_translation(hand_bob + hand_velocity));
    }

    fn bob(&mut self, camera_transform: &Transform) -> (Vec3, Vec3) {
        const FULL_SPEED: f32 = 4.0;
        const RESPONSIVENESS: f32 = 6.0;
        const CAMERA_SWAY: f32 = 0.04;
        const CAMERA_DIP: f32 = 0.06;
        const HAND_SWAY: f32 = 0.012;
        const HAND_DIP: f32 = 0.009;

        let horizontal_speed = self.state.velocity.xz().length();

        let target_amplitude = if self.state.is_walking() {
            (horizontal_speed / FULL_SPEED).min(1.0)
        } else {
            0.0
        };

        let blend = 1.0 - (-RESPONSIVENESS * self.delta_time).exp();
        self.state.bob_amplitude += (target_amplitude - self.state.bob_amplitude) * blend;

        let camera_forward = camera_transform.forward();
        let right = Vec3::new(-camera_forward.z, 0.0, camera_forward.x).normalize_or_zero();

        let phase = self.state.step_distance * std::f32::consts::PI / STEP_LENGTH;
        let sway = phase.sin();
        let camera_dip = -phase.cos().abs();
        // Rounded peak instead of sharp like the camera's. The hand turns
        // around smoothly on each step where the camera snaps to mark the footstep.
        let hand_dip = sway.abs() - 1.0;

        (
            (right * sway * CAMERA_SWAY + Vec3::Y * camera_dip * CAMERA_DIP)
                * self.state.bob_amplitude,
            (Vec3::X * sway * HAND_SWAY + Vec3::Y * hand_dip * HAND_DIP) * self.state.bob_amplitude,
        )
    }

    fn velocity_offset(&mut self) -> (Vec3, Vec3) {
        const MAX_SPEED: f32 = 80.0;
        const RESPONSIVENESS: f32 = 30.0;
        const CAMERA_OFFSET: f32 = 0.5;
        const HAND_OFFSET: f32 = 0.027;

        let vertical_speed = self.state.velocity.y;
        let t = (vertical_speed.abs() / MAX_SPEED).min(1.0);
        let eased = 1.0 - (1.0 - t) * (1.0 - t);
        let target = eased * vertical_speed.signum();

        let blend = 1.0 - (-RESPONSIVENESS * self.delta_time).exp();
        self.velocity_offset += (target - self.velocity_offset) * blend;

        (
            Vec3::Y * self.velocity_offset * CAMERA_OFFSET,
            Vec3::Y * -self.velocity_offset * HAND_OFFSET,
        )
    }

    fn step(&mut self) {
        let walking = self.state.is_walking();
        let was_walking = std::mem::replace(&mut self.state.was_walking, walking);
        if !walking {
            return;
        }

        if was_walking {
            let previous_step = (self.state.step_distance / STEP_LENGTH).floor();
            self.state.step_distance += self.state.velocity.xz().length() * self.delta_time;
            if (self.state.step_distance / STEP_LENGTH).floor() == previous_step {
                return;
            }
        } else {
            self.state.step_distance = 0.0;
        }

        let position = fmc::get_player_position();
        let block_position = (position - Vec3::Y * 0.05).floor().as_ivec3();
        let Some(block_id) = fmc::get_block(block_position) else {
            return;
        };

        let step_sounds = &self.block_configs[block_id as usize].step_sounds;
        if step_sounds.is_empty() {
            return;
        }

        let mut index = self.state.rng.next_u32() as usize % step_sounds.len();
        if index == self.state.last_step_sound {
            index = (index + 1) % step_sounds.len();
        }

        self.state.last_step_sound = index;

        fmc::play_sound(&step_sounds[index], None, 0.1, 1.0);
    }

    fn crouch_offset(&mut self) -> Vec3 {
        const DROP: f32 = 0.25;
        const RESPONSIVENESS: f32 = 15.0;

        let target = if self.state.crouching && !self.state.climbing.active {
            -DROP
        } else {
            0.0
        };

        let blend = 1.0 - (-RESPONSIVENESS * self.delta_time).exp();
        self.crouch_offset += (target - self.crouch_offset) * blend;

        Vec3::Y * self.crouch_offset
    }

    fn toggle_flight(&mut self, keyboard: &fmc::Keyboard) {
        if self.state.game_mode != GameMode::Creative
            || !keyboard.just_released(fmc::Key::Space)
        {
            return;
        }

        if self.state.last_spacebar < 0.25 {
            self.state.is_flying = !self.state.is_flying;
            self.state.velocity = Vec3::ZERO;
        }
        self.state.last_spacebar = 0.0;
    }

    fn walking_controller(&mut self, keyboard: &fmc::Keyboard) {
        let camera_transform = fmc::camera::get_transform();
        let camera_forward = camera_transform.forward();
        let forward = Vec3::new(camera_forward.x, 0., camera_forward.z);
        let sideways = Vec3::new(-camera_forward.z, 0., camera_forward.x);

        let mut direction = Vec3::ZERO;
        let mut vertical = 0.0;

        for key in keyboard.pressed.iter() {
            match key {
                fmc::Key::W => direction += forward,
                fmc::Key::S => direction -= forward,
                fmc::Key::A => direction -= sideways,
                fmc::Key::D => direction += sideways,
                fmc::Key::Space => {
                    if self.state.is_swimming {
                        vertical += 1.0;
                    } else if !self.state.climbing.active
                        && self.state.is_grounded()
                        && self.state.last_jump > JUMP_TIME
                    {
                        self.state.last_jump = 0.0;
                        self.state.velocity.y = JUMP_VELOCITY;
                    }
                }
                fmc::Key::ShiftLeft => vertical -= 1.0,
                _ => (),
            }
        }

        // Normalize the product instead of the inputs so it stays unit length no matter how
        // many buttons are pressed.
        let direction = direction.normalize_or_zero();
        self.moving = direction != Vec3::ZERO;
        let properties = &mut self.state;
        properties.crouching = keyboard.pressed(fmc::Key::ShiftLeft);

        let pushing_in = properties.climbing.contact
            && properties
                .climbing
                .facing
                .is_some_and(|facing| facing.dot(direction) < -0.15);
        if pushing_in {
            properties.climbing.active = true;
        }

        let speed = if properties.is_swimming {
            SWIM_SPEED
        } else if properties.is_grounded() {
            if properties.crouching {
                WALK_SPEED * 0.25
            } else {
                WALK_SPEED
            }
        } else {
            0.0
        };
        let mut acceleration =
            GRAVITY * (1.0 - properties.buoyancy) + properties.accelerate(direction, speed);

        if properties.is_swimming {
            const SWIM_FORCE: f32 = 24.0;
            if vertical != 0.0 {
                acceleration.y = vertical * SWIM_FORCE;
            }

            if properties.against_wall(direction) && vertical > 0.0 && properties.submerged < 0.6 / PLAYER_HEIGHT {
                let position = fmc::get_player_position();
                let above = position.floor().as_ivec3() + IVec3::Y;
                let is_air = fmc::get_block(above).is_some_and(|block_id| {
                    let config = &self.block_configs[block_id as usize];
                    config.drag().is_some() && config.density == 0.0
                });
                if is_air {
                    let height = above.y as f32 - position.y;
                    let boost = (2.0 * -GRAVITY.y * (height + 0.1)).sqrt();
                    properties.velocity.y = properties.velocity.y.max(boost);
                }
            }
        } else if properties.climbing.active {
            const CLIMB_SPEED: f32 = 3.0;
            const CLIMB_SIDEWAYS_SPEED: f32 = 2.0;
            const CLIMB_ACCELERATION: f32 = 16.0;

            acceleration.y = 0.0;
            let target = if keyboard.pressed(fmc::Key::Space) || pushing_in {
                CLIMB_SPEED
            } else if properties.crouching {
                0.0
            } else {
                -CLIMB_SPEED * 1.5
            };
            let change = CLIMB_ACCELERATION * self.delta_time;
            properties.velocity.y +=
                (target - properties.velocity.y).clamp(-change, change);

            if !properties.is_grounded() {
                const DECAY: f32 = 10.0;
                let facing = properties.climbing.facing.unwrap_or(Vec3::ZERO);
                properties.velocity += direction * CLIMB_SIDEWAYS_SPEED * DECAY * self.delta_time;
                let normal = facing * properties.velocity.dot(facing).min(0.0);
                let along = properties.velocity - normal;
                properties.velocity.x = normal.x + (along.x.abs() - 0.1 * self.delta_time).max(0.0).copysign(along.x) * (-DECAY * self.delta_time).exp();
                properties.velocity.z = normal.z + (along.z.abs() - 0.1 * self.delta_time).max(0.0).copysign(along.z) * (-DECAY * self.delta_time).exp();
            }
        } else if !properties.is_grounded() {
            // re-direction while in free fall
            const ACCELERATION: f32 = 8.0;
            let change = ACCELERATION * self.delta_time;

            let horizontal = Vec3::new(properties.velocity.x, 0.0, properties.velocity.z);
            let horizontal_speed = horizontal.length();
            if direction != Vec3::ZERO {
                let limit = horizontal_speed.max(WALK_SPEED / 1.5);
                let new_horizontal = (horizontal + direction * change).clamp_length_max(limit);
                properties.velocity.x = new_horizontal.x;
                properties.velocity.z = new_horizontal.z;
            } else {
                if horizontal_speed > 0.0 {
                    let new_speed = (horizontal_speed - change).max(0.0);
                    properties.velocity -= horizontal * (1.0 - new_speed / horizontal_speed);
                }
            }
        }

        properties.acceleration = acceleration;
    }

    fn flight_controller(&mut self, keyboard: &fmc::Keyboard) {
        let camera_transform = fmc::camera::get_transform();
        let camera_forward = camera_transform.forward();
        let forward = Vec3::new(camera_forward.x, 0., camera_forward.z);
        let sideways = Vec3::new(-camera_forward.z, 0., camera_forward.x);

        let mut horizontal = Vec3::ZERO;
        let mut vertical = 0.0;

        for key in keyboard.pressed.iter() {
            match key {
                fmc::Key::W => horizontal += forward,
                fmc::Key::S => horizontal -= forward,
                fmc::Key::A => horizontal -= sideways,
                fmc::Key::D => horizontal += sideways,
                fmc::Key::Space => vertical += 75.0,
                fmc::Key::ShiftLeft => vertical -= 75.0,
                _ => (),
            }
        }

        let mut acceleration = horizontal.normalize_or_zero() * 44.0;
        self.moving = acceleration != Vec3::ZERO;
        acceleration.y = vertical;

        if keyboard.pressed(fmc::Key::ControlLeft) {
            acceleration *= 2.0;
        }

        self.state.acceleration = acceleration;
        self.state.crouching = false;
    }

    fn no_collision(&mut self) {
        let position = fmc::get_player_position();

        let factor = (-FLIGHT_DRAG * self.delta_time).exp();
        self.state.velocity = self.state.velocity * factor
            + self.state.acceleration * (1.0 - factor) / FLIGHT_DRAG;
        let new_position = position + self.state.velocity * self.delta_time;

        if position != new_position {
            fmc::set_player_position(new_position);
        }
    }

    fn has_ground(&self, position: Vec3) -> bool {
        let band = Aabb::from_min_max(Vec3::new(-0.3, -0.05, -0.3), Vec3::new(0.3, 0.0, 0.3));
        let band_collider = Collider::Single(band.clone());
        let transform = Transform::from_translation(position);

        for block_pos in band_collider.iter_block_positions(&transform) {
            let Some(block_id) = fmc::get_block(block_pos) else {
                continue;
            };
            let block_config = &self.block_configs[block_id as usize];
            if block_config.is_model || block_config.drag().is_some() {
                continue;
            }

            let rotation = if let Some(block_state) = fmc::get_block_state(block_pos) {
                BlockState(block_state).rotation()
            } else {
                DQuat::IDENTITY
            };
            let block_transform = Transform {
                translation: block_pos.as_vec3() + 0.5,
                rotation,
                ..Transform::IDENTITY
            };

            if band_collider
                .intersection(&transform, &block_transform, &block_config.collider)
                .is_some()
            {
                return true;
            }
        }

        let world_band = band.transform(&transform);
        for model_id in fmc::get_models(world_band.min(), world_band.max()) {
            let Some(config) = self.models.get(&model_id) else {
                continue;
            };
            let model_transform = fmc::get_model_transform(model_id);
            if band_collider
                .intersection(&transform, &model_transform, &config.collider)
                .is_some()
            {
                return true;
            }
        }

        false
    }

    // TODO: This tunnels if you move faster than maybe a few blocks a second
    fn collision(&mut self) {
        let position = fmc::get_player_position();
        let delta_time = Vec3::splat(self.delta_time);

        if self.state.velocity.x != 0.0 {
            self.state.grounded.x = 0.0;
        }
        if self.state.velocity.y != 0.0 {
            self.state.grounded.y = 0.0;
        }
        if self.state.velocity.z != 0.0 {
            self.state.grounded.z = 0.0;
        }

        self.state.apply_acceleration(self.delta_time);

        if self.state.crouching && self.state.is_grounded() {
            if !self.has_ground(position + Vec3::X * self.state.velocity.x * self.delta_time) {
                self.state.velocity.x = 0.0;
            }
            if !self.has_ground(position + Vec3::Z * self.state.velocity.z * self.delta_time) {
                self.state.velocity.z = 0.0;
            }
        }

        self.state.climbing.contact = false;

        self.state.friction = Vec3::ZERO;
        self.state.drag = 0.0;
        self.state.buoyancy = 0.0;
        self.state.submerged = 0.0;

        let mut new_position = position + self.state.velocity * delta_time;
        let mut move_back = Vec3::ZERO;
        let mut force_sum = Vec3::ZERO;
        let mut force_count = 0;
        let mut climbable_facing = None;
        for velocity in [
            Vec3::new(0.0, self.state.velocity.y, 0.0),
            Vec3::new(self.state.velocity.x, 0.0, self.state.velocity.z),
        ] {
            let pos_after_move = Transform::from_translation(position + velocity * delta_time);

            let player_aabb =
                Aabb::from_min_max(Vec3::new(-0.3, 0.0, -0.3), Vec3::new(0.3, 1.8, 0.3));
            let player_collider = Collider::Single(player_aabb.clone());
            let player_volume = 8.0 * player_aabb.half_extents.element_product();
            let mut displaced_mass = 0.0;
            let mut displaced_volume = 0.0;
            let mut drag_sum = 0.0;
            let mut drag_volume = 0.0;

            for block_pos in player_collider.iter_block_positions(&pos_after_move) {
                let block_id = match fmc::get_block(block_pos) {
                    Some(id) => id,
                    // Disconnect? Should always have your surroundings loaded.
                    None => return,
                };

                let block_config = &self.block_configs[block_id as usize];

                if block_config.is_model {
                    continue;
                }

                let rotation = if let Some(block_state) = fmc::get_block_state(block_pos) {
                    BlockState(block_state).rotation()
                } else {
                    DQuat::IDENTITY
                };

                if block_config.climbable {
                    if block_config.drag().is_some() {
                        climbable_facing = Some(Vec3::ZERO);
                    } else {
                        climbable_facing = Some((rotation * DVec3::Z).as_vec3());
                    }
                }

                let block_transform = Transform {
                    translation: block_pos.as_vec3() + 0.5,
                    rotation,
                    ..Transform::IDENTITY
                };

                let Some(overlap) = player_collider.intersection(
                    &pos_after_move,
                    &block_transform,
                    &block_config.collider,
                ) else {
                    continue;
                };

                if block_config.climbable {
                    if block_config.drag().is_some() {
                        self.state.climbing.active = true;
                    } else {
                        self.state.climbing.contact = true;
                    }
                }

                if let Some(drag) = block_config.drag() {
                    let overlap = overlap
                        .abs()
                        .min(2.0 * player_aabb.half_extents)
                        .min(2.0 * block_config.collider.as_aabb().half_extents);
                    let volume = overlap.element_product();
                    drag_sum += drag * volume;
                    drag_volume += volume;
                    let block_force = (rotation * block_config.force.as_dvec3()).as_vec3();
                    if block_force != Vec3::ZERO {
                        force_sum += block_force;
                        force_count += 1;
                    }
                    if block_config.density > 0.0 {
                        displaced_volume += volume;
                        displaced_mass += block_config.density * volume;
                    }
                    continue;
                }

                Self::resolve_conflict(
                    &mut self.state,
                    &mut move_back,
                    &block_config,
                    velocity,
                    overlap,
                    delta_time,
                );
            }

            if drag_volume > 0.0 {
                self.state.drag = self.state.drag.max(drag_sum / drag_volume);
            }
            self.state.buoyancy = self
                .state
                .buoyancy
                .max(displaced_mass / (PLAYER_DENSITY * player_volume));
            self.state.submerged = self
                .state
                .submerged
                .max(displaced_volume / player_volume);

            let world_aabb = player_aabb.transform(&pos_after_move);
            for model_id in fmc::get_models(world_aabb.min(), world_aabb.max()) {
                let Some(config) = self.models.get(&model_id) else {
                    continue;
                };

                let transform = fmc::get_model_transform(model_id);

                let Some(intersection) = player_collider.intersection(
                    &pos_after_move,
                    &transform,
                    &config.collider,
                ) else {
                    continue;
                };

                Self::resolve_conflict(
                    &mut self.state,
                    &mut move_back,
                    &config,
                    velocity,
                    intersection,
                    delta_time,
                );
            }
        }

        if self.state.submerged >= 0.7 / PLAYER_HEIGHT {
            self.state.is_swimming = true;
        } else if self.state.submerged < 0.5 / PLAYER_HEIGHT || self.state.is_grounded() {
            self.state.is_swimming = false;
        }

        self.state.climbing.facing = climbable_facing;
        if climbable_facing.is_none() {
            self.state.climbing.active = false;
        } else if !self.state.is_grounded() {
            self.state.climbing.active = true;
        }

        self.state.force = if force_count > 0 {
            force_sum / force_count as f32
        } else {
            Vec3::ZERO
        };

        new_position += move_back;

        if (new_position - position)
            .abs()
            .cmpgt(Vec3::splat(0.0001))
            .any()
        {
            fmc::set_player_position(new_position);
        }
    }

    #[inline]
    fn resolve_conflict(
        properties: &mut PlayerState,
        move_back: &mut Vec3,
        config: &CollisionConfig,
        velocity: Vec3,
        overlap: Vec3,
        delta_time: Vec3,
    ) {
        let backwards_time = overlap / -velocity;
        let valid_axes = backwards_time.cmplt(delta_time + delta_time / 100.0)
            & backwards_time.cmpgt(Vec3::splat(0.0));
        let resolution_axis = Vec3::select(valid_axes, backwards_time, Vec3::MIN).max_element();

        if properties.is_grounded() && overlap.y > 0.0 && overlap.y < 0.51 {
            // This let's the player step up short distances when moving horizontally
            move_back.y = move_back.y.max(0.05_f32.min(overlap.y + overlap.y / 100.0));
            properties.grounded.y = -1.0;
            properties.velocity.y = 0.0;

            if velocity.y.is_sign_positive() {
                properties.friction.y = properties.friction.y.max(config.surface(BlockFace::Bottom));
            } else {
                properties.friction.y = properties.friction.y.max(config.surface(BlockFace::Top));
            }
        } else if resolution_axis == backwards_time.y {
            move_back.y = overlap.y + overlap.y / 100.0;
            properties.grounded.y = velocity.y.signum();
            properties.velocity.y = 0.0;

            if velocity.y.is_sign_positive() {
                properties.friction.y = properties.friction.y.max(config.surface(BlockFace::Bottom));
            } else {
                properties.friction.y = properties.friction.y.max(config.surface(BlockFace::Top));
            }
        } else if resolution_axis == backwards_time.x {
            move_back.x = overlap.x + overlap.x / 100.0;
            properties.grounded.x = velocity.x.signum();
            properties.velocity.x = 0.0;

            if velocity.x.is_sign_positive() {
                properties.friction.x = properties.friction.x.max(config.surface(BlockFace::Left));
            } else {
                properties.friction.x = properties.friction.x.max(config.surface(BlockFace::Right));
            }
        } else if resolution_axis == backwards_time.z {
            move_back.z = overlap.z + overlap.z / 100.0;
            properties.grounded.z = velocity.z.signum();
            properties.velocity.z = 0.0;

            if velocity.z.is_sign_positive() {
                properties.friction.z = properties.friction.z.max(config.surface(BlockFace::Back));
            } else {
                properties.friction.z = properties.friction.z.max(config.surface(BlockFace::Front));
            }
        } else {
            // When velocity is really small there's numerical precision problems. Since a
            // resolution is guaranteed. Move it back by whatever the smallest resolution
            // direction is.
            // let valid_axes = Vec3::select(
            //     backwards_time.cmpgt(Vec3::ZERO) & backwards_time.cmplt(delta_time * 2.0),
            //     backwards_time,
            //     Vec3::NAN,
            // );
            // if valid_axes.x.is_finite() || valid_axes.y.is_finite() || valid_axes.z.is_finite() {
            //     let valid_axes = Vec3::select(
            //         valid_axes.cmpeq(Vec3::splat(valid_axes.min_element())),
            //         valid_axes,
            //         Vec3::ZERO,
            //     );
            //     *move_back += (valid_axes + valid_axes / 100.0) * -velocity;
            // }
        }
    }
}

/// An Axis-Aligned Bounding Box
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Aabb {
    pub center: Vec3,
    pub half_extents: Vec3,
}

impl Aabb {
    #[inline]
    pub fn from_min_max(min: Vec3, max: Vec3) -> Self {
        let center = 0.5 * (max + min);
        let half_extents = 0.5 * (max - min);
        Self {
            center,
            half_extents,
        }
    }

    #[inline]
    pub fn min(&self) -> Vec3 {
        self.center - self.half_extents
    }

    #[inline]
    pub fn max(&self) -> Vec3 {
        self.center + self.half_extents
    }

    #[inline]
    pub fn intersection(&self, other: &Self) -> Option<Vec3> {
        let distance = self.center - other.center;
        let overlap = self.half_extents + other.half_extents - distance.abs();

        if overlap.cmpgt(Vec3::ZERO).all() {
            // Keep sign to differentiate which side of the block was collided with.
            Some(overlap.copysign(distance))
        } else {
            None
        }
    }

    /// Transforms the aabb by first rotating and scaling it and then applying the translation.
    pub fn transform(&self, transform: &Transform) -> Self {
        let rot_mat = Mat3::from_quat(transform.rotation.as_quat());
        // If you rotate a square normally, its aabb will grow larger at 45 degrees because the
        // diagonal of the square is longer and pointing in the axis direction. We don't want
        // our aabbs to grow larger, we want a constant volume because they are easier to deal with
        // in physics. Lets us use uniform aabbs without worrying about contortions.
        //
        // let abs_rot_mat = DMat3::from_cols(
        //     rot_mat.x_axis.abs(),
        //     rot_mat.y_axis.abs(),
        //     rot_mat.z_axis.abs(),
        // );
        //
        // This is how you do it normally, each column will have a euclidean distance of 1. At a 45
        // degree angle around the y axis, this will give an x_axis of
        // [sqrt(2)/2=0.707, 0.0, 0.707], i.e. take 70% of the x extent and 70% of the z
        // extent. We want it to only take 50%. This is done by normalizing it so its total
        // sum is 1.
        let abs_rot_mat = Mat3::from_cols(
            rot_mat.x_axis.abs() / rot_mat.x_axis.abs().element_sum(),
            rot_mat.y_axis.abs() / rot_mat.y_axis.abs().element_sum(),
            rot_mat.z_axis.abs() / rot_mat.z_axis.abs().element_sum(),
        );

        Self {
            center: rot_mat * self.center * transform.scale + transform.translation,
            half_extents: abs_rot_mat * self.half_extents * transform.scale,
        }
    }
}

#[derive(Deserialize)]
pub struct CollisionConfig {
    collider: Collider,
    friction: Friction,
    density: f32,
    force: Vec3,
    climbable: bool,
    is_model: bool,
    step_sounds: Vec<String>,
}

impl CollisionConfig {
    fn surface(&self, face: BlockFace) -> f32 {
        match self.friction {
            Friction::Surface {
                front,
                back,
                right,
                left,
                top,
                bottom,
            } => match face {
                BlockFace::Front => front,
                BlockFace::Back => back,
                BlockFace::Right => right,
                BlockFace::Left => left,
                BlockFace::Top => top,
                BlockFace::Bottom => bottom,
            },
            _ => 0.0,
        }
    }

    fn drag(&self) -> Option<f32> {
        match self.friction {
            Friction::Drag(drag) => Some(drag),
            _ => None,
        }
    }
}

enum BlockFace {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Deserialize)]
pub enum Friction {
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

#[derive(Deserialize)]
pub enum Collider {
    Single(Aabb),
    Multi(Vec<Aabb>),
}

impl Collider {
    #[inline]
    fn iter(&self) -> std::slice::Iter<'_, Aabb> {
        match self {
            Collider::Single(aabb) => std::slice::from_ref(aabb).iter(),
            Collider::Multi(aabbs) => aabbs.iter(),
        }
    }

    fn as_aabb(&self) -> Aabb {
        match self {
            Self::Single(aabb) => aabb.clone(),
            Self::Multi(aabbs) => {
                let mut min = Vec3::MAX;
                let mut max = Vec3::MIN;
                for aabb in aabbs {
                    min = min.min(aabb.min());
                    max = max.max(aabb.max());
                }

                Aabb::from_min_max(min, max)
            }
        }
    }

    /// Iterator over the block positions inside the collider
    fn iter_block_positions(&self, transform: &Transform) -> impl IntoIterator<Item = IVec3> {
        let aabb = self.as_aabb().transform(transform);

        let min = aabb.min().floor().as_ivec3();
        let max = aabb.max().floor().as_ivec3();
        (min.x..=max.x).flat_map(move |x| {
            (min.z..=max.z).flat_map(move |z| {
                (min.y..=max.y).map(move |y| IVec3::new(x, y, z))
            })
        })
    }

    /// Intersection test with another collider, returns the overlap if any.
    #[inline]
    fn intersection(
        &self,
        self_transform: &Transform,
        other_transform: &Transform,
        other: &Collider,
    ) -> Option<Vec3> {
        let mut intersection = Vec3::ZERO;

        for left_aabb in self.iter() {
            let left_aabb = left_aabb.transform(self_transform);
            for right_aabb in other.iter().map(|aabb| aabb.transform(other_transform)) {
                if let Some(new_intersection) = left_aabb.intersection(&right_aabb) {
                    intersection = intersection
                        .abs()
                        .max(new_intersection.abs())
                        .copysign(new_intersection);
                }
            }
        }

        if intersection != Vec3::ZERO {
            return Some(intersection);
        } else {
            return None;
        }
    }
}

pub struct BlockState(pub u16);

impl BlockState {
    fn rotation(&self) -> DQuat {
        if self.0 & 0b100 == 0 {
            match self.0 & 0b11 {
                0 => DQuat::from_rotation_y(0.0),
                1 => DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                2 => DQuat::from_rotation_y(std::f64::consts::PI),
                3 => DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2),
                _ => {
                    fmc::log(&format!("unknown rotation: {}", self.0));
                    DQuat::IDENTITY
                }
            }
        } else {
            return DQuat::IDENTITY;
        }
    }
}
