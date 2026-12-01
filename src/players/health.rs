use fmc::{
    audio::{AudioPlayer, Sound},
    math::DVec3,
    networking::{NetworkMessage, Server},
    physics::Physics,
    players::{Camera, Player},
    plugins::PluginMessage,
    prelude::*,
    protocol::{messages, plugins::PluginPacket},
    random::Rng,
};

use serde::{Deserialize, Serialize};

use crate::{interfaces::InterfaceVisibility, items::DroppedItem};

use super::{Equipment, GameMode, Inventory, RespawnEvent, movement::MovementPluginPacket};

pub struct HealthPlugin;
impl Plugin for HealthPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlayerDamageEvent>()
            .add_message::<HealEvent>()
            .add_plugin_message::<Respawn>()
            .add_systems(
                Update,
                (
                    change_health,
                    fall_damage.before(change_health),
                    respawn_button,
                ),
            );
    }
}

#[derive(Default, Bundle)]
pub struct HealthBundle {
    pub health: Health,
    fall_damage: FallDamage,
}

impl HealthBundle {
    pub fn from_health(health: Health) -> Self {
        Self {
            health,
            ..default()
        }
    }
}

#[derive(Component, Serialize, Deserialize, Clone)]
pub struct Health {
    invincibility: Option<Timer>,
    hearts: u32,
    max: u32,
}

impl Default for Health {
    fn default() -> Self {
        Self {
            invincibility: None,
            hearts: 20,
            max: 20,
        }
    }
}

#[derive(Serialize)]
pub enum HealthUpdate {
    Hearts(u32),
    Visible(bool),
}

impl PluginPacket for HealthUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("health");
}

impl Health {
    fn build_interface(&self) -> messages::PluginData {
        HealthUpdate::Hearts(self.hearts).to_message()
    }

    fn take_damage(&mut self, damage: u32) -> messages::PluginData {
        self.hearts = self.hearts.saturating_sub(damage);
        HealthUpdate::Hearts(self.hearts).to_message()
    }

    fn heal(&mut self, healing: u32) -> messages::PluginData {
        self.hearts = self.hearts.saturating_add(healing).min(self.max);
        HealthUpdate::Hearts(self.hearts).to_message()
    }

    pub fn is_dead(&self) -> bool {
        self.hearts == 0
    }
    pub fn is_invincible(&self) -> bool {
        self.invincibility.is_some()
    }
}

#[derive(Message)]
pub struct PlayerDamageEvent {
    pub player_entity: Entity,
    pub damage: u32,
    pub knock_back: Option<DVec3>,
}

#[derive(Message)]
pub struct HealEvent {
    pub player_entity: Entity,
    pub healing: u32,
}

#[derive(Component)]
struct FallDamage {
    hearts: u32,
    last_position: DVec3,
    last_update: std::time::Instant,
}

impl Default for FallDamage {
    fn default() -> Self {
        Self {
            hearts: 0,
            // Start at the bottom so it doesn't trigger accidentally
            last_position: DVec3::MIN,
            last_update: std::time::Instant::now(),
        }
    }
}

fn fall_damage(
    mut fall_damage_query: Query<(&mut FallDamage, &Camera), With<Player>>,
    mut position_events: MessageReader<NetworkMessage<messages::CameraPosition>>,
    mut damage_events: MessageWriter<PlayerDamageEvent>,
) {
    for position_update in position_events.read() {
        let (mut fall_damage, camera) = fall_damage_query
            .get_mut(position_update.player_entity)
            .unwrap();

        let position = position_update.position - camera.translation;

        let now = std::time::Instant::now();
        // TODO: The velocity is not stable when falling? Varies greatly from values of -8 to -3
        // to -20 where it should be either strictly increasing or decreasing
        // This will sometimes cause fall damage to be negated.
        let velocity = (position.y - fall_damage.last_position.y)
            / now.duration_since(fall_damage.last_update).as_secs_f64();
        if velocity > -0.1 {
            if fall_damage.hearts.saturating_sub(3) != 0 {
                damage_events.write(PlayerDamageEvent {
                    player_entity: position_update.player_entity,
                    damage: fall_damage.hearts - 3,
                    knock_back: None,
                });
            }
            fall_damage.hearts = 0;
        } else if velocity > -3.5 {
            // If you move slowly downwards you should take no damage
            fall_damage.hearts = 0;
        } else {
            let blocks_fallen = (fall_damage.last_position.floor() - position.y.floor()).y;
            fall_damage.hearts += blocks_fallen.max(0.0) as u32;
        }

        fall_damage.last_position = position;
        fall_damage.last_update = now;
    }
}

fn change_health(
    mut commands: Commands,
    net: Res<Server>,
    audio: AudioPlayer,
    time: Res<Time>,
    mut health_query: Query<(
        Entity,
        &GameMode,
        &Transform,
        &mut Inventory,
        Mut<Equipment>,
        Mut<Health>,
    )>,
    mut damage_events: MessageReader<PlayerDamageEvent>,
    mut heal_events: MessageReader<HealEvent>,
    mut rng: Local<Rng>,
) {
    for (player_entity, _, _, _, _, mut health) in health_query.iter_mut() {
        if let Some(invincibility_timer) = &mut health.invincibility {
            invincibility_timer.tick(time.delta());
            if invincibility_timer.just_finished() {
                health.invincibility = None;
            }
        }

        if health.is_added() {
            net.send_one(player_entity, health.build_interface());
            if health.is_dead() {
                net.send_one(
                    player_entity,
                    InterfaceVisibility::Open("death".to_owned()).to_message(),
                );
            }
        }
    }

    for damage_event in damage_events.read() {
        let (_, game_mode, transform, mut inventory, mut equipment, mut health) =
            health_query.get_mut(damage_event.player_entity).unwrap();

        if health.is_dead() || health.is_invincible() || *game_mode != GameMode::Survival {
            continue;
        }

        health.invincibility = Some(Timer::from_seconds(0.5, TimerMode::Once));

        if let Some(knock_back) = damage_event.knock_back {
            net.send_one(
                damage_event.player_entity,
                MovementPluginPacket::Velocity(knock_back.as_vec3()).to_message(),
            );
        }

        let interface_update = health.take_damage(damage_event.damage);

        net.send_one(damage_event.player_entity, interface_update);
        audio.play_at(transform.translation, Sound::new("player_damage.ogg"));

        if health.is_dead() {
            // Reborrow to allow split borrowing
            let equipment = equipment.into_inner();

            for item_stack in inventory.iter_mut().chain([
                &mut equipment.helmet,
                &mut equipment.chestplate,
                &mut equipment.leggings,
                &mut equipment.boots,
            ]) {
                if item_stack.is_empty() {
                    continue;
                }

                let random_direction = (rng.next_f32() * std::f32::consts::TAU) as f64;
                let velocity_x = random_direction.sin() as f64 * 15.0 * rng.next_f32() as f64;
                let velocity_z = random_direction.cos() as f64 * 15.0 * rng.next_f32() as f64;
                let velocity_y = 6.5;

                let new_item_stack = std::mem::take(item_stack);
                commands.spawn((
                    DroppedItem::new(new_item_stack),
                    transform.clone(),
                    Physics {
                        velocity: DVec3::new(velocity_x, velocity_y, velocity_z),
                        ..default()
                    },
                ));
            }

            net.send_one(
                damage_event.player_entity,
                InterfaceVisibility::Open("death".to_owned()).to_message(),
            );
        }
    }

    for heal_event in heal_events.read() {
        let (_, _, _, _, _, mut health) = health_query.get_mut(heal_event.player_entity).unwrap();
        let interface_update = health.heal(heal_event.healing);
        net.send_one(heal_event.player_entity, interface_update);
    }
}

#[derive(Deserialize)]
struct Respawn;

impl PluginPacket for Respawn {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("death");
}

// TODO: This should test that your health is zero.
fn respawn_button(
    net: Res<Server>,
    mut respawn_requests: MessageReader<PluginMessage<Respawn>>,
    mut respawn_events: MessageWriter<RespawnEvent>,
) {
    for request in respawn_requests.read() {
        respawn_events.write(RespawnEvent {
            player_entity: request.player_entity,
        });

        net.send_one(
            request.player_entity,
            InterfaceVisibility::Close("death".to_owned()).to_message(),
        );
    }
}
