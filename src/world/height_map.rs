use std::collections::HashMap;

use fmc::{
    blocks::{BlockId, BlockPosition},
    prelude::*,
    world::{
        ChangedBlockEvent, ChunkLoadEvent, ChunkUnloadEvent, WorldMap,
        chunk::{Chunk, ChunkPosition},
    },
};

use super::blocks::Blocks;

pub struct HeightMapPlugin;
impl Plugin for HeightMapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeightMap>()
            .add_systems(PostUpdate, update_height_map);
    }
}

struct Column {
    heights: [i32; Chunk::SIZE * Chunk::SIZE],
    loaded_chunks: u32,
}

#[derive(Resource, Default)]
pub struct HeightMap {
    columns: HashMap<IVec2, Column>,
}

impl HeightMap {
    pub fn get(&self, position: BlockPosition) -> Option<i32> {
        let column = self.columns.get(&ChunkPosition::from(position).xz())?;
        let height = column.heights[position.as_chunk_index() >> 4];
        (height != i32::MIN).then_some(height)
    }

    pub fn is_exposed(&self, position: BlockPosition) -> bool {
        self.get(position).is_none_or(|height| position.y > height)
    }

    fn add_chunk(&mut self, position: ChunkPosition, chunk: &Chunk, blocks: &Blocks) {
        let Some(column) = self.columns.get_mut(&position.xz()) else {
            return;
        };

        if chunk.is_uniform() && !is_top(chunk.blocks[0], blocks) {
            return;
        }

        for (index, height) in column.heights.iter_mut().enumerate() {
            for y in (0..Chunk::SIZE).rev() {
                let block_height = position.y + y as i32;
                if block_height <= *height {
                    break;
                }

                if is_top(chunk[index << 4 | y], blocks) {
                    *height = block_height;
                    break;
                }
            }
        }
    }
}

fn is_top(block_id: BlockId, blocks: &Blocks) -> bool {
    let block_config = blocks.get_config(&block_id);
    block_config.is_solid() || block_config.density > 0.0
}

fn find_top_below(mut position: BlockPosition, world_map: &WorldMap, blocks: &Blocks) -> i32 {
    while let Some(block_id) = world_map.get_block(position) {
        if is_top(block_id, blocks) {
            return position.y;
        }
        position.y -= 1;
    }

    i32::MIN
}

fn update_height_map(
    world_map: Res<WorldMap>,
    blocks: Res<Blocks>,
    mut height_map: ResMut<HeightMap>,
    mut loaded_chunks: MessageReader<ChunkLoadEvent>,
    mut changed_blocks: MessageReader<ChangedBlockEvent>,
    mut unloaded_chunks: MessageReader<ChunkUnloadEvent>,
) {
    for event in loaded_chunks.read() {
        height_map
            .columns
            .entry(event.position.xz())
            .or_insert(Column {
                heights: [i32::MIN; Chunk::SIZE * Chunk::SIZE],
                loaded_chunks: 0,
            })
            .loaded_chunks += 1;

        for position in event.position.neighbourhood() {
            if let Some(chunk) = world_map.get_chunk(&position) {
                height_map.add_chunk(position, chunk, &blocks);
            }
        }
    }

    for event in changed_blocks.read() {
        let column_position = ChunkPosition::from(event.position).xz();
        let Some(column) = height_map.columns.get_mut(&column_position) else {
            continue;
        };

        let height = &mut column.heights[event.position.as_chunk_index() >> 4];
        if is_top(event.to.0, &blocks) {
            *height = event.position.y.max(*height);
        } else if event.position.y == *height {
            *height = find_top_below(event.position, &world_map, &blocks);
        }
    }

    for event in unloaded_chunks.read() {
        let column_position = event.position.xz();
        let Some(column) = height_map.columns.get_mut(&column_position) else {
            continue;
        };

        column.loaded_chunks -= 1;
        if column.loaded_chunks == 0 {
            height_map.columns.remove(&column_position);
        }
    }
}
