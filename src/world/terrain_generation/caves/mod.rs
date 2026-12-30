use fmc::{blocks::BlockId, random::Rng, world::chunk::ChunkPosition};

use crate::world::blocks::Blocks;
use chambers::{ChamberGenerator, Chambers};
use tunnels::{TunnelGenerator, Tunnels};

mod chambers;
mod tunnels;

pub struct CaveGenerator {
    tunnels: TunnelGenerator,
    chambers: ChamberGenerator,
}

impl CaveGenerator {
    pub fn new(rng: &mut Rng, blocks: &Blocks) -> Self {
        Self {
            tunnels: TunnelGenerator::new(rng, blocks),
            chambers: ChamberGenerator::new(rng, blocks),
        }
    }

    pub fn generate(&self, chunk_position: ChunkPosition) -> Caves {
        Caves {
            tunnels: self.tunnels.generate(chunk_position),
            chambers: self.chambers.generate(chunk_position),
        }
    }
}

pub struct Caves {
    tunnels: Tunnels,
    chambers: Chambers,
}

impl Caves {
    pub fn get_block(
        &self,
        block_index: usize,
        block_height: i32,
        density: f32,
    ) -> Option<BlockId> {
        if let Some(block) = self.chambers.get_block(block_index, block_height, density) {
            return Some(block);
        }

        if let Some(block) = self.tunnels.get_block(block_index, block_height, density) {
            return Some(block);
        }

        None
    }
}
