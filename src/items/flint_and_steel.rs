use fmc::{
    blocks::BlockId,
    players::{Player, Target, Targets},
    prelude::*,
    random::Rng,
};

use super::{ItemAction, ItemEvents, Items};
use crate::world::blocks::{Blocks, fire::Ignition, tnt::TntIgnition};

pub struct FlintAndSteelPlugin;
impl Plugin for FlintAndSteelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, register_flint_and_steel)
            .add_systems(Update, use_flint_and_steel.in_set(super::ItemSystems));
    }
}

#[derive(Component)]
struct FlintAndSteelConfig {
    tnt: BlockId,
}

fn register_flint_and_steel(mut commands: Commands, blocks: Res<Blocks>, items: Res<Items>) {
    let item_id = items.get_id("flint_and_steel").unwrap();
    commands.spawn((
        ItemEvents::new(item_id),
        FlintAndSteelConfig {
            tnt: blocks.get_id("tnt"),
        },
    ));
}

fn use_flint_and_steel(
    blocks: Res<Blocks>,
    player_query: Query<&Targets, With<Player>>,
    mut flint_and_steel_query: Query<(&mut ItemEvents, &FlintAndSteelConfig), Changed<ItemEvents>>,
    mut tnt_ignition_writer: MessageWriter<TntIgnition>,
    mut ignition_writer: MessageWriter<Ignition>,
    mut rng: Local<Rng>,
) {
    let Ok((mut events, config)) = flint_and_steel_query.single_mut() else {
        return;
    };

    for event in events.read() {
        if event.action != ItemAction::Use {
            continue;
        }

        let targets = player_query.get(event.player_entity).unwrap();

        let Some(Target::Block {
            block_position,
            block_id,
            block_face,
            ..
        }) = targets.get_first_block(|block_id| blocks.get_config(block_id).is_solid())
        else {
            continue;
        };

        if *block_id == config.tnt {
            let angle = rng.next_f32() * std::f32::consts::TAU;
            let velocity = Vec3::new(angle.sin() * 0.5, 4.0, angle.cos() * 0.5);

            tnt_ignition_writer.write(TntIgnition {
                position: *block_position,
                velocity,
                fuse: 4.0,
            });
        } else {
            ignition_writer.write(Ignition {
                position: *block_position + block_face.offset(),
            });
        }
    }
}
