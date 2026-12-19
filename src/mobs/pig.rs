use fmc::{
    items::drop_table::DropTable,
    math::{DQuat, DVec3},
    models::{Model, Models},
    physics::{Collider, Physics},
    prelude::*,
};

use crate::{
    items::{Items, spawn_crates::MobCrates},
    players::HandHits,
};

use super::{
    MobAnimations, MobConfig, MobHead, MobHealth, MobKind, MobRandomSound, MobSoundCollection,
    Mobs, RandomMobs, Wanderer, pathfinding::PathFinder,
};

pub struct PigPlugin;
impl Plugin for PigPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, follow_path);
    }
}

#[derive(Component)]
struct Pig;

impl Pig {
    const EYES: DVec3 = DVec3::new(0.0, 0.8, -0.8);
}

#[derive(Bundle)]
struct PigBundle {
    pig: Pig,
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

impl Default for PigBundle {
    fn default() -> Self {
        Self {
            pig: Pig,
            health: MobHealth::new(10),
            physics: Physics::default(),
            path_finder: PathFinder::new(2, 1, 1),
            collider: Collider::from_min_max(
                DVec3::new(-0.4, 0.0, -0.4),
                DVec3::new(0.4, 1.0, 0.4),
            ),
            hits: HandHits::default(),
            wanderer: Wanderer::new(2.0, 5.0),
            mob_head: MobHead::new(
                Pig::EYES,
                std::f32::consts::FRAC_PI_8,
                std::f32::consts::FRAC_PI_8,
            ),
            animations: MobAnimations::default(),
            random_sound: MobRandomSound::default(),
        }
    }
}

fn setup(
    items: Res<Items>,
    models: Res<Models>,
    mut mobs: ResMut<Mobs>,
    mut random_mobs: ResMut<RandomMobs>,
    mut mob_crates: ResMut<MobCrates>,
) {
    let model_id = models.get_config_by_name("pig").unwrap().id;

    let spawn_function = move |commands: &mut EntityCommands| {
        commands.insert((PigBundle::default(), Model::Asset(model_id)));
    };

    let porkchop = items.get_id("porkchop").unwrap();
    let drop_table = DropTable::new(1.0, &vec![(porkchop, 1.0, 1, 2)]).unwrap();

    let mob_id = mobs.add_mob(MobConfig {
        kind: MobKind::Friendly,
        spawn_function: Box::new(spawn_function),
        sounds: MobSoundCollection {
            random: vec![
                "mobs/pig/random_1.ogg".to_owned(),
                "mobs/pig/random_2.ogg".to_owned(),
                "mobs/pig/random_3.ogg".to_owned(),
            ],
            damage: vec![
                "mobs/pig/random_1.ogg".to_owned(),
                "mobs/pig/random_2.ogg".to_owned(),
                "mobs/pig/random_3.ogg".to_owned(),
            ],
            death: vec!["mobs/pig/death.ogg".to_owned()],
        },
        drop_tables: vec![drop_table],
    });

    random_mobs.add_friendly(4, mob_id);

    let pig_crate_id = items.get_id("pig_crate").unwrap();
    mob_crates.add_crate(pig_crate_id, mob_id);
}

const JUMP_VELOCITY: f64 = 9.6;
const WALKING_SPEED: f64 = 2.0;

fn follow_path(
    time: Res<Time>,
    mut pigs: Query<
        (
            &MobHealth,
            &mut PathFinder,
            &mut Physics,
            &mut Transform,
            &mut MobHead,
        ),
        With<Pig>,
    >,
) {
    for (health, mut path_finder, mut physics, mut transform, mut mob_head) in pigs.iter_mut() {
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
