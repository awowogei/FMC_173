use fmc::{
    blocks::{BlockData, BlockPosition, BlockSpawnFunctions},
    ecs::system::EntityCommands,
    items::ItemStack,
    networking::Server,
    plugins::PluginMessage,
    prelude::*,
    protocol::plugins::PluginPacket,
    world::BlockUpdate,
};
use serde::{Deserialize, Serialize};

use super::Blocks;
use crate::{
    interfaces::{
        Allowed, Interface, InterfaceCursor, InterfaceItemInteraction, InterfaceViewers,
        InterfaceVisibility, ItemInterface,
    },
    items::crafting::{Craftable, CraftingGrid, RecipeCollection, Recipes},
    players::{HandInteractions, Inventory, InventorySlot},
};

pub struct CraftingTablePlugin;
impl Plugin for CraftingTablePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugin_message::<CraftingTableUpdate>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (
                    handle_block_hits,
                    handle_crafting_table_updates,
                    save_crafting_tables,
                ),
            );
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum CraftingTableSlot {
    Input(u8),
    Inventory(InventorySlot),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum CraftingTableUpdate {
    Action(InterfaceItemInteraction<CraftingTableSlot>),
    ItemStacks {
        stacks: Vec<(CraftingTableSlot, ItemStack)>,
        craftable: Craftable,
    },
    Craft(u32),
}

impl PluginPacket for CraftingTableUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("crafting_table");
}

#[derive(Component, Deref, DerefMut, Serialize, Deserialize)]
struct CraftingTable(CraftingGrid);

struct CraftingTableInterface<'w> {
    crafting_table: Mut<'w, CraftingTable>,
    inventory: Mut<'w, Inventory>,
}

impl ItemInterface for CraftingTableInterface<'_> {
    type Slot = CraftingTableSlot;

    fn slot(&mut self, slot: CraftingTableSlot) -> Option<(&mut ItemStack, Allowed)> {
        match slot {
            CraftingTableSlot::Input(index) => {
                let stack = self.crafting_table.get_mut(index as usize)?;
                Some((stack, Allowed::Everything))
            }
            CraftingTableSlot::Inventory(slot) => self.inventory.slot(slot),
        }
    }
}

impl CraftingTable {
    fn item_stacks(&self, recipes: &RecipeCollection) -> CraftingTableUpdate {
        CraftingTableUpdate::ItemStacks {
            stacks: self
                .iter()
                .enumerate()
                .map(|(index, stack)| (CraftingTableSlot::Input(index as u8), stack.clone()))
                .collect(),
            craftable: recipes.get_craftable(self),
        }
    }

    fn craft(&mut self, recipes: &RecipeCollection, cursor: &mut InterfaceCursor, count: u32) {
        let craftable = recipes.get_craftable(self);
        let Some(item) = craftable.item() else {
            return;
        };

        let space = match cursor.item() {
            None => ItemStack::new(item.id, 1).capacity(),
            Some(held) if held == item => cursor.remaining_capacity(),
            Some(_) => return,
        };

        let per_craft = craftable.per_craft();
        let crafts = count.min(craftable.max_craft()).min(space) / per_craft;
        if crafts == 0 {
            return;
        }

        if let Some(mut crafted) = recipes.craft(self, crafts) {
            crafted.put(cursor, u32::MAX);
        }
    }
}

fn setup(blocks: Res<Blocks>, mut spawn_functions: ResMut<BlockSpawnFunctions>) {
    spawn_functions.set(blocks.get_id("crafting_table"), spawn_function);
}

fn spawn_function(commands: &mut EntityCommands, block_data: Option<&BlockData>) {
    if let Some(block_data) = block_data {
        let crafting_table: CraftingTable = bincode::deserialize(&*block_data).unwrap();
        commands.insert(crafting_table);
    } else {
        commands.insert(CraftingTable(CraftingGrid::with_size(9)));
    }

    commands.insert((
        HandInteractions::default(),
        Interface::new("crafting_table"),
    ));
}

fn handle_crafting_table_updates(
    net: Res<Server>,
    viewers: InterfaceViewers,
    recipes: Res<Recipes>,
    mut messages: MessageReader<PluginMessage<CraftingTableUpdate>>,
    mut player_query: Query<(&mut InterfaceCursor, &mut Inventory)>,
    mut table_query: Query<&mut CraftingTable>,
) {
    let recipes = recipes.get("crafting");

    for message in messages.read() {
        if let CraftingTableUpdate::ItemStacks { .. } = message.message {
            net.disconnect(message.player_entity);
            continue;
        }

        let Some(table_entity) = viewers.get_player_target(message.player_entity, "crafting_table")
        else {
            continue;
        };

        let Ok(crafting_table) = table_query.get_mut(table_entity) else {
            continue;
        };

        let Ok((mut cursor, inventory)) = player_query.get_mut(message.player_entity) else {
            continue;
        };

        let mut interface = CraftingTableInterface {
            crafting_table,
            inventory,
        };

        if let CraftingTableUpdate::Action(action) = message.message {
            interface.apply(action, &mut cursor);
        } else if let CraftingTableUpdate::Craft(count) = message.message {
            interface.crafting_table.craft(recipes, &mut cursor, count);
        }

        net.send_many(
            viewers.get(table_entity),
            interface.crafting_table.item_stacks(recipes).to_message(),
        );
    }
}

fn handle_block_hits(
    net: Res<Server>,
    recipes: Res<Recipes>,
    mut viewers: InterfaceViewers,
    mut block_hits: Query<
        (Entity, &CraftingTable, &mut HandInteractions),
        Changed<HandInteractions>,
    >,
) {
    let recipes = recipes.get("crafting");

    for (table_entity, crafting_table, mut block_hits) in block_hits.iter_mut() {
        for player_entity in block_hits.read() {
            viewers.register(player_entity, table_entity);

            net.send_one(
                player_entity,
                crafting_table.item_stacks(recipes).to_message(),
            );
            net.send_one(
                player_entity,
                InterfaceVisibility::Open("crafting_table".to_owned()).to_message(),
            );
        }
    }
}

fn save_crafting_tables(
    tables: Query<(&BlockPosition, Ref<CraftingTable>), Changed<CraftingTable>>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for (block_position, crafting_table) in tables.iter() {
        if crafting_table.is_added() {
            continue;
        }
        block_update_writer.write(BlockUpdate::Data {
            position: *block_position,
            block_data: Some(bincode::serialize(&*crafting_table).map(BlockData).unwrap()),
        });
    }
}
