use std::ops::Range;

use fmc::{
    blocks::BlockId,
    noise::{Frequency, Noise},
    prelude::*,
    random::Rng,
    world::chunk::{Chunk, ChunkPosition},
};

use crate::world::{blocks::Blocks, terrain_generation::CHUNK_HEIGHT};

// The grid's cell size, at most one chamber will be placed per cell
const CELL_SIZE: IVec3 = IVec3::new(128, 64, 128);
// This must fit inside a cell
// 2 * MAX_RADIUS / sqrt(1 - OUTLINE_STRENGTH) <= CELL_SIZE.x/z
// ~about a quarter
const MAX_RADIUS: f32 = 31.0;
const MIN_RADIUS: f32 = 13.0;
// Chance of a chamber per cell
const CHANCE: f32 = 0.3;
// Chance of a chamber having water
const WATER_CHANCE: f32 = 0.3;
// Average floor depth below the center
const DEPTH: f32 = 7.0;
// Roughness of the walls, 0..1
const OUTLINE_STRENGTH: f32 = 0.7;
// Max height variation in blocks
const CEILING_ROUGHNESS: f32 = 4.0;
const FLOOR_ROUGHNESS: f32 = 6.0;

pub struct ChamberGenerator {
    seed: u64,
    outline: Noise,
    roughness: Noise,
    formations: Noise,
    air: BlockId,
    stone: BlockId,
    water: BlockId,
}

impl ChamberGenerator {
    pub fn new(rng: &mut Rng, blocks: &Blocks) -> Self {
        let mut perlin = |frequency: f32| {
            let frequency = Frequency {
                x: frequency,
                y: 0.0,
                z: frequency,
            };
            Noise::perlin(frequency, rng.next_u32())
        };

        Self {
            outline: perlin(0.045).fbm(3, 0.5, 2.0),
            roughness: perlin(0.11).fbm(2, 0.5, 2.0),
            formations: perlin(0.17),
            seed: rng.next_usize() as u64,
            air: blocks.get_id("air"),
            stone: blocks.get_id("stone"),
            water: blocks.get_id("ocean_bottom"),
        }
    }

    pub fn generate(&self, chunk_position: ChunkPosition) -> Chambers {
        let mut chambers = Chambers {
            columns: vec![None; Chunk::SIZE * Chunk::SIZE],
            pool: 0.0..0.0,
            air: self.air,
            stone: self.stone,
            water: self.water,
        };

        let cell = chunk_position.div_euclid(CELL_SIZE);
        let mut seed = self.seed;
        for value in cell.to_array() {
            seed = Rng::new(seed ^ value as u32 as u64).next_usize() as u64;
        }
        let mut rng = Rng::new(seed);

        if cell.y >= 0 || rng.next_f32() > CHANCE {
            return chambers;
        }

        let radius = MIN_RADIUS + (MAX_RADIUS - MIN_RADIUS) * rng.next_f32();
        let height = radius * 0.7;

        let max_reach = radius / (1.0 - OUTLINE_STRENGTH).sqrt();
        let max_height = height + CEILING_ROUGHNESS;
        let max_depth = DEPTH + FLOOR_ROUGHNESS;

        let min = Vec3::new(max_reach, max_depth, max_reach);
        let max = CELL_SIZE.as_vec3() - Vec3::new(max_reach, max_height, max_reach);
        let random = Vec3::new(rng.next_f32(), rng.next_f32(), rng.next_f32());
        let center = (cell * CELL_SIZE).as_vec3() + min + (max - min) * random;

        if rng.next_f32() < WATER_CHANCE {
            let deepest_floor = center.y - max_depth;
            let average_floor = center.y - DEPTH;
            chambers.pool = deepest_floor - 1.0..average_floor;
        }

        let position = chunk_position.as_vec3();
        let sample = |noise: &Noise| {
            let (samples, _, _) =
                noise.generate_2d(position.x, position.z, Chunk::SIZE, Chunk::SIZE);
            samples
        };
        let outline = sample(&self.outline);
        let roughness = sample(&self.roughness);
        let formations = sample(&self.formations);

        for x in 0..Chunk::SIZE {
            for z in 0..Chunk::SIZE {
                let index = x * Chunk::SIZE + z;

                let offset = Vec2::new(
                    position.x + x as f32 - center.x,
                    position.z + z as f32 - center.z,
                ) / radius;
                let distance_squared =
                    offset.length_squared() * (1.0 + OUTLINE_STRENGTH * outline[index]);
                if distance_squared >= 1.0 {
                    continue;
                }

                let dome = (height + CEILING_ROUGHNESS * roughness[index])
                    * (1.0 - distance_squared).sqrt();
                let bowl = (DEPTH + FLOOR_ROUGHNESS * roughness[index]) * (1.0 - distance_squared);
                let formation = (2.0 * (formations[index] - 0.15)).max(0.0).powi(2) * (dome + bowl);

                let floor = center.y - bowl + 0.7 * formation;
                let ceiling = center.y + dome - formation;
                chambers.columns[index] = Some(floor..ceiling);
            }
        }

        chambers
    }
}

pub struct Chambers {
    // floor..ceiling as a range, None when it's outside the chamber
    columns: Vec<Option<Range<f32>>>,
    // bottom..surface
    pool: Range<f32>,
    air: BlockId,
    stone: BlockId,
    water: BlockId,
}

impl Chambers {
    pub fn get_block(
        &self,
        block_index: usize,
        block_height: i32,
        density: f32,
    ) -> Option<BlockId> {
        if density <= 0.1 {
            return None;
        }

        let column = self.columns[block_index / CHUNK_HEIGHT].as_ref()?;
        let height = block_height as f32;
        let is_open = column.contains(&height);
        let is_pool = self.pool.contains(&height);

        match (is_open, is_pool) {
            (true, true) => Some(self.water),
            (true, false) => Some(self.air),
            (false, true) => Some(self.stone),
            (false, false) => None,
        }
    }
}
