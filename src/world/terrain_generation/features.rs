use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use fmc::{
    blocks::{BlockId, BlockPosition},
    prelude::*,
    world::chunk::ChunkPosition,
};

use super::PartialChunk;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct FeaturePriority {
    // Each feature gets its importance by where it is defined in the blueprints, those defined
    // first get priority over those defined later
    pub importance: usize,
    // If that fails, we give priority by position
    pub position: ChunkPosition,
    // If that fails, we give priority by which order they were generated in.
    pub generation_index: usize,
}

impl Ord for FeaturePriority {
    fn cmp(&self, other: &Self) -> Ordering {
        self.importance
            .cmp(&other.importance)
            .then_with(|| other.position.to_array().cmp(&self.position.to_array()))
            .then_with(|| other.generation_index.cmp(&self.generation_index))
    }
}

impl PartialOrd for FeaturePriority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Default)]
pub struct Feature {
    pub priority: FeaturePriority,
    bounding_boxes: Vec<(BlockPosition, BlockPosition)>,
    // TODO: Replacement rules should be more granular. Blueprints may consist of many
    // sub-blueprints that each have their own replacement rules that should be followed only for
    // that blueprint.
    // TODO: This is really inefficient. Most features will match against a single block like air
    // or stone, it doesn't make sense to do a lookup, might even be best to do linear search.
    // Enum {
    //     Any, Can replace anything
    //     Single(BlockId), Can replace a single block, fast comparison
    //     Afew([Option<BlockId>; 5]), If there's 2-5 replace rules this is probably faster to search
    //     Many(Hashset<BlockId>), If there are more, benchmark length when faster to do lookup
    //     than search the above.
    //     Magic(...), You probably want some way to do "if replacing this block, use that block",
    //     like ores for different types of stone.
    // }
    // https://gist.github.com/daboross/976978d8200caf86e02acb6805961195 says really long at bottom
    can_replace: Arc<HashSet<BlockId>>,
    blocks: HashMap<ChunkPosition, Vec<(usize, BlockId)>>,
}

impl Feature {
    pub fn new(can_replace: &Arc<HashSet<BlockId>>) -> Self {
        Self {
            can_replace: can_replace.clone(),
            ..Default::default()
        }
    }

    pub fn insert_block(&mut self, position: BlockPosition, block_id: BlockId) {
        self.blocks
            .entry(ChunkPosition::from(position))
            .or_default()
            .push((position.as_chunk_index(), block_id));
    }

    pub fn add_bounding_box(&mut self, min: BlockPosition, max: BlockPosition) {
        assert!(min.cmple(*max).all());
        self.bounding_boxes.push((min, max));
    }

    pub fn in_chunk(&self, chunk_position: ChunkPosition) -> bool {
        self.blocks.contains_key(&chunk_position)
    }

    pub fn has_bounding_boxes(&self) -> bool {
        !self.bounding_boxes.is_empty()
    }

    pub fn fits_terrain(&self, surroundings: &[PartialChunk]) -> bool {
        for (min, max) in self.bounding_boxes.iter() {
            for x in min.x..=max.x {
                for z in min.z..=max.z {
                    for y in min.y..=max.y {
                        let position = BlockPosition::new(x, y, z);
                        let chunk_position = ChunkPosition::from(position);

                        let Some(chunk) = surroundings
                            .iter()
                            .find(|chunk| chunk.position == chunk_position)
                        else {
                            warn!(
                                "Found a feature that has a reach more than the length of a chunk. It's time to get strict, @the devs"
                            );
                            return false;
                        };

                        let block = chunk[position.as_chunk_index()];
                        if !self.can_replace.contains(&block) {
                            return false;
                        }
                    }
                }
            }
        }

        true
    }

    pub fn has_priority(&self, surroundings: &[PartialChunk]) -> bool {
        !surroundings
            .iter()
            .flat_map(|chunk| chunk.features.iter())
            .any(|other| other.priority > self.priority && other.overlaps(self))
    }

    fn overlaps(&self, other: &Feature) -> bool {
        self.bounding_boxes.iter().any(|(min, max)| {
            other.bounding_boxes.iter().any(|(other_min, other_max)| {
                min.cmple(**other_max).all() && max.cmpge(**other_min).all()
            })
        })
    }

    pub fn place(&self, chunk: &mut PartialChunk) {
        let Some(blocks) = self.blocks.get(&chunk.position) else {
            return;
        };

        for (index, block_id) in blocks {
            if self.can_replace.contains(&chunk[*index]) {
                chunk[*index] = *block_id;
            }
        }
    }
}
