use fmc::{
    items::ItemStack, networking::Server, plugins::PluginMessage, prelude::*,
    protocol::plugins::PluginPacket,
};
use serde::{Deserialize, Serialize};

use crate::{
    interfaces::{Allowed, InterfaceCursor, InterfaceItemInteraction, ItemInterface},
    items::crafting::{CraftingGrid, CraftingOutput, RecipeCollection, Recipes},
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
    inventory: Vec<ItemStack>,
    equipped_item: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        let capacity = 36;
        let mut inventory = Vec::with_capacity(capacity);
        inventory.resize_with(capacity, ItemStack::default);

        Self {
            inventory,
            equipped_item: 0,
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

// TODO: Move this into Inventory, no clue why I separated them
#[derive(Component, Default, Serialize, Deserialize, Clone)]
pub struct Equipment {
    pub helmet: ItemStack,
    pub chestplate: ItemStack,
    pub leggings: ItemStack,
    pub boots: ItemStack,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InventorySlot {
    Inventory(u8),
    Helmet,
    Chestplate,
    Leggings,
    Boots,
    Crafting(u8),
    CraftingOutput,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum InventoryUpdate {
    Action(InterfaceItemInteraction<InventorySlot>),
    Equip(u8),
    ItemStacks(Vec<(InventorySlot, ItemStack)>),
    CraftingOutput(Option<CraftingOutput>),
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
            Self::CraftingOutput => Allowed::Nothing,
            Self::Inventory(_) | Self::Crafting(_) => Allowed::Everything,
        }
    }
}

struct InventoryInterface<'w> {
    inventory: Mut<'w, Inventory>,
    equipment: Mut<'w, Equipment>,
    crafting: Mut<'w, CraftingGrid>,
}

impl ItemInterface for InventoryInterface<'_> {
    type Slot = InventorySlot;

    fn slot(&mut self, slot: InventorySlot) -> Option<(&mut ItemStack, Allowed)> {
        let stack = match slot {
            InventorySlot::Inventory(index) => self.inventory.get_mut(index as usize)?,
            InventorySlot::Helmet => &mut self.equipment.helmet,
            InventorySlot::Chestplate => &mut self.equipment.chestplate,
            InventorySlot::Leggings => &mut self.equipment.leggings,
            InventorySlot::Boots => &mut self.equipment.boots,
            InventorySlot::Crafting(index) => self.crafting.get_mut(index as usize)?,
            InventorySlot::CraftingOutput => return None,
        };
        Some((stack, slot.allowed()))
    }
}

impl InventoryInterface<'_> {
    fn is_changed(&self) -> bool {
        self.inventory.is_changed() || self.equipment.is_changed() || self.crafting.is_changed()
    }

    fn crafting_output(&self, recipes: &RecipeCollection) -> InventoryUpdate {
        InventoryUpdate::CraftingOutput(recipes.get_output(&self.crafting))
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
            .inventory
            .iter()
            .enumerate()
            .map(|(index, stack)| (InventorySlot::Inventory(index as u8), stack.clone()))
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

    fn take_output(
        &mut self,
        recipes: &RecipeCollection,
        cursor: &mut InterfaceCursor,
        count: u32,
    ) {
        let Some(output) = recipes.get_output(&self.crafting) else {
            return;
        };

        let item = output.item();
        let space = match cursor.item() {
            None => ItemStack::new(item.id, 1).capacity(),
            Some(held) if held == item => cursor.remaining_capacity(),
            Some(_) => return,
        };

        let per_craft = output.per_craft();
        let crafts = count.min(output.max_craft()).min(space) / per_craft;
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
    recipes: Res<Recipes>,
    mut messages: MessageReader<PluginMessage<InventoryUpdate>>,
    mut players: Query<(
        Entity,
        &mut Inventory,
        &mut Equipment,
        &mut CraftingGrid,
        &mut InterfaceCursor,
    )>,
) {
    let recipes = recipes.get("crafting");

    for (player_entity, inventory, equipment, crafting, _) in players.iter_mut() {
        if inventory.is_added() {
            let equip = InventoryUpdate::Equip(inventory.equipped() as u8);
            net.send_one(player_entity, equip.to_message());
        }

        let interface = InventoryInterface {
            inventory,
            equipment,
            crafting,
        };
        if interface.is_changed() {
            let stacks = interface.item_stacks();
            net.send_one(
                player_entity,
                InventoryUpdate::ItemStacks(stacks).to_message(),
            );
        }
    }

    for message in messages.read() {
        let Ok((player_entity, mut inventory, equipment, crafting, mut cursor)) =
            players.get_mut(message.player_entity)
        else {
            continue;
        };

        match message.message {
            InventoryUpdate::Equip(index) => {
                if !inventory.equip(index as usize) {
                    net.disconnect(player_entity);
                }
            }
            InventoryUpdate::Action(action) => {
                let mut interface = InventoryInterface {
                    inventory,
                    equipment,
                    crafting,
                };

                match action {
                    InterfaceItemInteraction::Take {
                        slot: InventorySlot::CraftingOutput,
                        count,
                    } => {
                        interface.take_output(recipes, &mut cursor, count);
                        let stacks = InventoryUpdate::ItemStacks(interface.crafting_stacks());
                        net.send_one(player_entity, stacks.to_message());
                        let update = interface.crafting_output(recipes);
                        net.send_one(player_entity, update.to_message());
                    }
                    action => {
                        interface.apply(action, &mut cursor);
                        if let InventorySlot::Crafting(_) = action.slot() {
                            let update = interface.crafting_output(recipes);
                            net.send_one(player_entity, update.to_message());
                        }
                    }
                }
            }
            InventoryUpdate::ItemStacks(_) | InventoryUpdate::CraftingOutput(_) => {
                net.disconnect(player_entity);
            }
        }
    }
}
