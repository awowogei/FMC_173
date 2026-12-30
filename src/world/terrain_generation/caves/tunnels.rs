use fmc::{
    blocks::BlockId,
    noise::{Frequency, Noise},
    prelude::*,
    random::Rng,
    world::chunk::{Chunk, ChunkPosition},
};

use crate::world::{blocks::Blocks, terrain_generation::CHUNK_HEIGHT};

const CAVES_WIDTH_FACTOR: usize = 4;
const CAVES_HEIGHT_FACTOR: usize = 4;
const CAVES_WIDTH: usize = Chunk::SIZE / CAVES_WIDTH_FACTOR + 1;
const CAVES_HEIGHT: usize = CHUNK_HEIGHT / CAVES_HEIGHT_FACTOR + 1;

pub struct TunnelGenerator {
    first: [Noise; 2],
    second: [Noise; 2],
    radius: Noise,
    air: BlockId,
}

// I've veered a little from this, but this is the original idea: https://www.shadertoy.com/view/stccDB
// You layer two noise "shells" over each other, the overlap is the tunnel.
// This is absolutely horrible as actual caves, but through some clever math we can transform it
// into uniform, snaking tunnels.
impl TunnelGenerator {
    pub fn new(rng: &mut Rng, blocks: &Blocks) -> Self {
        let freq = Frequency {
            x: 0.06,
            y: 0.1,
            z: 0.06,
        };

        // Since an overlap between two noises naturally loops around the shell, very few tunnel
        // sections will naturally intersect (if any? idk). To create an actual network we double it
        // again, and use two tunnel networks from two sets of noises.
        let first = [
            Noise::perlin(freq, rng.next_u32()),
            Noise::perlin(freq, rng.next_u32()),
        ];
        let second = [
            Noise::perlin(freq, rng.next_u32()),
            Noise::perlin(freq, rng.next_u32()),
        ];

        let radius = Noise::perlin(0.4, rng.next_u32())
            // wall roughness
            .mul(Noise::constant(7.0))
            // How wide
            .add(Noise::constant(3.0))
            // Minimum width
            .max(Noise::constant(1.5));

        Self {
            first,
            second,
            radius,
            air: blocks.get_id("air"),
        }
    }

    pub fn generate(&self, chunk_position: ChunkPosition) -> Tunnels {
        let chunk_x = (chunk_position.x / (CAVES_WIDTH_FACTOR as i32)) as f32;
        let chunk_y = (chunk_position.y / (CAVES_HEIGHT_FACTOR as i32)) as f32;
        let chunk_z = (chunk_position.z / (CAVES_WIDTH_FACTOR as i32)) as f32;

        let mut distance_squared = self.distance_squared(&self.first, chunk_position);
        let second = self.distance_squared(&self.second, chunk_position);
        for (first, second) in distance_squared.iter_mut().zip(second) {
            *first = first.min(second);
        }

        let (radius, _, _) = self.radius.generate_3d(
            chunk_x,
            chunk_y,
            chunk_z,
            CAVES_WIDTH,
            CAVES_HEIGHT,
            CAVES_WIDTH,
        );
        let radius = interpolate_caves(&radius);

        Tunnels {
            distance_squared,
            radius,
            air: self.air,
        }
    }

    // Returns the squared distance from each block in the chunk to the closest overlap between the
    // two noise shells.
    fn distance_squared(&self, paths: &[Noise; 2], chunk_position: ChunkPosition) -> Vec<f32> {
        let chunk_x = (chunk_position.x / (CAVES_WIDTH_FACTOR as i32)) as f32;
        let chunk_y = (chunk_position.y / (CAVES_HEIGHT_FACTOR as i32)) as f32;
        let chunk_z = (chunk_position.z / (CAVES_WIDTH_FACTOR as i32)) as f32;

        // The derivatives need the neighbours of every point, so sample one extra on each side.
        const WIDTH: usize = CAVES_WIDTH + 2;
        const HEIGHT: usize = CAVES_HEIGHT + 2;
        const X_STEP: usize = WIDTH * HEIGHT;
        const Z_STEP: usize = HEIGHT;

        let sample = |noise: &Noise| {
            let (samples, _, _) = noise.generate_3d(
                chunk_x - 1.0,
                chunk_y - 1.0,
                chunk_z - 1.0,
                WIDTH,
                HEIGHT,
                WIDTH,
            );
            samples
        };
        let a = sample(&paths[0]);
        let b = sample(&paths[1]);

        // Finitie difference derivative for the gradient
        let derivative = |samples: &Vec<f32>, index: usize| {
            Vec3::new(
                (samples[index + X_STEP] - samples[index - X_STEP])
                    / (2 * CAVES_WIDTH_FACTOR) as f32,
                (samples[index + 1] - samples[index - 1]) / (2 * CAVES_HEIGHT_FACTOR) as f32,
                (samples[index + Z_STEP] - samples[index - Z_STEP])
                    / (2 * CAVES_WIDTH_FACTOR) as f32,
            )
        };

        let mut distance_a = vec![0.0; CAVES_WIDTH * CAVES_HEIGHT * CAVES_WIDTH];
        let mut distance_b = vec![0.0; CAVES_WIDTH * CAVES_HEIGHT * CAVES_WIDTH];
        for x in 0..CAVES_WIDTH {
            for z in 0..CAVES_WIDTH {
                for y in 0..CAVES_HEIGHT {
                    let index = x * CAVES_WIDTH * CAVES_HEIGHT + z * CAVES_HEIGHT + y;
                    let sample_index = (x + 1) * X_STEP + (z + 1) * Z_STEP + y + 1;

                    let derivative_a = derivative(&a, sample_index);
                    let derivative_b = derivative(&b, sample_index);

                    // When the shells cross at a shallow angle, the distances to them measure
                    // almost the same direction which in turn stretches the tunnel. Remove the part of b
                    // that changes together with a, so the distances are always at a right angle.
                    let shared =
                        derivative_a.dot(derivative_b) / derivative_a.length_squared().max(1e-12);
                    let value_b = b[sample_index] - shared * a[sample_index];
                    let derivative_b = derivative_b - shared * derivative_a;

                    // Dividing the value by its derivative gives the distance to zero in
                    // blocks. e.g. a value of 0.03 that changes by 0.01 per block is 3 blocks away.
                    distance_a[index] = a[sample_index] / derivative_a.length().max(1e-6);
                    distance_b[index] = value_b / derivative_b.length().max(1e-6);
                }
            }
        }

        // The distances are at a right angle, so the distance to overlap is just a^2 * b^2 = c^2.
        let mut distance_squared = interpolate_caves(&distance_a);
        let distance_b = interpolate_caves(&distance_b);
        for (a, b) in distance_squared.iter_mut().zip(distance_b) {
            *a = *a * *a + b * b;
        }
        distance_squared
    }
}

pub struct Tunnels {
    distance_squared: Vec<f32>,
    radius: Vec<f32>,
    air: BlockId,
}

impl Tunnels {
    pub fn get_block(
        &self,
        block_index: usize,
        block_height: i32,
        density: f32,
    ) -> Option<BlockId> {
        // Tunnels shrink to nothing between 40 and 60 blocks above sea level. At or below sea level
        // they also need some stone around them, so that they don't open into water.
        let radius =
            self.radius[block_index] * ((60.0 - block_height as f32) / 20.0).clamp(0.0, 1.0);

        let is_tunnel = self.distance_squared[block_index] < radius * radius
            && (block_height > 0 || density > 0.1);
        is_tunnel.then_some(self.air)
    }
}

fn interpolate_caves(noise: &Vec<f32>) -> Vec<f32> {
    const WIDTH: usize = Chunk::SIZE / CAVES_WIDTH_FACTOR;
    const HEIGHT: usize = CHUNK_HEIGHT / CAVES_HEIGHT_FACTOR;
    const DEPTH: usize = WIDTH;
    const WIDTH_INCREMENT: f32 = 1.0 / CAVES_WIDTH_FACTOR as f32;
    const HEIGHT_INCREMENT: f32 = 1.0 / CAVES_HEIGHT_FACTOR as f32;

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

                for y_index in 0..CAVES_HEIGHT_FACTOR {
                    let y = y_noise * CAVES_HEIGHT_FACTOR + y_index;

                    let back_increment = (back_right - back_left) * WIDTH_INCREMENT;
                    let front_increment = (front_right - front_left) * WIDTH_INCREMENT;

                    let mut back = back_left;
                    let mut front = front_left;

                    for x_index in 0..CAVES_WIDTH_FACTOR {
                        let x = x_noise * WIDTH + x_index;

                        let bottom_increment = (front - back) * 0.25;
                        let mut density = back;

                        for z_index in 0..CAVES_WIDTH_FACTOR {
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
