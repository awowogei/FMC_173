use std::collections::HashMap;

use fmc_client_api::{
    self as fmc,
    math::{BVec3, DVec3, Mat3, Vec3Swizzles},
    prelude::*,
};
use serde::Deserialize;

// sqrt(2 * gravity * wanted height(1.4)) + some for air resistance
const JUMP_VELOCITY: f32 = 9.0;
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
const FIGHT_DRAG: Vec3 = Vec3::new(4.0, 10.0, 4.0);

type ModelId = u32;

#[derive(Default)]
struct MovementPlugin {
    properties: PlayerProperties,
    // Caching delta time to reduce interface hits
    delta_time: f32,
    // Because of custom models we have to have unique collision configs for each model.
    models: HashMap<ModelId, CollisionConfig>,
    block_configs: Vec<CollisionConfig>,
    // state
    camera_offset: Vec3,
    bob_distance: f32,
    bob_amplitude: f32,
    velocity_offset: f32,
    initialized: bool,
}

#[derive(Default)]
struct PlayerProperties {
    game_mode: GameMode,
    acceleration: Vec3,
    velocity: Vec3,
    climbing: Option<Vec3>,
    is_swimming: bool,
    is_grounded: BVec3,
    is_flying: bool,
    last_spacebar: f32,
    last_jump: f32,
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
        self.properties.last_jump += self.delta_time;
        self.properties.last_spacebar += self.delta_time;
        let keyboard = fmc::get_keyboard();
        if keyboard.just_pressed(fmc::Key::P) {
            panic!("test crash");
        }
        self.toggle_flight(&keyboard);
        match self.properties.game_mode {
            GameMode::Spectator => {
                self.flight_controller(&keyboard);
                self.no_collision();
            }
            GameMode::Creative => {
                if self.properties.is_flying {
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
        self.animate_view();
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
            Packet::Velocity(velocity) => self.properties.velocity += velocity,
            Packet::Models(models) => {
                self.models.clear();
                self.models.extend(models);
            }
            Packet::Mode(mode) => match mode {
                0 => {
                    self.properties.game_mode = GameMode::Survival;
                    self.properties.is_flying = false;
                }
                1 => self.properties.game_mode = GameMode::Creative,
                2 => {
                    self.properties.game_mode = GameMode::Spectator;
                    self.properties.is_flying = true;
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
            translation: self.camera_offset + camera_bob + camera_velocity,
            ..camera_transform
        });

        fmc::camera::set_model_transform(Transform::from_translation(hand_bob + hand_velocity));
    }

    fn bob(&mut self, camera_transform: &Transform) -> (Vec3, Vec3) {
        const STEP_LENGTH: f32 = 1.7;
        const FULL_SPEED: f32 = 4.0;
        const RESPONSIVENESS: f32 = 6.0;
        const CAMERA_SWAY: f32 = 0.04;
        const CAMERA_DIP: f32 = 0.06;
        const HAND_SWAY: f32 = 0.012;
        const HAND_DIP: f32 = 0.009;

        let horizontal_speed = self.properties.velocity.xz().length();

        let walking = self.properties.is_grounded.y
            && !self.properties.is_flying
            && !self.properties.is_swimming
            && self.properties.climbing.is_none()
            && self.properties.game_mode != GameMode::Spectator;

        let target_amplitude = if walking {
            self.bob_distance += horizontal_speed * self.delta_time;
            (horizontal_speed / FULL_SPEED).min(1.0)
        } else {
            0.0
        };

        let blend = 1.0 - (-RESPONSIVENESS * self.delta_time).exp();
        self.bob_amplitude += (target_amplitude - self.bob_amplitude) * blend;

        let camera_forward = camera_transform.forward();
        let right = Vec3::new(-camera_forward.z, 0.0, camera_forward.x).normalize_or_zero();

        let phase = self.bob_distance * std::f32::consts::PI / STEP_LENGTH;
        let sway = phase.sin();
        let camera_dip = -phase.cos().abs();
        // Rounded peak instead of sharp like the camera's. The hand turns
        // around smoothly on each step where the camera snaps to mark the footstep.
        let hand_dip = sway.abs() - 1.0;

        (
            (right * sway * CAMERA_SWAY + Vec3::Y * camera_dip * CAMERA_DIP) * self.bob_amplitude,
            (Vec3::X * sway * HAND_SWAY + Vec3::Y * hand_dip * HAND_DIP) * self.bob_amplitude,
        )
    }

    fn velocity_offset(&mut self) -> (Vec3, Vec3) {
        const MAX_SPEED: f32 = 80.0;
        const RESPONSIVENESS: f32 = 30.0;
        const CAMERA_OFFSET: f32 = 0.5;
        const HAND_OFFSET: f32 = 0.027;

        let vertical_speed = self.properties.velocity.y;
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

    fn toggle_flight(&mut self, keyboard: &fmc::Keyboard) {
        if self.properties.game_mode != GameMode::Creative
            || !keyboard.just_released(fmc::Key::Space)
        {
            return;
        }

        if self.properties.last_spacebar < 0.25 {
            self.properties.is_flying = !self.properties.is_flying;
            self.properties.velocity = Vec3::ZERO;
        }
        self.properties.last_spacebar = 0.0;
    }

    fn walking_controller(&mut self, keyboard: &fmc::Keyboard) {
        let camera_transform = fmc::camera::get_transform();
        let camera_forward = camera_transform.forward();
        let forward = Vec3::new(camera_forward.x, 0., camera_forward.z);
        let sideways = Vec3::new(-camera_forward.z, 0., camera_forward.x);

        let mut horizontal_acceleration = Vec3::ZERO;
        let mut vertical_acceleration = GRAVITY;

        for key in keyboard.pressed.iter() {
            match key {
                fmc::Key::W => horizontal_acceleration += forward,
                fmc::Key::S => horizontal_acceleration -= forward,
                fmc::Key::A => horizontal_acceleration -= sideways,
                fmc::Key::D => horizontal_acceleration += sideways,
                fmc::Key::Space => {
                    if self.properties.is_swimming {
                        vertical_acceleration.y = 30.0
                    } else if self.properties.is_grounded.y && self.properties.last_jump > JUMP_TIME
                    {
                        self.properties.last_jump = 0.0;
                        self.properties.velocity.y = JUMP_VELOCITY;
                    }
                }
                fmc::Key::ShiftLeft => {
                    if self.properties.is_swimming {
                        vertical_acceleration.y = -30.0
                    } else if self.properties.climbing.is_some() {
                        self.properties.velocity.y = 0.0;
                        vertical_acceleration.y = 0.0;
                    }
                }
                _ => (),
            }
        }

        if horizontal_acceleration != Vec3::ZERO {
            // Normalize the product instead of the inputs so it stays unit length no matter how
            // many buttons are pressed.
            horizontal_acceleration = horizontal_acceleration.normalize();

            if self.properties.is_grounded.y {
                horizontal_acceleration *= 50.0;
            } else {
                horizontal_acceleration *= 20.0;
            }

            if let Some(climbing_direction) = self.properties.climbing
                && climbing_direction.dot(horizontal_acceleration) < 0.0
            {
                self.properties.velocity.y = 5.0;
                vertical_acceleration.y = 0.0;
            }
        }

        self.properties.acceleration = horizontal_acceleration + vertical_acceleration;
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
        acceleration.y = vertical;

        if keyboard.pressed(fmc::Key::ControlLeft) {
            acceleration *= 2.0;
        }

        self.properties.acceleration = acceleration;
    }

    fn no_collision(&mut self) {
        let position = fmc::get_player_position();
        let delta_time = Vec3::splat(self.delta_time);

        self.properties.velocity += self.properties.acceleration * delta_time;
        let new_position = position + self.properties.velocity * delta_time;

        if position != new_position {
            fmc::set_player_position(new_position);
        }

        let mass = 1.0;
        self.properties.velocity *= (-FIGHT_DRAG / mass * self.delta_time).exp();
    }

    // TODO: This tunnels if you move faster than maybe a few blocks a second
    fn collision(&mut self) {
        let position = fmc::get_player_position();
        let delta_time = Vec3::splat(self.delta_time);

        self.properties.climbing = None;

        if self.properties.velocity.x != 0.0 {
            self.properties.is_grounded.x = false;
        }
        if self.properties.velocity.y != 0.0 {
            self.properties.is_grounded.y = false;
        }
        if self.properties.velocity.z != 0.0 {
            self.properties.is_grounded.z = false;
        }

        self.properties.velocity += self.properties.acceleration * delta_time;

        let was_swimming = self.properties.is_swimming;
        self.properties.is_swimming = false;

        let mut new_position = position + self.properties.velocity * delta_time;
        let mut move_back = Vec3::ZERO;
        let mut friction = Vec3::ZERO;
        for velocity in [
            Vec3::new(0.0, self.properties.velocity.y, 0.0),
            Vec3::new(self.properties.velocity.x, 0.0, self.properties.velocity.z),
        ] {
            let pos_after_move = Transform::from_translation(position + velocity * delta_time);

            let player_aabb =
                Aabb::from_min_max(Vec3::new(-0.3, 0.0, -0.3), Vec3::new(0.3, 1.8, 0.3));
            let player_collider = Collider::Single(player_aabb.clone());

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
                    self.properties.climbing = Some((rotation * DVec3::Z).as_vec3());
                }

                if let Some(drag) = block_config.drag() {
                    friction = friction.max(drag);
                    if drag.y >= 0.5 {
                        self.properties.is_swimming = true;
                    }
                    continue;
                }

                Self::resolve_conflict(
                    &mut self.properties,
                    &mut move_back,
                    &mut friction,
                    &block_config,
                    velocity,
                    overlap,
                    delta_time,
                );
            }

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
                    &mut self.properties,
                    &mut move_back,
                    &mut friction,
                    &config,
                    velocity,
                    intersection,
                    delta_time,
                );
            }
        }

        new_position += move_back;

        if (new_position - position)
            .abs()
            .cmpgt(Vec3::splat(0.0001))
            .any()
        {
            fmc::set_player_position(new_position);
        }

        if self.properties.is_flying {
            friction = FIGHT_DRAG;
        }

        let mass = 1.0;
        self.properties.velocity *= (-friction / mass * self.delta_time).exp();
        self.properties.velocity = Vec3::select(
            self.properties.velocity.abs().cmplt(Vec3::splat(0.01)),
            Vec3::ZERO,
            self.properties.velocity,
        );

        // Give a little boost when exiting water so that the bob stays constant.
        if was_swimming && !self.properties.is_swimming {
            self.properties.velocity.y += 1.5;
        }
    }

    #[inline]
    fn resolve_conflict(
        properties: &mut PlayerProperties,
        move_back: &mut Vec3,
        friction: &mut Vec3,
        config: &CollisionConfig,
        velocity: Vec3,
        overlap: Vec3,
        delta_time: Vec3,
    ) {
        let backwards_time = overlap / -velocity;
        let valid_axes = backwards_time.cmplt(delta_time + delta_time / 100.0)
            & backwards_time.cmpgt(Vec3::splat(0.0));
        let resolution_axis = Vec3::select(valid_axes, backwards_time, Vec3::MIN).max_element();

        if properties.is_grounded.y && overlap.y > 0.0 && overlap.y < 0.51 {
            // This let's the player step up short distances when moving horizontally
            move_back.y = move_back.y.max(0.05_f32.min(overlap.y + overlap.y / 100.0));
            properties.is_grounded.y = true;
            properties.velocity.y = 0.0;

            if velocity.y.is_sign_positive() {
                *friction = friction.max(config.surface_friction(BlockFace::Bottom));
            } else {
                *friction = friction.max(config.surface_friction(BlockFace::Top));
            }
        } else if resolution_axis == backwards_time.y {
            move_back.y = overlap.y + overlap.y / 100.0;
            properties.is_grounded.y = true;
            properties.velocity.y = 0.0;

            if velocity.y.is_sign_positive() {
                *friction = friction.max(config.surface_friction(BlockFace::Bottom));
            } else {
                *friction = friction.max(config.surface_friction(BlockFace::Top));
            }
        } else if resolution_axis == backwards_time.x {
            move_back.x = overlap.x + overlap.x / 100.0;
            properties.is_grounded.x = true;
            properties.velocity.x = 0.0;

            if velocity.x.is_sign_positive() {
                *friction = friction.max(config.surface_friction(BlockFace::Left));
            } else {
                *friction = friction.max(config.surface_friction(BlockFace::Right));
            }
        } else if resolution_axis == backwards_time.z {
            move_back.z = overlap.z + overlap.z / 100.0;
            properties.is_grounded.z = true;
            properties.velocity.z = 0.0;

            if velocity.z.is_sign_positive() {
                *friction = friction.max(config.surface_friction(BlockFace::Back));
            } else {
                *friction = friction.max(config.surface_friction(BlockFace::Front));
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
    climbable: bool,
    is_model: bool,
}

impl CollisionConfig {
    fn surface_friction(&self, face: BlockFace) -> Vec3 {
        let friction = match self.friction {
            Friction::Surface {
                front,
                back,
                right,
                left,
                top,
                bottom,
            } => match face {
                BlockFace::Front => Vec3::splat(front),
                BlockFace::Back => Vec3::splat(back),
                BlockFace::Right => Vec3::splat(right),
                BlockFace::Left => Vec3::splat(left),
                BlockFace::Top => Vec3::splat(top),
                BlockFace::Bottom => Vec3::splat(bottom),
            },
            _ => return Vec3::ZERO,
        };

        friction
    }

    fn drag(&self) -> Option<Vec3> {
        match self.friction {
            Friction::Drag(drag) => return Some(drag),
            _ => return None,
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
    Drag(Vec3),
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
