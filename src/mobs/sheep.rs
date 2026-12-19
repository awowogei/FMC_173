use fmc::{
    math::{DQuat, DVec3},
    models::{Model, ModelBones, Models},
    physics::{Collider, Physics},
    prelude::*,
};

use crate::{
    items::{ItemSystems, Items, spawn_crates::MobCrates},
    players::HandHits,
};

use super::{
    MobAnimations, MobConfig, MobHead, MobHealth, MobKind, MobRandomSound, MobSoundCollection,
    Mobs, RandomMobs, Wanderer, pathfinding::PathFinder,
};

pub struct SheepPlugin;
impl Plugin for SheepPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, (follow_path, update_wool.after(ItemSystems)));
    }
}

#[derive(Resource)]
struct SheepConfig {
    bones: Vec<usize>,
}

#[derive(Component)]
pub struct Sheep {
    pub has_wool: bool,
}

impl Default for Sheep {
    fn default() -> Self {
        Self { has_wool: true }
    }
}

impl Sheep {
    const EYES: DVec3 = DVec3::new(0.0, 1.1, -0.6);
    const WOOL_BONES: [&str; 7] = [
        "torso_wool",
        "head_wool",
        "tail_wool",
        "f_r_leg_wool",
        "f_l_leg_wool",
        "b_r_leg_wool",
        "b_l_leg_wool",
    ];
}

#[derive(Bundle)]
struct SheepBundle {
    sheep: Sheep,
    health: MobHealth,
    physics: Physics,
    path_finder: PathFinder,
    collider: Collider,
    hits: HandHits,
    wanderer: Wanderer,
    mob_head: MobHead,
    animations: MobAnimations,
    random_sound: MobRandomSound,
}

impl Default for SheepBundle {
    fn default() -> Self {
        Self {
            sheep: Sheep::default(),
            health: MobHealth::new(8),
            physics: Physics::default(),
            path_finder: PathFinder::new(2, 1, 1),
            collider: Collider::from_min_max(
                DVec3::new(-0.4, 0.0, -0.4),
                DVec3::new(0.4, 1.3, 0.4),
            ),
            hits: HandHits::default(),
            wanderer: Wanderer::new(2.0, 5.0),
            mob_head: MobHead::new(
                Sheep::EYES,
                std::f32::consts::FRAC_PI_8,
                std::f32::consts::FRAC_PI_8,
            ),
            animations: MobAnimations::default(),
            random_sound: MobRandomSound::default(),
        }
    }
}

fn setup(
    mut commands: Commands,
    items: Res<Items>,
    models: Res<Models>,
    mut mobs: ResMut<Mobs>,
    mut random_mobs: ResMut<RandomMobs>,
    mut mob_crates: ResMut<MobCrates>,
) {
    let model_config = models.get_config_by_name("sheep").unwrap();
    let model_id = model_config.id;

    let bones = Sheep::WOOL_BONES
        .iter()
        .map(|name| {
            *model_config
                .bones
                .get(*name)
                .unwrap_or_else(|| panic!("The sheep model is missing the '{}' bone", name))
        })
        .collect();
    commands.insert_resource(SheepConfig { bones });

    let spawn_function = move |commands: &mut EntityCommands| {
        commands.insert((SheepBundle::default(), Model::Asset(model_id)));
    };

    let mob_id = mobs.add_mob(MobConfig {
        kind: MobKind::Friendly,
        spawn_function: Box::new(spawn_function),
        sounds: MobSoundCollection {
            random: vec![
                "mobs/sheep/random_1.ogg".to_owned(),
                "mobs/sheep/random_2.ogg".to_owned(),
                "mobs/sheep/random_3.ogg".to_owned(),
            ],
            damage: vec![
                "mobs/sheep/random_1.ogg".to_owned(),
                "mobs/sheep/random_2.ogg".to_owned(),
                "mobs/sheep/random_3.ogg".to_owned(),
            ],
            death: vec![
                "mobs/sheep/random_1.ogg".to_owned(),
                "mobs/sheep/random_2.ogg".to_owned(),
                "mobs/sheep/random_3.ogg".to_owned(),
            ],
        },
        drop_tables: Vec::new(),
    });

    random_mobs.add_friendly(4, mob_id);

    let sheep_crate_id = items.get_id("sheep_crate").unwrap();
    mob_crates.add_crate(sheep_crate_id, mob_id);
}

fn update_wool(
    sheep_config: Res<SheepConfig>,
    mut sheep: Query<(&Sheep, &mut ModelBones), Changed<Sheep>>,
) {
    for (sheep, mut model_bones) in sheep.iter_mut() {
        for bone in sheep_config.bones.iter() {
            model_bones.set_visibility(*bone, sheep.has_wool);
        }
    }
}

const JUMP_VELOCITY: f64 = 9.6;
const WALKING_SPEED: f64 = 2.0;

fn follow_path(
    time: Res<Time>,
    mut sheep: Query<
        (
            &MobHealth,
            &mut PathFinder,
            &mut Physics,
            &mut Transform,
            &mut MobHead,
        ),
        With<Sheep>,
    >,
) {
    for (health, mut path_finder, mut physics, mut transform, mut mob_head) in sheep.iter_mut() {
        if health.is_dead() {
            continue;
        }

        let Some(next_position) = path_finder.next_node(transform.translation) else {
            continue;
        };

        let Some(direction) = (next_position - transform.translation)
            .with_y(0.0)
            .try_normalize()
        else {
            continue;
        };
        let rotation = DQuat::from_rotation_arc(DVec3::NEG_Z, direction);
        if transform.rotation.angle_between(rotation) > 0.1 {
            mob_head.goal_yaw = rotation.to_euler(EulerRot::YXZ).0 as f32;
            mob_head.goal_pitch = 0.0;
        }
        let max_rotation = time.delta_secs_f64() * std::f64::consts::TAU;
        transform.rotation = transform.rotation.rotate_towards(rotation, max_rotation);

        if next_position.y - transform.translation.y > 0.1
            && physics.is_against_wall()
            && physics.is_grounded()
        {
            physics.velocity.y = JUMP_VELOCITY;
        }

        let speed = WALKING_SPEED * transform.forward().dot(direction).max(0.0);
        physics.accelerate(transform.forward(), speed);
    }
}
