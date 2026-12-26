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
    players::{HandInteractions, Inventory, InventorySlot},
};

pub struct ChestPlugin;
impl Plugin for ChestPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugin_message::<ChestUpdate>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (handle_block_hits, handle_chest_updates, save_chests),
            );
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChestSlot {
    Storage(u8),
    Inventory(InventorySlot),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ChestUpdate {
    Action(InterfaceItemInteraction<ChestSlot>),
    ItemStacks(Vec<(ChestSlot, ItemStack)>),
}

impl PluginPacket for ChestUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("chest");
}

#[derive(Component, Serialize, Deserialize)]
struct Chest {
    inventory: Vec<ItemStack>,
}

impl Chest {
    fn new() -> Self {
        Self {
            inventory: vec![ItemStack::default(); 27],
        }
    }

    fn item_stacks(&self) -> ChestUpdate {
        ChestUpdate::ItemStacks(
            self.inventory
                .iter()
                .enumerate()
                .map(|(index, stack)| (ChestSlot::Storage(index as u8), stack.clone()))
                .collect(),
        )
    }
}

struct ChestInterface<'w> {
    chest: Mut<'w, Chest>,
    inventory: Mut<'w, Inventory>,
}

impl ItemInterface for ChestInterface<'_> {
    type Slot = ChestSlot;

    fn slot(&mut self, slot: ChestSlot) -> Option<(&mut ItemStack, Allowed)> {
        match slot {
            ChestSlot::Storage(index) => {
                let stack = self.chest.inventory.get_mut(index as usize)?;
                Some((stack, Allowed::Everything))
            }
            ChestSlot::Inventory(slot) => self.inventory.slot(slot),
        }
    }
}

fn setup(blocks: Res<Blocks>, mut spawn_functions: ResMut<BlockSpawnFunctions>) {
    spawn_functions.set(blocks.get_id("chest"), spawn_function);
}

fn spawn_function(commands: &mut EntityCommands, block_data: Option<&BlockData>) {
    if let Some(block_data) = block_data {
        let chest: Chest = serde_json::from_slice(&block_data.0).unwrap();
        commands.insert(chest);
    } else {
        commands.insert(Chest::new());
    }

    commands.insert((HandInteractions::default(), Interface::new("chest")));
}

fn handle_chest_updates(
    net: Res<Server>,
    viewers: InterfaceViewers,
    mut messages: MessageReader<PluginMessage<ChestUpdate>>,
    mut player_query: Query<(&mut InterfaceCursor, &mut Inventory)>,
    mut chest_query: Query<&mut Chest>,
) {
    for message in messages.read() {
        let ChestUpdate::Action(action) = message.message else {
            net.disconnect(message.player_entity);
            continue;
        };

        let Some(chest_entity) = viewers.get_player_target(message.player_entity, "chest") else {
            continue;
        };

        let Ok(chest) = chest_query.get_mut(chest_entity) else {
            continue;
        };

        let Ok((mut cursor, inventory)) = player_query.get_mut(message.player_entity) else {
            continue;
        };

        let mut interface = ChestInterface { chest, inventory };
        interface.apply(action, &mut cursor);

        net.send_many(
            viewers.get(chest_entity),
            interface.chest.item_stacks().to_message(),
        );
    }
}

fn handle_block_hits(
    net: Res<Server>,
    mut viewers: InterfaceViewers,
    mut block_hits: Query<(Entity, &Chest, &mut HandInteractions), Changed<HandInteractions>>,
) {
    for (chest_entity, chest, mut block_hits) in block_hits.iter_mut() {
        for player_entity in block_hits.read() {
            viewers.register(player_entity, chest_entity);

            net.send_one(player_entity, chest.item_stacks().to_message());
            net.send_one(
                player_entity,
                InterfaceVisibility::Open("chest".to_owned()).to_message(),
            );
        }
    }
}

fn save_chests(
    chests: Query<(&BlockPosition, Ref<Chest>), Changed<Chest>>,
    mut block_update_writer: MessageWriter<BlockUpdate>,
) {
    for (block_position, chest) in chests.iter() {
        if chest.is_added() {
            continue;
        }
        block_update_writer.write(BlockUpdate::Data {
            position: *block_position,
            block_data: Some(serde_json::to_vec(&*chest).map(BlockData).unwrap()),
        });
    }
}
