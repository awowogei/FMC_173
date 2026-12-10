use fmc::{
    blocks::BlockId,
    prelude::*,
    world::{BlockUpdate, ScheduledTick, TickSchedule},
};

use super::Blocks;

pub struct WheatPlugin;
impl Plugin for WheatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup).add_systems(Update, grow);
    }
}

#[derive(Resource)]
struct WheatStages([BlockId; 8]);

impl WheatStages {
    fn next(&self, block_id: BlockId) -> Option<BlockId> {
        let stage = self.0.iter().position(|stage_id| *stage_id == block_id)?;
        self.0.get(stage + 1).copied()
    }
}

fn setup(mut commands: Commands, blocks: Res<Blocks>, mut tick_schedule: ResMut<TickSchedule>) {
    let stages: [BlockId; 8] =
        std::array::from_fn(|stage| blocks.get_id(&format!("wheat_{stage}")));

    for block_id in &stages[..7] {
        tick_schedule.tick_on_repeat(*block_id, 60.0, 180.0);
    }

    commands.insert_resource(WheatStages(stages));
}

fn grow(
    stages: Res<WheatStages>,
    mut ticks: MessageReader<ScheduledTick>,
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
