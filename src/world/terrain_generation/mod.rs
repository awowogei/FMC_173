use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use fmc::{
    blocks::BlockId,
    world::{
        TerrainGenerator,
        chunk::{Chunk, ChunkPosition},
    },
};

use earth::Earth;
use features::Feature;

mod blueprints;
pub mod earth;
mod features;

pub struct ChunkGenerator {
    earth: Earth,
    cache: ChunkCache,
}

impl TerrainGenerator for ChunkGenerator {
    fn generate_chunk(&self, chunk_position: ChunkPosition) -> Chunk {
        let chunk = self.advance_chunk(chunk_position, Stage::LAST);
        self.cache.tick();
        chunk.into()
    }
}

impl ChunkGenerator {
    pub fn new(earth: Earth) -> Self {
        Self {
            earth,
            cache: ChunkCache::default(),
        }
    }

    fn get_chunk(&self, position: ChunkPosition, stage: Stage) -> PartialChunk {
        let [cached] = self.cache.get([position]);
        self.get_stage(&cached, position, stage)
    }

    fn get_neighbours(&self, position: ChunkPosition, stage: Stage) -> [PartialChunk; 27] {
        let positions = position.neighbourhood();
        let cached = self.cache.get(positions);
        std::array::from_fn(|index| self.get_stage(&cached[index], positions[index], stage))
    }

    fn get_stage(
        &self,
        cached: &CachedChunk,
        position: ChunkPosition,
        stage: Stage,
    ) -> PartialChunk {
        cached.stages[stage as usize]
            .get_or_init(|| self.advance_chunk(position, stage))
            .clone()
    }

    fn advance_chunk(&self, position: ChunkPosition, stage: Stage) -> PartialChunk {
        let mut chunk = match stage.previous() {
            Some(previous) => self.get_chunk(position, previous),
            None => self.earth.new_chunk(position),
        };
        self.earth.run_stage(stage, &mut chunk, self);
        chunk
    }

    fn place_features(&self, chunk: &mut PartialChunk) {
        let neighbours = self.get_neighbours(chunk.position, Stage::GenerateFeatures);
        let mut features: Vec<&Feature> = Vec::new();

        for origin in neighbours.iter() {
            let (bounded, unbounded): (Vec<&Feature>, Vec<&Feature>) = origin
                .features
                .iter()
                .filter(|feature| feature.in_chunk(chunk.position))
                .partition(|feature| feature.has_bounding_boxes());
            features.extend(unbounded);

            if bounded.is_empty() {
                continue;
            }

            let fetched;
            let surroundings = if origin.position == chunk.position {
                &neighbours
            } else {
                fetched = self.get_neighbours(origin.position, Stage::GenerateFeatures);
                &fetched
            };

            features.extend(bounded.into_iter().filter(|feature| {
                feature.fits_terrain(surroundings) && feature.has_priority(surroundings)
            }));
        }

        features.sort_by(|a, b| b.priority.cmp(&a.priority));
        for feature in features {
            feature.place(chunk);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Terrain,
    GenerateFeatures,
    PlaceFeatures,
}

impl Stage {
    const ALL: [Self; 3] = [Self::Terrain, Self::GenerateFeatures, Self::PlaceFeatures];
    const COUNT: usize = Self::ALL.len();
    const LAST: Self = Self::ALL[Self::COUNT - 1];

    fn previous(self) -> Option<Self> {
        let index = (self as usize).checked_sub(1)?;
        Some(Self::ALL[index])
    }
}

#[derive(Clone)]
struct PartialChunk {
    position: ChunkPosition,
    blocks: Arc<Vec<BlockId>>,
    features: Arc<Vec<Feature>>,
}

impl PartialChunk {
    fn new(position: ChunkPosition, block_id: BlockId) -> Self {
        Self {
            position,
            blocks: Arc::new(vec![block_id]),
            features: Arc::default(),
        }
    }

    fn is_uniform(&self) -> bool {
        self.blocks.len() == 1
    }
}

impl Index<usize> for PartialChunk {
    type Output = BlockId;

    fn index(&self, index: usize) -> &Self::Output {
        if self.is_uniform() {
            &self.blocks[0]
        } else {
            &self.blocks[index]
        }
    }
}

impl IndexMut<usize> for PartialChunk {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        if self.is_uniform() {
            self.blocks = Arc::new(vec![self.blocks[0]; Chunk::SIZE.pow(3)]);
        }
        &mut Arc::make_mut(&mut self.blocks)[index]
    }
}

impl From<PartialChunk> for Chunk {
    fn from(partial: PartialChunk) -> Self {
        Chunk {
            blocks: Arc::unwrap_or_clone(partial.blocks),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct CachedChunk {
    stages: [OnceLock<PartialChunk>; Stage::COUNT],
    last_used: AtomicU64,
}

#[derive(Default)]
struct ChunkCache {
    chunks: Mutex<HashMap<ChunkPosition, Arc<CachedChunk>>>,
    finished_chunks: AtomicU64,
}

impl ChunkCache {
    fn get<const N: usize>(&self, positions: [ChunkPosition; N]) -> [Arc<CachedChunk>; N] {
        let now = self.finished_chunks.load(Ordering::Relaxed);
        let mut chunks = self.chunks.lock().unwrap();

        positions.map(|position| {
            let cached = chunks.entry(position).or_default();
            cached.last_used.store(now, Ordering::Relaxed);
            cached.clone()
        })
    }

    fn tick(&self) {
        // How many chunks need to be generated where a chunk goes unused before it gets cleared
        // from the cache.
        const MAX_UNUSED_AGE: u64 = 16384;
        // How many chunks are generated between each check
        const CLEAR_INTERVAL: u64 = 256;

        let now = self.finished_chunks.fetch_add(1, Ordering::Relaxed) + 1;
        if now % CLEAR_INTERVAL != 0 {
            return;
        }

        let unused: Vec<_> = self
            .chunks
            .lock()
            .unwrap()
            .extract_if(|_, cached| {
                let age = now.saturating_sub(cached.last_used.load(Ordering::Relaxed));
                age > MAX_UNUSED_AGE && Arc::strong_count(cached) == 1
            })
            .collect();
        // Drop after so we hold the lock for as little time as possible
        drop(unused);
    }
}
