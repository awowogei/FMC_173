use fmc::{
    prelude::*,
    random::Rng,
    world::{BlockTick, BlockTicks, BlockUpdate, TickMode, WorldMap},
};

use super::Blocks;

pub struct GrassPlugin;
impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        app.add_block_tick::<Grass>()
            .add_systems(Startup, setup)
            .add_systems(Update, spread);
    }
}

struct Grass;

fn setup(blocks: Res<Blocks>, mut block_ticks: ResMut<BlockTicks>) {
    block_ticks.register::<Grass>(blocks.get_id("grass"), TickMode::Random);
}

fn spread(
    blocks: Res<Blocks>,
    world_map: Res<WorldMap>,
    mut ticks: MessageReader<BlockTick<Grass>>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
    mut rng: Local<Rng>,
) {
    let dirt = blocks.get_id("dirt");

    for tick in ticks.read() {
        // TODO: Can't do this yet because tree placement isn't deterministic. If the grass turns to
        // dirt it gets saved in the database. "Just spawn it with dirt below" -> gets turned into
        // grass when the tree moves.
        //
        // if let Some(above) = world_map.get_block(tick.position + IVec3::Y)
        //     && blocks.get_config(&above).is_solid()
        // {
        //     block_update_writer.write(BlockUpdate::Replace {
        //         position: tick.position,
        //         block_id: dirt,
        //         block_state: None,
        //         block_data: None,
        //     });
        //     continue;
        // }

        for _ in 0..4 {
            let offset = IVec3::new(
                (rng.next_usize() % 5) as i32 - 2,
                (rng.next_usize() % 5) as i32 - 2,
                (rng.next_usize() % 5) as i32 - 2,
            );
            let position = tick.position + offset;

            if world_map.get_block(position) == Some(dirt)
                && world_map
                    .get_block(position + IVec3::Y)
                    .is_some_and(|block_id| {
                        let above = blocks.get_config(&block_id);
                        !above.is_solid() && above.density == 0.0
                    })
            {
                block_update_writer.write(BlockUpdate::Replace {
                    position,
                    block_id: tick.block_id,
                    block_state: None,
                    block_data: None,
                });
            }
        }
    }
}
