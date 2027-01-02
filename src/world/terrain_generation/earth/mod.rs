use fmc::{
    blocks::BlockId,
    noise::{Frequency, Noise},
    // noise::Noise,
    prelude::*,
    random::Rng,
    world::{
        Surface,
        chunk::{Chunk, ChunkPosition},
    },
};

use std::sync::Arc;

use super::{ChunkGenerator, PartialChunk, Stage, features::FeaturePriority};
use crate::world::blocks::Blocks;
use caves::CaveGenerator;

mod biomes;
mod caves;

pub struct Earth {
    biomes: biomes::Biomes,
    continents: Noise,
    terrain_height: Noise,
    terrain_shape: Noise,
    caves: CaveGenerator,
    gravel: Noise,
    seed: u64,
    air: BlockId,
    grass: BlockId,
}

// We generate a few blocks above the chunk because we need the information for placing surface
// blocks.
const CHUNK_HEIGHT: usize = Chunk::SIZE + TERRAIN_HEIGHT_FACTOR;
const CONTINTENT_MAX: f32 = 8.0;
const CONTINTENT_MIN: f32 = -8.0;
// How many blocks there are per interpolation segment
const TERRAIN_WIDTH_FACTOR: usize = 4;
const TERRAIN_HEIGHT_FACTOR: usize = 8;
// +1 because you need an extra point to generate a segment. i.e the segment 0..1 needs two points,
// 0..1..3 is two segments etc
const TERRAIN_WIDTH: usize = Chunk::SIZE / TERRAIN_WIDTH_FACTOR + 1;
const TERRAIN_HEIGHT: usize = CHUNK_HEIGHT / TERRAIN_HEIGHT_FACTOR + 1;

impl Earth {
    pub fn new(seed: u64, blocks: &Blocks) -> Self {
        let mut rng = Rng::new(seed);

        let freq = 1.0 / 2f32.powi(9) * 3.0;
        // let freq = 0.00305;
        let continents = Noise::perlin(
            Frequency {
                x: freq,
                y: 0.0,
                z: freq,
            },
            rng.next_u32(),
        )
        .fbm(10, 0.5, 2.0);
        let continents = continents
            .clone()
            .max(continents.mul(Noise::constant(-0.3)))
            // Only interested in the high and low values, in-between should quickly transition.
            .mul(Noise::constant(110.0))
            // sea
            .add(Noise::constant(-8.0))
            .clamp(CONTINTENT_MIN, CONTINTENT_MAX);

        //let freq = 1.0 / 2.0f32.powi(5);
        let freq = 0.002189;
        let terrain_height = Noise::perlin(freq, rng.next_u32())
            .fbm(3, 0.5, 2.0)
            .mul(Noise::constant(1.2))
            .add(Noise::constant(0.4));

        let freq = 0.021;
        let freq = Frequency {
            x: freq,
            y: freq,
            z: freq,
        };
        let high = Noise::stepped_perlin(freq, rng.next_u32()).fbm(8, 0.5, 2.0);
        let low = Noise::stepped_perlin(freq, rng.next_u32()).fbm(8, 0.5, 2.0);

        // NOTE: Because of interpolation the noise is stretched. 4x horizontally and 8x
        // vertically.
        //
        // High and low are switched between to create sudden changes in terrain elevation.
        //let freq = 0.03379;
        // let freq = 1.0 / 2.0f32.powi(4);
        let terrain_shape = Noise::stepped_perlin(
            Frequency {
                x: 0.067,
                y: 0.0335,
                z: 0.067,
            },
            rng.next_u32(),
        )
        .fbm(8, 0.5, 2.0)
        .range(-0.04, 0.04, low, high);

        let caves = CaveGenerator::new(&mut rng, blocks);

        let gravel = Noise::perlin(
            Frequency {
                x: 0.03,
                y: 0.0,
                z: 0.03,
            },
            rng.next_u32(),
        )
        .fbm(3, 0.5, 2.0);

        Self {
            biomes: biomes::Biomes::load(blocks),
            continents,
            terrain_height,
            terrain_shape,
            caves,
            gravel,
            seed,
            air: blocks.get_id("air"),
            grass: blocks.get_id("grass"),
        }
    }

    pub(super) fn new_chunk(&self, position: ChunkPosition) -> PartialChunk {
        PartialChunk::new(position, self.air)
    }

    pub(super) fn run_stage(
        &self,
        stage: Stage,
        chunk: &mut PartialChunk,
        chunk_generator: &ChunkGenerator,
    ) {
        match stage {
            Stage::Terrain => self.generate_terrain(chunk),
            Stage::GenerateFeatures => self.generate_features(chunk),
            Stage::PlaceFeatures => chunk_generator.place_features(chunk),
        }
    }

    fn generate_terrain(&self, chunk: &mut PartialChunk) {
        let chunk_position = chunk.position;

        const MAX_HEIGHT: i32 = 120;
        if MAX_HEIGHT < chunk_position.y {
            // Don't waste time generating if it is guaranteed to be air.
            return;
        }

        let chunk_x = chunk_position.x / TERRAIN_WIDTH_FACTOR as i32;
        let chunk_y = chunk_position.y / TERRAIN_HEIGHT_FACTOR as i32;
        let chunk_z = chunk_position.z / TERRAIN_WIDTH_FACTOR as i32;
        let mut terrain = self.terrain_shape.generate_3d(
            chunk_x,
            chunk_y,
            chunk_z,
            TERRAIN_WIDTH,
            TERRAIN_HEIGHT,
            TERRAIN_WIDTH,
        );

        let continent_height =
            self.continents
                .generate_2d(chunk_x, chunk_z, TERRAIN_WIDTH, TERRAIN_WIDTH);

        let terrain_height =
            self.terrain_height
                .generate_2d(chunk_x, chunk_z, TERRAIN_WIDTH, TERRAIN_WIDTH);

        for x in 0..TERRAIN_WIDTH {
            for z in 0..TERRAIN_WIDTH {
                let continent_height = continent_height[[x, z]];
                let inland = ((continent_height - 3.0) / 2.0).clamp(0.0, 1.0);
                let terrain_height = (terrain_height[[x, z]] * inland + 0.5).clamp(0.5, 1.3);
                for y in 0..TERRAIN_HEIGHT {
                    // Amount the density should be decreased by per block above the base height.
                    const DECREMENT: f32 = 0.0113;
                    let mut compression = ((chunk_position.y + (y * TERRAIN_HEIGHT_FACTOR) as i32)
                        as f32
                        - continent_height)
                        * DECREMENT
                        / terrain_height;
                    if compression < 0.0 {
                        // Below surface, extra compression
                        compression *= 4.0;
                    }

                    // Decrease density if above base height, increase if below
                    terrain[[x, y, z]] -= compression;
                }
            }
        }

        let terrain_shape = interpolate(&terrain.values);
        let continent_height = interpolate_continent_height(&continent_height.values);

        let caves = self.caves.generate(chunk_position);

        let gravel_noise =
            self.gravel
                .generate_2d(chunk_position.x, chunk_position.z, Chunk::SIZE, Chunk::SIZE);

        let mut blocks = vec![self.air; Chunk::SIZE.pow(3)];

        let biome = self.biomes.get_biome();

        for x in 0..Chunk::SIZE {
            for z in 0..Chunk::SIZE {
                // Underground until we see air
                let mut surface = usize::MAX;
                let mut layer = 0;
                let mut above = biome.air;

                let continent_height = continent_height[x * Chunk::SIZE + z];

                for y in (0..CHUNK_HEIGHT).rev() {
                    let block_height = chunk_position.y + y as i32;

                    let block_index = x * (Chunk::SIZE * CHUNK_HEIGHT) + z * CHUNK_HEIGHT + y;
                    let density = terrain_shape[block_index];

                    let block = if density <= 0.0 {
                        surface = y;
                        layer = 0;
                        if block_height == 0 {
                            biome.surface_liquid
                        } else if block_height < 0 {
                            biome.sub_surface_liquid
                        } else {
                            biome.air
                        }
                    } else if let Some(cave_block) =
                        caves.get_block(block_index, block_height, density)
                    {
                        if layer > 0 {
                            layer += 1;
                        }
                        cave_block
                    } else {
                        let is_beach = block_height < 2
                            && block_height > CONTINTENT_MIN as i32 - 3
                            && continent_height <= 2.0;

                        let block = if layer > 3 || surface - y > 8 {
                            biome.bottom_layer_block
                        } else if is_beach {
                            if gravel_noise[[x, z]] < -0.3 {
                                biome.gravel
                            } else {
                                biome.sand
                            }
                        } else if layer == 0 && above == biome.air {
                            biome.top_layer_block
                        } else if layer < 3 {
                            biome.mid_layer_block
                        } else {
                            biome.bottom_layer_block
                        };
                        layer += 1;
                        block
                    };

                    above = block;
                    if y < Chunk::SIZE {
                        blocks[x * Chunk::SIZE.pow(2) + z * Chunk::SIZE + y] = block;
                    }
                }
            }
        }

        // TODO: Might make sense to test against water too.
        //
        // Test for air chunk uniformity early so we can break and elide the other generation
        // functions. This makes it so all other chunks that are uniform with another type of
        // block get stored as full size chunks. They are assumed to be very rare.
        if blocks.iter().any(|block| *block != self.air) {
            chunk.blocks = Arc::new(blocks);
        }
    }

    fn generate_features(&self, chunk: &mut PartialChunk) {
        if chunk.is_uniform() {
            return;
        }

        let surface_blocks = [self.grass];
        let surface = Surface::new(&chunk.clone().into(), &surface_blocks, self.air);

        let mut seed = self.seed;
        for value in chunk.position.to_array() {
            seed = Rng::new(seed ^ value as u32 as u64).next_usize() as u64;
        }
        let mut rng = Rng::new(seed);

        let mut features = Vec::new();
        let blueprints = &self.biomes.get_biome().blueprints;
        for (blueprint_index, blueprint) in blueprints.iter().enumerate() {
            let first = features.len();
            blueprint.construct(chunk.position.into(), &surface, &mut rng, &mut features);

            for (generation_index, feature) in features.iter_mut().enumerate().skip(first) {
                feature.priority = FeaturePriority {
                    importance: blueprints.len() - blueprint_index,
                    position: chunk.position,
                    generation_index,
                };
            }
        }

        chunk.features = Arc::new(features);
    }
}

// XXX: These interpolate functions are specific instead of generic 'interpolate_3d<HEIGHT, WIDTH,
// DEPTH>' etc because the compiler won't autovec them.
fn interpolate_continent_height(noise: &Vec<f32>) -> Vec<f32> {
    const WIDTH: usize = Chunk::SIZE / TERRAIN_WIDTH_FACTOR;
    const HEIGHT: usize = WIDTH;

    fn index(x: usize, z: usize) -> usize {
        return x * (HEIGHT + 1) + z;
    }

    let mut result = vec![0.0; Chunk::SIZE * Chunk::SIZE];

    for x_noise in 0..WIDTH {
        for z_noise in 0..HEIGHT {
            let back_left = noise[index(x_noise + 0, z_noise + 0)];
            let front_left = noise[index(x_noise + 0, z_noise + 1)];
            let back_right = noise[index(x_noise + 1, z_noise + 0)];
            let front_right = noise[index(x_noise + 1, z_noise + 1)];

            let back_increment = (back_right - back_left) * 0.25;
            let front_increment = (front_right - front_left) * 0.25;

            let mut back = back_left;
            let mut front = front_left;

            for x_index in 0..TERRAIN_WIDTH_FACTOR {
                let x = x_noise * TERRAIN_WIDTH_FACTOR + x_index;

                let middle_increment = (front - back) * 0.25;
                let mut density = back;

                for z_index in 0..TERRAIN_WIDTH_FACTOR {
                    let z = z_noise * WIDTH + z_index;
                    result[x * Chunk::SIZE + z] = density;
                    density += middle_increment;
                }

                back += back_increment;
                front += front_increment;
            }
        }
    }

    return result;
}

// We interpolate from a 4x3x4 to 16x24x16. 24 because we need some of the blocks above the
// chunk to know if we need to place surface blocks. Note how it affects the noise
// frequency. It is effectively 4x(8x vertically) since we sample closer together.
//
// NOTE: This is useful beyond the performance increase.
// 1. 3d noise tends to create small floaters that don't look good.
// 2. Even with complex noise compositions it's very easy to perceive regularity in it.
//    This breaks it up, while providing better continuity.
fn interpolate(noise: &Vec<f32>) -> Vec<f32> {
    const WIDTH: usize = Chunk::SIZE / TERRAIN_WIDTH_FACTOR;
    const HEIGHT: usize = CHUNK_HEIGHT / TERRAIN_HEIGHT_FACTOR;
    const DEPTH: usize = WIDTH;
    const WIDTH_INCREMENT: f32 = 1.0 / TERRAIN_WIDTH_FACTOR as f32;
    const HEIGHT_INCREMENT: f32 = 1.0 / TERRAIN_HEIGHT_FACTOR as f32;

    fn index(x: usize, y: usize, z: usize) -> usize {
        return x * (DEPTH + 1) * (HEIGHT + 1) + z * (HEIGHT + 1) + y;
    }

    let mut result = vec![0.0; Chunk::SIZE * CHUNK_HEIGHT * Chunk::SIZE];

    for x_noise in 0..WIDTH {
        for z_noise in 0..DEPTH {
            for y_noise in 0..HEIGHT {
                let mut back_left = noise[index(x_noise + 0, y_noise + 0, z_noise + 0)];
                let mut front_left = noise[index(x_noise + 0, y_noise + 0, z_noise + 1)];
                let mut back_right = noise[index(x_noise + 1, y_noise + 0, z_noise + 0)];
                let mut front_right = noise[index(x_noise + 1, y_noise + 0, z_noise + 1)];
                let back_left_increment = (noise[index(x_noise + 0, y_noise + 1, z_noise + 0)]
                    - back_left)
                    * HEIGHT_INCREMENT;
                let front_left_increment = (noise[index(x_noise + 0, y_noise + 1, z_noise + 1)]
                    - front_left)
                    * HEIGHT_INCREMENT;
                let back_right_increment = (noise[index(x_noise + 1, y_noise + 1, z_noise + 0)]
                    - back_right)
                    * HEIGHT_INCREMENT;
                let front_right_increment = (noise[index(x_noise + 1, y_noise + 1, z_noise + 1)]
                    - front_right)
                    * HEIGHT_INCREMENT;

                for y_index in 0..TERRAIN_HEIGHT_FACTOR {
                    let y = y_noise * TERRAIN_HEIGHT_FACTOR + y_index;

                    let back_increment = (back_right - back_left) * WIDTH_INCREMENT;
                    let front_increment = (front_right - front_left) * WIDTH_INCREMENT;

                    let mut back = back_left;
                    let mut front = front_left;

                    for x_index in 0..TERRAIN_WIDTH_FACTOR {
                        let x = x_noise * WIDTH + x_index;

                        let bottom_increment = (front - back) * 0.25;
                        let mut density = back;

                        for z_index in 0..TERRAIN_WIDTH_FACTOR {
                            let z = z_noise * WIDTH + z_index;
                            result[x * Chunk::SIZE * CHUNK_HEIGHT + z * CHUNK_HEIGHT + y] = density;
                            density += bottom_increment;
                        }

                        back += back_increment;
                        front += front_increment;
                    }

                    back_left += back_left_increment;
                    front_left += front_left_increment;
                    back_right += back_right_increment;
                    front_right += front_right_increment;
                }
            }
        }
    }

    return result;
}
