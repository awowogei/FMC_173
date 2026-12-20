use fmc::{
    blocks::BlockId,
    prelude::*,
    world::{BlockTick, BlockTicks, BlockUpdate, TickMode},
};

use super::Blocks;

pub struct WheatPlugin;
impl Plugin for WheatPlugin {
    fn build(&self, app: &mut App) {
        app.add_block_tick::<Wheat>()
            .add_systems(Startup, setup)
            .add_systems(Update, grow);
    }
}

struct Wheat;

#[derive(Resource)]
struct WheatStages([BlockId; 8]);

impl WheatStages {
    fn next(&self, block_id: BlockId) -> Option<BlockId> {
        let stage = self.0.iter().position(|stage_id| *stage_id == block_id)?;
        self.0.get(stage + 1).copied()
    }
}

fn setup(mut commands: Commands, blocks: Res<Blocks>, mut block_ticks: ResMut<BlockTicks>) {
    let stages: [BlockId; 8] =
        std::array::from_fn(|stage| blocks.get_id(&format!("wheat_{stage}")));

    for block_id in &stages[..7] {
        block_ticks.register::<Wheat>(
            *block_id,
            TickMode::Repeat {
                min_seconds: 60.0,
                max_seconds: 180.0,
            },
        );
    }

    commands.insert_resource(WheatStages(stages));
}

fn grow(
    stages: Res<WheatStages>,
    mut ticks: MessageReader<BlockTick<Wheat>>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for tick in ticks.read() {
        let Some(next_stage) = stages.next(tick.block_id) else {
            continue;
        };

        block_update_writer.write(BlockUpdate::Swap {
            position: tick.position,
            block_id: next_stage,
            block_state: None,
        });
    }
}
