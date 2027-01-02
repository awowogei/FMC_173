use fmc::{blocks::BlockId, random::Rng, world::chunk::ChunkPosition};

use crate::world::blocks::Blocks;
use caverns::{CavernGenerator, Caverns};
use tunnels::{TunnelGenerator, Tunnels};

mod caverns;
mod tunnels;

pub struct CaveGenerator {
    tunnels: TunnelGenerator,
    caverns: CavernGenerator,
}

impl CaveGenerator {
    pub fn new(rng: &mut Rng, blocks: &Blocks) -> Self {
        Self {
            tunnels: TunnelGenerator::new(rng, blocks),
            caverns: CavernGenerator::new(rng, blocks),
        }
    }

    pub fn generate(&self, chunk_position: ChunkPosition) -> Caves {
        Caves {
            tunnels: self.tunnels.generate(chunk_position),
            caverns: self.caverns.generate(chunk_position),
        }
    }
}

pub struct Caves {
    tunnels: Tunnels,
    caverns: Caverns,
}

impl Caves {
    pub fn get_block(
        &self,
        block_index: usize,
        block_height: i32,
        density: f32,
    ) -> Option<BlockId> {
        if let Some(block) = self.caverns.get_block(block_index, density) {
            return Some(block);
        }

        if let Some(block) = self.tunnels.get_block(block_index, block_height, density) {
            return Some(block);
        }

        None
    }
}
