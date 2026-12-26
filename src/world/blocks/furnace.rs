use fmc::{
    blocks::{BlockData, BlockPosition, BlockSpawnFunctions},
    ecs::system::EntityCommands,
    items::ItemStack,
    networking::Server,
    plugins::PluginMessage,
    prelude::*,
    protocol::plugins::PluginPacket,
    world::{BlockUpdate, WorldMap},
};
use serde::{Deserialize, Serialize};

use super::Blocks;
use crate::{
    interfaces::{
        Allowed, Interface, InterfaceCursor, InterfaceItemInteraction, InterfaceViewers,
        InterfaceVisibility, ItemInterface,
    },
    items::{
        Items,
        crafting::{CraftingGrid, Recipes},
    },
    players::{HandInteractions, Inventory, InventorySlot},
};

pub struct FurnacePlugin;
impl Plugin for FurnacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugin_message::<FurnaceUpdate>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (
                    handle_block_hits,
                    furnace,
                    handle_furnace_updates,
                    save_furnaces,
                ),
            );
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum FurnaceSlot {
    Crucible,
    Fuel,
    Output,
    Inventory(InventorySlot),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum FurnaceUpdate {
    Action(InterfaceItemInteraction<FurnaceSlot>),
    ItemStacks(Vec<(FurnaceSlot, ItemStack)>),
    Stages { heat: u8, progress: u8 },
}

impl PluginPacket for FurnaceUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("furnace");
}

#[derive(Component, Serialize, Deserialize)]
struct Furnace {
    crucible: CraftingGrid,
    fuel: ItemStack,
    output: ItemStack,
    progress: Option<f32>,
    heat: f32,
    heat_max: f32,
    on: bool,
}

impl Furnace {
    fn new() -> Self {
        Self {
            crucible: CraftingGrid::with_size(1),
            fuel: ItemStack::default(),
            output: ItemStack::default(),
            progress: None,
            heat: 0.0,
            heat_max: 0.0,
            on: false,
        }
    }

    fn is_smelting(&self) -> bool {
        self.progress.is_some() && self.heat != 0.0
    }

    fn cold_start(&mut self, items: &Items, recipes: &Recipes) -> bool {
        let craftable = recipes.get("smelting").get_craftable(&self.crucible);
        let can_smelt = craftable.item().is_some_and(|item| {
            self.output.is_empty()
                || (self.output.item() == Some(item)
                    && self.output.remaining_capacity() >= craftable.per_craft())
        });

        if can_smelt {
            self.progress.get_or_insert(0.0);
        } else {
            self.progress = None;
            return false;
        }

        if self.heat == 0.0 {
            if let Some(item) = self.fuel.item() {
                let config = items.get_config(&item.id);
                if let Some(fuel) = config.fuel {
                    self.fuel.pop();
                    self.heat = fuel;
                    self.heat_max = fuel;
                    return true;
                }
            }
        }

        return false;
    }

    fn heat_stage(&self) -> u8 {
        (self.heat / self.heat_max * HEAT_STAGES).ceil() as u8
    }

    fn progress_stage(&self) -> u8 {
        let Some(progress) = self.progress else {
            return 0;
        };

        (progress / SMELT_TIME * PROGRESS_STAGES).floor() as u8
    }

    fn stages(&self) -> FurnaceUpdate {
        FurnaceUpdate::Stages {
            heat: self.heat_stage(),
            progress: self.progress_stage(),
        }
    }

    fn item_stacks(&self) -> FurnaceUpdate {
        FurnaceUpdate::ItemStacks(vec![
            (FurnaceSlot::Crucible, self.crucible[0].clone()),
            (FurnaceSlot::Fuel, self.fuel.clone()),
            (FurnaceSlot::Output, self.output.clone()),
        ])
    }
}

struct FurnaceInterface<'w> {
    furnace: Mut<'w, Furnace>,
    inventory: Mut<'w, Inventory>,
}

impl ItemInterface for FurnaceInterface<'_> {
    type Slot = FurnaceSlot;

    fn slot(&mut self, slot: FurnaceSlot) -> Option<(&mut ItemStack, Allowed)> {
        match slot {
            FurnaceSlot::Crucible => Some((&mut self.furnace.crucible[0], Allowed::Everything)),
            FurnaceSlot::Fuel => Some((&mut self.furnace.fuel, Allowed::Tag("fuel"))),
            FurnaceSlot::Output => Some((&mut self.furnace.output, Allowed::Nothing)),
            FurnaceSlot::Inventory(slot) => self.inventory.slot(slot),
        }
    }
}

fn setup(blocks: Res<Blocks>, mut spawn_functions: ResMut<BlockSpawnFunctions>) {
    spawn_functions.set(blocks.get_id("furnace"), spawn_function);
    spawn_functions.set(blocks.get_id("furnace_on"), spawn_function);
}

fn spawn_function(commands: &mut EntityCommands, block_data: Option<&BlockData>) {
    if let Some(block_data) = block_data {
        let furnace: Furnace = bincode::deserialize(&*block_data).unwrap();
        commands.insert(furnace);
    } else {
        commands.insert(Furnace::new());
    }

    commands.insert((HandInteractions::default(), Interface::new("furnace")));
}

const HEAT_STAGES: f32 = 12.0;
const PROGRESS_STAGES: f32 = 16.0;
const SMELT_TIME: f32 = 10.0;

fn furnace(
    net: Res<Server>,
    blocks: Res<Blocks>,
    world_map: Res<WorldMap>,
    time: Res<Time>,
    recipes: Res<Recipes>,
    items: Res<Items>,
    viewers: InterfaceViewers,
    mut furnaces_query: Query<(Entity, &BlockPosition, &mut Furnace)>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for (furnace_entity, block_position, mut furnace) in furnaces_query.iter_mut() {
        if furnace.heat == 0.0 && !furnace.on {
            continue;
        }

        let prev_heat = furnace.heat_stage();
        furnace.heat = (furnace.heat - time.delta_secs()).max(0.0);

        // If the furnace wasn't cold, but is now, try to fuel it
        if furnace.heat == 0.0 && prev_heat != 0 {
            furnace.cold_start(&items, &recipes);
        }

        if prev_heat != furnace.heat_stage() {
            net.send_many(viewers.get(furnace_entity), furnace.stages().to_message());
        }

        if furnace.heat != 0.0 && !furnace.on {
            block_update_writer.write(BlockUpdate::Swap {
                position: *block_position,
                block_id: blocks.get_id("furnace_on"),
                block_state: world_map.get_block_state(*block_position),
            });

            furnace.on = true;
        } else if furnace.heat == 0.0 && furnace.on {
            block_update_writer.write(BlockUpdate::Swap {
                position: *block_position,
                block_id: blocks.get_id("furnace"),
                block_state: world_map.get_block_state(*block_position),
            });

            furnace.on = false;
        }

        if furnace.is_smelting() {
            let prev_progress = furnace.progress_stage();
            let progress = furnace.progress.unwrap();
            furnace.progress = Some(progress + time.delta_secs());

            if prev_progress != furnace.progress_stage() {
                net.send_many(viewers.get(furnace_entity), furnace.stages().to_message());
            }

            if progress >= SMELT_TIME {
                let smelting = recipes.get("smelting");
                if let Some(mut output) = smelting.craft(&mut furnace.crucible, 1) {
                    output.put(&mut furnace.output, u32::MAX);
                }

                furnace.progress = None;

                furnace.cold_start(&items, &recipes);

                net.send_many(
                    viewers.get(furnace_entity),
                    furnace.item_stacks().to_message(),
                );
                net.send_many(viewers.get(furnace_entity), furnace.stages().to_message());
            }
        }
    }
}

fn handle_furnace_updates(
    net: Res<Server>,
    viewers: InterfaceViewers,
    items: Res<Items>,
    recipes: Res<Recipes>,
    mut messages: MessageReader<PluginMessage<FurnaceUpdate>>,
    mut player_query: Query<(&mut InterfaceCursor, &mut Inventory)>,
    mut furnace_query: Query<&mut Furnace>,
) {
    for message in messages.read() {
        let FurnaceUpdate::Action(action) = message.message else {
            net.disconnect(message.player_entity);
            continue;
        };

        let Some(furnace_entity) = viewers.get_player_target(message.player_entity, "furnace")
        else {
            continue;
        };

        let Ok(furnace) = furnace_query.get_mut(furnace_entity) else {
            continue;
        };

        let Ok((mut cursor, inventory)) = player_query.get_mut(message.player_entity) else {
            continue;
        };

        let mut interface = FurnaceInterface { furnace, inventory };
        interface.apply(action, &mut cursor);
        interface.furnace.cold_start(&items, &recipes);

        net.send_many(
            viewers.get(furnace_entity),
            interface.furnace.item_stacks().to_message(),
        );
        net.send_many(
            viewers.get(furnace_entity),
            interface.furnace.stages().to_message(),
        );
    }
}

fn handle_block_hits(
    net: Res<Server>,
    mut viewers: InterfaceViewers,
    mut block_hits: Query<(Entity, &Furnace, &mut HandInteractions), Changed<HandInteractions>>,
) {
    for (furnace_entity, furnace, mut block_hits) in block_hits.iter_mut() {
        for player_entity in block_hits.read() {
            viewers.register(player_entity, furnace_entity);

            net.send_one(player_entity, furnace.item_stacks().to_message());
            net.send_one(player_entity, furnace.stages().to_message());
            net.send_one(
                player_entity,
                InterfaceVisibility::Open("furnace".to_owned()).to_message(),
            );
        }
    }
}

fn save_furnaces(
    furnaces: Query<(&BlockPosition, Ref<Furnace>), Changed<Furnace>>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for (block_position, furnace) in furnaces.iter() {
        if furnace.is_added() {
            continue;
        }
        block_update_writer.write(BlockUpdate::Data {
            position: *block_position,
            block_data: Some(bincode::serialize(&*furnace).map(BlockData).unwrap()),
        });
    }
}
