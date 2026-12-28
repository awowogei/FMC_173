use fmc::{
    items::drop_table::DropTable,
    math::{DQuat, DVec3},
    models::{AnimationPlayer, Model, Models},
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

pub struct ChickenPlugin;
impl Plugin for ChickenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, (follow_path, fall));
    }
}

#[derive(Component, Default)]
struct Chicken {
    flapping: bool,
}

impl Chicken {
    const EYES: DVec3 = DVec3::new(0.0, 0.9, -0.4);
}

#[derive(Bundle)]
struct ChickenBundle {
    chicken: Chicken,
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

impl Default for ChickenBundle {
    fn default() -> Self {
        Self {
            chicken: Chicken::default(),
            health: MobHealth::new(6),
            physics: Physics::default(),
            path_finder: PathFinder::new(2, 1, 1),
            collider: Collider::from_min_max(
                DVec3::new(-0.3, 0.0, -0.3),
                DVec3::new(0.3, 0.9, 0.3),
            ),
            hits: HandHits::default(),
            wanderer: Wanderer::new(2.0, 5.0),
            mob_head: MobHead::new(
                Chicken::EYES,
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
    let model_id = models.get_config_by_name("chicken").unwrap().id;

    let spawn_function = move |commands: &mut EntityCommands| {
        commands.insert((ChickenBundle::default(), Model::Asset(model_id)));
    };

    let feather = items.get_id("feather").unwrap();
    let drop_table = DropTable::new(1.0, &vec![(feather, 1.0, 0, 2)]).unwrap();

    let mob_id = mobs.add_mob(MobConfig {
        kind: MobKind::Friendly,
        spawn_function: Box::new(spawn_function),
        sounds: MobSoundCollection {
            random: vec![
                "mobs/chicken/random_1.ogg".to_owned(),
                "mobs/chicken/random_2.ogg".to_owned(),
                "mobs/chicken/random_3.ogg".to_owned(),
            ],
            damage: vec![
                "mobs/chicken/hurt_1.ogg".to_owned(),
                "mobs/chicken/hurt_2.ogg".to_owned(),
            ],
            death: vec![
                "mobs/chicken/hurt_1.ogg".to_owned(),
                "mobs/chicken/hurt_2.ogg".to_owned(),
            ],
        },
        drop_tables: vec![drop_table],
    });

    random_mobs.add_friendly(4, mob_id);

    let chicken_crate_id = items.get_id("chicken_crate").unwrap();
    mob_crates.add_crate(chicken_crate_id, mob_id);
}

fn fall(
    models: Res<Models>,
    mut chickens: Query<(&mut Chicken, &mut Physics, &MobHealth, &mut AnimationPlayer)>,
) {
    for (mut chicken, mut physics, health, mut animation_player) in chickens.iter_mut() {
        physics.velocity.y = physics.velocity.y.max(-3.0);

        let should_flap = !physics.is_grounded() && !health.is_dead();
        if should_flap == chicken.flapping {
            continue;
        }
        chicken.flapping = should_flap;

        let flap_animation = models.get_config_by_name("chicken").unwrap().animations["flap"];
        if should_flap {
            animation_player.play(flap_animation).repeat();
        } else {
            animation_player.finish(flap_animation);
        }
    }
}

const JUMP_VELOCITY: f64 = 9.6;
const WALKING_SPEED: f64 = 2.0;

fn follow_path(
    time: Res<Time>,
    mut chickens: Query<
        (
            &MobHealth,
            &mut PathFinder,
            &mut Physics,
            &mut Transform,
            &mut MobHead,
        ),
        With<Chicken>,
    >,
) {
    for (health, mut path_finder, mut physics, mut transform, mut mob_head) in chickens.iter_mut() {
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

        let mut speed = WALKING_SPEED * transform.forward().dot(direction).max(0.0);

        if !physics.is_grounded() {
            speed *= 0.1;
        }

        physics.accelerate(transform.forward(), speed);
    }
}
