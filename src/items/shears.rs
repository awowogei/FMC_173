use fmc::{
    audio::{AudioPlayer, Sound},
    items::{ItemId, ItemStack},
    math::DVec3,
    players::{Player, Targets},
    prelude::*,
    random::{Rng, UniformDistribution},
};

use super::{DroppedItem, ItemAction, ItemEvents, Items};
use crate::mobs::{MobHealth, sheep::Sheep};

pub struct ShearsPlugin;
impl Plugin for ShearsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, register_shears)
            .add_systems(Update, use_shears.in_set(super::ItemSystems));
    }
}

#[derive(Component)]
struct ShearsConfig {
    wool: ItemId,
}

fn register_shears(mut commands: Commands, items: Res<Items>) {
    let item_id = items.get_id("shears").unwrap();
    commands.spawn((
        ItemEvents::new(item_id),
        ShearsConfig {
            wool: items.get_id("white_wool").unwrap(),
        },
    ));
}

fn use_shears(
    mut commands: Commands,
    audio: AudioPlayer,
    player_query: Query<&Targets, With<Player>>,
    mut shears_query: Query<(&mut ItemEvents, &ShearsConfig), Changed<ItemEvents>>,
    mut sheep_query: Query<(&mut Sheep, &MobHealth, &Transform)>,
    mut rng: Local<Rng>,
) {
    let Ok((mut events, config)) = shears_query.single_mut() else {
        return;
    };

    for event in events.read() {
        if event.action != ItemAction::Use {
            continue;
        }

        let targets = player_query.get(event.player_entity).unwrap();

        let Some(entity) = targets.iter().last().and_then(|target| target.entity()) else {
            continue;
        };

        if let Ok((mut sheep, health, transform)) = sheep_query.get_mut(entity) {
            if health.is_dead() || !sheep.has_wool {
                continue;
            }

            sheep.has_wool = false;

            audio.play_at(
                transform.translation,
                Sound::new("shears.ogg").with_volume(1.0),
            );

            let count = UniformDistribution::new(1, 2).sample(&mut rng);
            for _ in 0..count {
                commands.spawn((
                    DroppedItem::new(ItemStack::new(config.wool, 1)),
                    Transform::from_translation(transform.translation + DVec3::Y),
                ));
            }
        }
    }
}
