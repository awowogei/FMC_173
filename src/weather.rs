use fmc::{
    blocks::BlockPosition,
    commands::{AddCommand, Command, CommandError},
    math::DVec3,
    networking::Server,
    particles::ParticleEffects,
    players::{Camera, Player},
    prelude::*,
    protocol::messages,
    random::Rng,
};

use crate::world::height_map::HeightMap;

const OVERCAST_SHADER_SLOT: u32 = 1;
const TRANSITION_TIME: f32 = 10.0;
const RAIN_COLOR: Vec4 = Vec4::new(0.26, 0.44, 0.9, 1.0);

pub struct WeatherPlugin;
impl Plugin for WeatherPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Weather>()
            .add_command::<RainCommand>()
            .add_systems(
                Update,
                (
                    handle_weather_command,
                    handle_wind,
                    update_overcast,
                    update_rain,
                    play_rain_sound,
                ),
            );
    }
}

#[derive(Resource, Default)]
pub struct Weather {
    pub is_raining: bool,
    /// Wind velocity
    pub wind: Vec3,
    /// How overcast it is in percent
    pub overcast: f32,
}

impl Weather {
    fn rain(&self) -> f32 {
        // Rain is delayed by a lot and ramps up exponentially so you get a few drops first for a
        // long time, before you get instantly drenched.
        let progress = ((self.overcast - 0.3) / 0.7).max(0.0);
        (7.0 * progress).exp_m1() / 7.0_f32.exp_m1()
    }
}

fn handle_wind(net: Res<Server>, weather: Res<Weather>, new_players: Query<Entity, Added<Player>>) {
    for player in new_players.iter() {
        net.send_one(
            player,
            messages::ParticleWind {
                velocity: weather.wind,
            },
        );
    }
}

#[derive(Message)]
struct RainCommand;

impl Command for RainCommand {
    const NAME: &'static str = "weather";
    const USAGE: &'static str = "weather - Toggle the weather";

    fn parse(_source: Entity, _args: &[&str]) -> Result<Self, CommandError> {
        Ok(Self)
    }
}

fn handle_weather_command(
    mut weather: ResMut<Weather>,
    mut rain_commands: MessageReader<RainCommand>,
) {
    for _ in rain_commands.read() {
        weather.is_raining = !weather.is_raining;
    }
}

#[derive(Component, PartialEq)]
struct Rain {
    block_position: BlockPosition,
    transition_step: u32,
}

fn update_rain(
    mut commands: Commands,
    net: Res<Server>,
    weather: Res<Weather>,
    particle_effects: Res<ParticleEffects>,
    mut players: Query<(Entity, &GlobalTransform, Option<&mut Rain>), With<Player>>,
) {
    let (Some(rain_effect), Some(ripple_effect)) = (
        particle_effects.get_id("rain"),
        particle_effects.get_id("ripple_far"),
    ) else {
        panic!("Missing rain and ripple_far particle effects");
    };

    let interval = 0.005 / weather.rain();
    let transition_step = (weather.overcast * TRANSITION_TIME / 0.25) as u32;

    for (player, transform, previous_rain) in players.iter_mut() {
        let rain_id = player.index_u32();
        let ripple_id = u32::MAX - rain_id;

        if weather.rain() == 0.0 {
            if previous_rain.is_some() {
                commands.entity(player).remove::<Rain>();
                net.send_one(player, messages::DeleteParticleEmitter { id: rain_id });
                net.send_one(player, messages::DeleteParticleEmitter { id: ripple_id });
            }
            continue;
        }

        let new_rain = Rain {
            block_position: BlockPosition::from(transform.translation()),
            transition_step,
        };
        match previous_rain {
            Some(previous_rain) if *previous_rain == new_rain => continue,
            Some(mut previous_rain) => *previous_rain = new_rain,
            None => {
                commands.entity(player).insert(new_rain);
            }
        }

        net.send_one(
            player,
            messages::ParticleEmitter {
                id: rain_id,
                position: transform.translation(),
                rotation: Quat::IDENTITY,
                effect: rain_effect,
                textures: (1..=8).map(|i| format!("particles/rain_{i}.png")).collect(),
                color: RAIN_COLOR,
                interval: [interval, interval],
            },
        );

        net.send_one(
            player,
            messages::ParticleEmitter {
                id: ripple_id,
                position: transform.translation().with_y(0.875),
                rotation: Quat::IDENTITY,
                effect: ripple_effect,
                textures: vec!["particles/ripple.png".to_owned()],
                color: RAIN_COLOR,
                interval: [interval, interval],
            },
        );
    }
}

fn update_overcast(
    net: Res<Server>,
    time: Res<Time>,
    mut weather: ResMut<Weather>,
    new_players: Query<Entity, Added<Player>>,
) {
    let target = if weather.is_raining { 1.0 } else { 0.0 };
    let is_changing = weather.overcast != target;

    if is_changing {
        let max_step = time.delta_secs() / TRANSITION_TIME;
        let step = (target - weather.overcast).clamp(-max_step, max_step);
        weather.overcast += step;
    }

    let shader_data = messages::ShaderData {
        slot: OVERCAST_SHADER_SLOT,
        value: weather.overcast.to_bits(),
    };

    if is_changing {
        net.broadcast(shader_data);
        return;
    }

    for player in new_players.iter() {
        net.send_one(player, shader_data.clone());
    }
}

fn play_rain_sound(
    net: Res<Server>,
    weather: Res<Weather>,
    height_map: Res<HeightMap>,
    time: Res<Time>,
    players: Query<(Entity, &GlobalTransform, &Camera), With<Player>>,
    mut next_clip: Local<f32>,
    mut rng: Local<Rng>,
) {
    let rain = weather.rain();
    if rain == 0.0 {
        return;
    }

    *next_clip -= time.delta_secs();
    if *next_clip > 0.0 {
        return;
    }
    *next_clip = 0.15;

    for (player, transform, camera) in players.iter() {
        let head = transform.translation() + camera.offset;
        let head_block = BlockPosition::from(head);
        let is_covered = !height_map.is_exposed(head_block);

        let mut open_count = 0;
        let mut nearest_open = DVec3::INFINITY;
        let mut above_count = 0;
        let mut nearest_above = DVec3::INFINITY;

        for x in -5..=5 {
            for z in -5..=5 {
                let position = head_block + IVec3::new(x, 0, z);
                let Some(height) = height_map.get(position) else {
                    continue;
                };

                let surface = DVec3::new(
                    position.x as f64 + 0.5,
                    height as f64 + 1.0,
                    position.z as f64 + 0.5,
                );

                let (count, nearest) = if is_covered && height > head_block.y {
                    (&mut above_count, &mut nearest_above)
                } else {
                    (&mut open_count, &mut nearest_open)
                };

                *count += 1;
                if surface.distance_squared(head) < nearest.distance_squared(head) {
                    *nearest = surface;
                }
            }
        }

        let open = open_count as f32 / 121.0;
        let covered = above_count as f32 / 121.0;

        let all_clips = [1, 2, 3, 4, 5, 6, 7, 8].as_slice();
        let above_clips = [4, 5, 7, 8].as_slice();

        for (position, volume, speed, clips) in [
            (None, 0.45 * open * open * rain, 1.0, all_clips),
            (
                Some(nearest_open),
                0.45 * open * covered * rain,
                1.0,
                all_clips,
            ),
            (
                Some(nearest_above),
                0.225 * covered * rain,
                0.75,
                above_clips,
            ),
        ] {
            if volume == 0.0 {
                continue;
            }

            let clip = clips[(rng.next_f32() * clips.len() as f32) as usize];
            net.send_one(
                player,
                messages::Sound {
                    position,
                    volume,
                    speed: speed * (0.9 + 0.2 * rng.next_f32()),
                    sound: format!("rain_{clip}.ogg"),
                },
            );
        }
    }
}
