use fmc::{
    items::{ItemId, ItemStack},
    networking::Server,
    plugins::PluginMessage,
    prelude::*,
    protocol::plugins::PluginPacket,
};
use serde::{Deserialize, Serialize};

use super::GameMode;
use crate::{
    interfaces::{Allowed, InterfaceCursor, InterfaceItemInteraction, ItemInterface},
    items::{
        Items,
        crafting::{Craftable, CraftingGrid, RecipeCollection, Recipes},
    },
};

pub(super) struct InventoryPlugin;
impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugin_message::<InventoryUpdate>()
            .add_systems(Update, handle_inventory);
    }
}

#[derive(Component, Serialize, Deserialize, Deref, DerefMut, Clone)]
pub struct Inventory {
    #[deref]
    pub items: Vec<ItemStack>,
    equipped_item: usize,
    pub equipment: Equipment,
    #[serde(skip, default = "empty_crafting_grid")]
    crafting: CraftingGrid,
}

fn empty_crafting_grid() -> CraftingGrid {
    CraftingGrid::with_size(4)
}

impl Default for Inventory {
    fn default() -> Self {
        let capacity = 36;
        let mut items = Vec::with_capacity(capacity);
        items.resize_with(capacity, ItemStack::default);

        Self {
            items,
            equipped_item: 0,
            equipment: Equipment::default(),
            crafting: empty_crafting_grid(),
        }
    }
}

impl Inventory {
    pub fn equipped(&self) -> usize {
        self.equipped_item
    }

    pub fn equip(&mut self, index: usize) -> bool {
        if index >= 9 {
            return false;
        }
        self.equipped_item = index;
        true
    }

    pub fn held_item_stack(&self) -> &ItemStack {
        &self[self.equipped_item]
    }

    pub fn held_item_stack_mut(&mut self) -> &mut ItemStack {
        let index = self.equipped_item;
        &mut self[index]
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Equipment {
    pub helmet: ItemStack,
    pub chestplate: ItemStack,
    pub leggings: ItemStack,
    pub boots: ItemStack,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InventorySlot {
    Hotbar(u8),
    Storage(u8),
    Helmet,
    Chestplate,
    Leggings,
    Boots,
    Crafting(u8),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum InventoryUpdate {
    Action(InterfaceItemInteraction<InventorySlot>),
    Equip(usize),
    ItemStacks(Vec<(InventorySlot, ItemStack)>),
    Craftable(Craftable),
    Craft(u32),
    TakeCreative(ItemId, u32),
    PlaceCreative(u32),
}

impl PluginPacket for InventoryUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("inventory");
}

impl InventorySlot {
    fn allowed(self) -> Allowed {
        match self {
            Self::Helmet => Allowed::Tag("helmet"),
            Self::Chestplate => Allowed::Tag("chestplate"),
            Self::Leggings => Allowed::Tag("leggings"),
            Self::Boots => Allowed::Tag("boots"),
            Self::Hotbar(_) | Self::Storage(_) | Self::Crafting(_) => Allowed::Everything,
        }
    }
}

impl ItemInterface for Inventory {
    type Slot = InventorySlot;

    fn slot(&mut self, slot: InventorySlot) -> Option<(&mut ItemStack, Allowed)> {
        let stack = match slot {
            InventorySlot::Hotbar(index) => self.items[..9].get_mut(index as usize)?,
            InventorySlot::Storage(index) => self.items[9..].get_mut(index as usize)?,
            InventorySlot::Helmet => &mut self.equipment.helmet,
            InventorySlot::Chestplate => &mut self.equipment.chestplate,
            InventorySlot::Leggings => &mut self.equipment.leggings,
            InventorySlot::Boots => &mut self.equipment.boots,
            InventorySlot::Crafting(index) => self.crafting.get_mut(index as usize)?,
        };
        Some((stack, slot.allowed()))
    }
}

impl Inventory {
    fn craftable(&self, recipes: &RecipeCollection) -> InventoryUpdate {
        InventoryUpdate::Craftable(recipes.get_craftable(&self.crafting))
    }

    fn crafting_stacks(&self) -> Vec<(InventorySlot, ItemStack)> {
        self.crafting
            .iter()
            .enumerate()
            .map(|(index, stack)| (InventorySlot::Crafting(index as u8), stack.clone()))
            .collect()
    }

    fn item_stacks(&self) -> Vec<(InventorySlot, ItemStack)> {
        let mut stacks: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, stack)| {
                let slot = if index < 9 {
                    InventorySlot::Hotbar(index as u8)
                } else {
                    InventorySlot::Storage(index as u8 - 9)
                };
                (slot, stack.clone())
            })
            .collect();

        stacks.extend(
            [
                (InventorySlot::Helmet, &self.equipment.helmet),
                (InventorySlot::Chestplate, &self.equipment.chestplate),
                (InventorySlot::Leggings, &self.equipment.leggings),
                (InventorySlot::Boots, &self.equipment.boots),
            ]
            .map(|(slot, stack)| (slot, stack.clone())),
        );

        stacks.extend(self.crafting_stacks());
        stacks
    }

    fn craft(&mut self, recipes: &RecipeCollection, cursor: &mut InterfaceCursor, count: u32) {
        let craftable = recipes.get_craftable(&self.crafting);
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

        if let Some(mut crafted) = recipes.craft(&mut self.crafting, crafts) {
            crafted.put(cursor, u32::MAX);
        }
    }
}

fn handle_inventory(
    net: Res<Server>,
    items: Res<Items>,
    recipes: Res<Recipes>,
    mut messages: MessageReader<PluginMessage<InventoryUpdate>>,
    mut players: Query<(Entity, &GameMode, &mut Inventory, &mut InterfaceCursor)>,
) {
    let recipes = recipes.get("crafting");

    for (player_entity, _, inventory, _) in players.iter_mut() {
        if inventory.is_added() {
            let equip = InventoryUpdate::Equip(inventory.equipped());
            net.send_one(player_entity, equip.to_message());
        }

        if inventory.is_changed() {
            let stacks = inventory.item_stacks();
            net.send_one(
                player_entity,
                InventoryUpdate::ItemStacks(stacks).to_message(),
            );
        }
    }

    for message in messages.read() {
        let Ok((player_entity, game_mode, mut inventory, mut cursor)) =
            players.get_mut(message.player_entity)
        else {
            continue;
        };

        match message.message {
            InventoryUpdate::Equip(index) => {
                if !inventory.equip(index) {
                    net.disconnect(player_entity);
                }
            }
            InventoryUpdate::Action(action) => {
                inventory.apply(action, &mut cursor);
                if let Some(InventorySlot::Crafting(_)) = action.slot() {
                    let update = inventory.craftable(recipes);
                    net.send_one(player_entity, update.to_message());
                }
            }
            InventoryUpdate::Craft(count) => {
                inventory.craft(recipes, &mut cursor, count);
                let stacks = InventoryUpdate::ItemStacks(inventory.crafting_stacks());
                net.send_one(player_entity, stacks.to_message());
                let update = inventory.craftable(recipes);
                net.send_one(player_entity, update.to_message());
            }
            InventoryUpdate::TakeCreative(item, count) => {
                if *game_mode != GameMode::Creative || !items.contains(&item) {
                    continue;
                }

                let config = items.get_config(&item);
                if count == 0 || count > config.stack_size {
                    continue;
                }

                ItemStack::new(item, count).put(&mut cursor, count);
            }
            InventoryUpdate::PlaceCreative(count) => {
                if *game_mode != GameMode::Creative {
                    continue;
                }

                ItemStack::take(&mut cursor, count);
            }
            InventoryUpdate::ItemStacks(_) | InventoryUpdate::Craftable(_) => {
                net.disconnect(player_entity);
            }
        }
    }
}
