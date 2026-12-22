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

use crate::{
    players::PlayerVelocity,
    world::{blocks::BlockMaterials, height_map::HeightMap},
};

const OVERCAST_SHADER_SLOT: u32 = 1;
const BRIGHTNESS_SHADER_SLOT: u32 = 2;
const TRANSITION_TIME: f32 = 10.0;
const RAIN_COLOR: Vec4 = Vec4::new(0.26, 0.44, 0.9, 1.0);

pub struct WeatherPlugin;
impl Plugin for WeatherPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Weather>()
            .add_command::<WeatherCommand>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (
                    handle_weather_command,
                    handle_wind,
                    update_overcast,
                    update_rain,
                    update_snow,
                    update_snow_cover,
                    play_rain_sound,
                ),
            );
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Precipitation {
    #[default]
    Rain,
    Snow,
}

#[derive(Resource, Default)]
pub struct Weather {
    pub is_precipitating: bool,
    pub precipitation: Precipitation,
    /// Wind velocity
    pub wind: Vec3,
    /// How overcast it is in percent
    pub overcast: f32,
}

impl Weather {
    fn rain(&self) -> f32 {
        match self.precipitation {
            Precipitation::Rain => {
                // Rain is delayed by a lot and ramps up exponentially so you get a few drops first for a
                // long time, before you get instantly drenched.
                let progress = ((self.overcast - 0.3) / 0.7).max(0.0);
                (7.0 * progress).exp_m1() / 7.0_f32.exp_m1()
            }
            Precipitation::Snow => 0.0,
        }
    }

    fn snow(&self) -> f32 {
        match self.precipitation {
            Precipitation::Rain => 0.0,
            Precipitation::Snow => (7.0 * self.overcast).exp_m1() / 7.0_f32.exp_m1(),
        }
    }

    fn brightness(&self) -> f32 {
        let overcast_brightness = match self.precipitation {
            Precipitation::Rain => 0.3,
            Precipitation::Snow => 0.8,
        };
        1.0 - self.overcast * (1.0 - overcast_brightness)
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
enum WeatherCommand {
    Toggle,
    Clear,
    Start(Precipitation),
}

impl Command for WeatherCommand {
    const NAME: &'static str = "weather";
    const USAGE: &'static str = "weather [clear|rain|snow] - Set or toggle the weather";

    fn parse(_source: Entity, args: &[&str]) -> Result<Self, CommandError> {
        match args {
            [] => Ok(Self::Toggle),
            ["clear"] => Ok(Self::Clear),
            ["rain"] => Ok(Self::Start(Precipitation::Rain)),
            ["snow"] => Ok(Self::Start(Precipitation::Snow)),
            [weather] => Err(CommandError::Malformed {
                reason: format!("invalid weather '{weather}', use clear, rain or snow"),
            }),
            _ => Err(CommandError::Malformed {
                reason: "expected at most one argument".to_owned(),
            }),
        }
    }
}

fn handle_weather_command(
    mut weather: ResMut<Weather>,
    mut weather_commands: MessageReader<WeatherCommand>,
) {
    for command in weather_commands.read() {
        match command {
            WeatherCommand::Toggle => weather.is_precipitating = !weather.is_precipitating,
            WeatherCommand::Clear => weather.is_precipitating = false,
            WeatherCommand::Start(precipitation) => {
                weather.is_precipitating = true;
                weather.precipitation = *precipitation;
            }
        }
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
                texture: None,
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
                texture: None,
                color: RAIN_COLOR,
                interval: [interval, interval],
            },
        );
    }
}

#[derive(Component)]
struct Snow {
    block_position: BlockPosition,
    transition_step: u32,
    speed: u32,
}

fn update_snow(
    mut commands: Commands,
    net: Res<Server>,
    weather: Res<Weather>,
    particle_effects: Res<ParticleEffects>,
    mut players: Query<
        (Entity, &GlobalTransform, &PlayerVelocity, Option<&mut Snow>),
        With<Player>,
    >,
) {
    let (Some(snow_effect), Some(snow_front_effect)) = (
        particle_effects.get_id("snow"),
        particle_effects.get_id("snow_front"),
    ) else {
        panic!("Missing snow and snow_front particle effects");
    };

    let transition_step = (weather.overcast * TRANSITION_TIME / 0.25) as u32;

    for (player, transform, player_velocity, snow) in players.iter_mut() {
        let snow_id = u32::MAX / 2 - player.index_u32();
        let snow_front_id = u32::MAX / 2 + 1 + player.index_u32();

        if weather.snow() == 0.0 {
            if snow.is_some() {
                commands.entity(player).remove::<Snow>();
                net.send_one(player, messages::DeleteParticleEmitter { id: snow_id });
                net.send_one(
                    player,
                    messages::DeleteParticleEmitter { id: snow_front_id },
                );
            }
            continue;
        }

        const MAX_SNOW_SPEED: f64 = 22.0;
        let position = transform.translation();
        let block_position = BlockPosition::from(position);
        let speed = player_velocity
            .velocity
            .length()
            .min(MAX_SNOW_SPEED)
            .round() as u32;

        match snow {
            Some(mut snow) => {
                if snow.block_position == block_position
                    && snow.transition_step == transition_step
                    && snow.speed == speed
                {
                    continue;
                }
                snow.block_position = block_position;
                snow.transition_step = transition_step;
                snow.speed = speed;
            }
            None => {
                commands.entity(player).insert(Snow {
                    block_position,
                    transition_step,
                    speed,
                });
            }
        }

        let interval = 0.026 / weather.snow();
        net.send_one(
            player,
            messages::ParticleEmitter {
                id: snow_id,
                position,
                rotation: Quat::IDENTITY,
                effect: snow_effect,
                texture: None,
                color: Vec4::ONE,
                interval: [interval, interval],
            },
        );

        if speed == 0 {
            net.send_one(
                player,
                messages::DeleteParticleEmitter { id: snow_front_id },
            );
            continue;
        }

        const SNOW_FRONT_INTERVAL: f32 = 0.025;
        let interval = SNOW_FRONT_INTERVAL / weather.snow() / speed as f32;
        net.send_one(
            player,
            messages::ParticleEmitter {
                id: snow_front_id,
                position,
                rotation: Quat::IDENTITY,
                effect: snow_front_effect,
                texture: None,
                color: Vec4::ONE,
                interval: [interval, interval],
            },
        );
    }
}

// The colors a material fades between as it is covered by snow
struct SnowMaterial {
    name: &'static str,
    base_color: Vec4,
    snow_base_color: Vec4,
    overlay_color: Vec4,
    snow_overlay_color: Vec4,
    current_base_color: Vec4,
    current_overlay_color: Vec4,
}

impl SnowMaterial {
    fn update(&self) -> [Option<messages::BlockMaterialUpdate>; 2] {
        let overlay_color = messages::BlockMaterialUpdate::OverlayColor {
            material: self.name.to_owned(),
            color: self.current_overlay_color,
        };

        let base_color = if self.base_color != self.snow_base_color {
            Some(messages::BlockMaterialUpdate::BaseColor {
                material: self.name.to_owned(),
                color: self.current_base_color,
            })
        } else {
            None
        };

        [Some(overlay_color), base_color]
    }
}

#[derive(Resource)]
struct SnowCover {
    progress: f32,
    last_progress: f32,
    time: f32,
    materials: Vec<SnowMaterial>,
}

impl SnowCover {
    fn apply(&mut self, block_materials: &mut BlockMaterials) {
        for material in self.materials.iter_mut() {
            material.current_base_color = material
                .base_color
                .lerp(material.snow_base_color, self.progress);
            material.current_overlay_color = material
                .overlay_color
                .lerp(material.snow_overlay_color, self.progress);

            let block_material = block_materials.get_mut(material.name).unwrap();
            block_material.base_color = material.current_base_color;
            block_material.overlay_color = material.current_overlay_color;
        }
    }

    fn updates(&self) -> impl Iterator<Item = messages::BlockMaterialUpdate> {
        self.materials
            .iter()
            .flat_map(SnowMaterial::update)
            .flatten()
    }
}

fn setup(mut commands: Commands, block_materials: Res<BlockMaterials>) {
    const SNOW_MATERIALS: [(&str, f32, f32, f32); 4] = [
        ("grass", 5.0, 1.0, 1.0),
        ("leaves", 2.5, 0.6, 1.0),
        ("birch_leaves", 5.0, 0.7, 1.0),
        ("tall_grass", 5.0, 1.0, 0.52),
    ];

    let materials = SNOW_MATERIALS.map(|(name, snow_brightness, whiteness, base_brightness)| {
        let Some(material) = block_materials.get(name) else {
            panic!("No block material by the name '{name}'");
        };

        SnowMaterial {
            name,
            base_color: material.base_color,
            snow_base_color: (material.base_color * base_brightness).with_w(material.base_color.w),
            overlay_color: material.overlay_color,
            snow_overlay_color: (material.overlay_color.lerp(Vec4::ONE, whiteness)
                / base_brightness)
                .with_w(snow_brightness),
            current_base_color: material.base_color,
            current_overlay_color: material.overlay_color,
        }
    });

    commands.insert_resource(SnowCover {
        progress: 0.0,
        last_progress: 0.0,
        time: 0.0,
        materials: materials.into_iter().collect(),
    });
}

fn update_snow_cover(
    net: Res<Server>,
    time: Res<Time>,
    weather: Res<Weather>,
    mut snow_cover: ResMut<SnowCover>,
    mut block_materials: ResMut<BlockMaterials>,
    new_players: Query<Entity, Added<Player>>,
) {
    const FALL_TIME: f32 = 20.0;
    const COVER_TIME: f32 = 20.0;
    const MELT_TIME: f32 = 120.0;
    const MIN_CHANGE: f32 = 1.0 / 128.0;

    let intensity = weather.snow();
    let change = if intensity > 0.0 {
        snow_cover.time += time.delta_secs();
        if snow_cover.time >= FALL_TIME {
            intensity * time.delta_secs() / COVER_TIME
        } else {
            0.0
        }
    } else {
        snow_cover.time = 0.0;
        -time.delta_secs() / MELT_TIME
    };

    let progress = (snow_cover.progress + change).clamp(0.0, 1.0);
    snow_cover.progress = progress;

    let is_settled = progress == 0.0 || progress == 1.0;

    let difference = (progress - snow_cover.last_progress).abs();
    if difference >= MIN_CHANGE || (is_settled && difference > 0.0) {
        snow_cover.last_progress = progress;

        snow_cover.apply(&mut block_materials);
        for material_update in snow_cover.updates() {
            net.broadcast(material_update);
        }
        return;
    }

    if progress != 0.0 {
        for player in new_players.iter() {
            for material_update in snow_cover.updates() {
                net.send_one(player, material_update);
            }
        }
    }
}

fn update_overcast(
    net: Res<Server>,
    time: Res<Time>,
    mut weather: ResMut<Weather>,
    new_players: Query<Entity, Added<Player>>,
) {
    let target = if weather.is_precipitating { 1.0 } else { 0.0 };
    let is_changing = weather.is_changed() || weather.overcast != target;

    if is_changing {
        let max_step = time.delta_secs() / TRANSITION_TIME;
        let step = (target - weather.overcast).clamp(-max_step, max_step);
        weather.overcast += step;
    }

    let shader_data = [
        (OVERCAST_SHADER_SLOT, weather.overcast),
        (BRIGHTNESS_SHADER_SLOT, weather.brightness()),
    ]
    .map(|(slot, value)| messages::ShaderData {
        slot,
        value: value.to_bits(),
    });

    if is_changing {
        for data in shader_data {
            net.broadcast(data);
        }
        return;
    }

    for player in new_players.iter() {
        for data in &shader_data {
            net.send_one(player, data.clone());
        }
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
