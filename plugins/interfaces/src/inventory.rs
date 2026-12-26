use std::ops::{Index, IndexMut};

use fmc_client_api::{self as fmc, Key, MouseButton, prelude::*};
use serde::{Deserialize, Serialize};

use crate::{
    Config, InterfaceState, State,
    crafting::{Craftable, Crafting, CraftingOutput},
    interface::Interface,
    item_boxes::{Allowed, InterfaceItemInteraction, ItemBoxes, ItemInterface},
    item_list::ItemList,
    items::{ItemId, ItemStack},
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Inventory {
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
    Action(InterfaceItemInteraction<Inventory>),
    Equip(usize),
    ItemStacks(Vec<(Inventory, ItemStack)>),
    Craftable(Craftable),
    Craft(u32),
    TakeCreative(ItemId, u32),
    PlaceCreative(u32),
}

impl PluginPacket for InventoryUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("inventory");
}

impl ItemInterface for Inventory {
    fn changed(state: &InterfaceState) -> bool {
        state.inventory.changed()
    }

    fn stack(self, state: &InterfaceState) -> &ItemStack {
        &state.inventory[self]
    }

    fn stack_mut(self, state: &mut InterfaceState) -> &mut ItemStack {
        &mut state.inventory[self]
    }

    fn send(interaction: InterfaceItemInteraction<Self>) {
        fmc::send_server_data(InventoryUpdate::Action(interaction).to_message());
    }

    fn quick_place_rules(from: Option<Self>) -> Vec<Self> {
        let hotbar = (0..9).map(Self::Hotbar);
        let storage = (0..27).map(Self::Storage);
        let equipment = [Self::Helmet, Self::Chestplate, Self::Leggings, Self::Boots];

        match from {
            Some(Self::Hotbar(_)) => equipment.into_iter().chain(storage).collect(),
            Some(Self::Storage(_)) => equipment.into_iter().chain(hotbar).collect(),
            Some(Self::Helmet | Self::Chestplate | Self::Leggings | Self::Boots) => {
                storage.chain(hotbar).collect()
            }
            Some(Self::Crafting(_)) | None => hotbar.chain(storage).collect(),
        }
    }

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

#[derive(Default)]
pub struct InventoryState {
    pub hotbar: [ItemStack; 9],
    storage: [ItemStack; 27],
    helmet: ItemStack,
    chestplate: ItemStack,
    leggings: ItemStack,
    boots: ItemStack,
    crafting_input: [ItemStack; 4],
    craftable: Craftable,
    equipped: usize,
}

impl Index<Inventory> for InventoryState {
    type Output = ItemStack;

    fn index(&self, item_box: Inventory) -> &ItemStack {
        match item_box {
            Inventory::Hotbar(i) => &self.hotbar[i as usize],
            Inventory::Storage(i) => &self.storage[i as usize],
            Inventory::Helmet => &self.helmet,
            Inventory::Chestplate => &self.chestplate,
            Inventory::Leggings => &self.leggings,
            Inventory::Boots => &self.boots,
            Inventory::Crafting(i) => &self.crafting_input[i as usize],
        }
    }
}

impl IndexMut<Inventory> for InventoryState {
    fn index_mut(&mut self, item_box: Inventory) -> &mut ItemStack {
        match item_box {
            Inventory::Hotbar(i) => &mut self.hotbar[i as usize],
            Inventory::Storage(i) => &mut self.storage[i as usize],
            Inventory::Helmet => &mut self.helmet,
            Inventory::Chestplate => &mut self.chestplate,
            Inventory::Leggings => &mut self.leggings,
            Inventory::Boots => &mut self.boots,
            Inventory::Crafting(i) => &mut self.crafting_input[i as usize],
        }
    }
}

impl InventoryState {
    pub fn handle_update(&mut self, update: InventoryUpdate) {
        match update {
            InventoryUpdate::ItemStacks(stacks) => {
                for (item_box, stack) in stacks {
                    self[item_box] = stack;
                }
            }
            InventoryUpdate::Craftable(craftable) => self.craftable = craftable,
            InventoryUpdate::Equip(index) => self.equipped = index,
            InventoryUpdate::Action(_)
            | InventoryUpdate::Craft(_)
            | InventoryUpdate::TakeCreative(..)
            | InventoryUpdate::PlaceCreative(_) => (),
        }
    }

    pub fn equip(&mut self, index: usize) {
        if index == self.equipped {
            return;
        }
        self.equipped = index;
        fmc::send_server_data(InventoryUpdate::Equip(index).to_message());
    }

    pub fn equipped(&self) -> usize {
        self.equipped
    }
}

impl Crafting for Inventory {
    fn craftable(state: &InterfaceState) -> &Craftable {
        &state.inventory.craftable
    }

    fn craftable_mut(state: &mut InterfaceState) -> &mut Craftable {
        &mut state.inventory.craftable
    }

    fn handle_craft(count: u32) {
        fmc::send_server_data(InventoryUpdate::Craft(count).to_message());
    }
}

impl Inventory {
    pub fn survival_interface() -> Interface {
        let mut interface = Interface::new("inventory");
        Inventory::compose::<Inventory>(&mut interface);
        Inventory::compose_equipment::<Inventory>(&mut interface);

        let container = interface.get("crafting_input");
        let mut boxes = ItemBoxes::new();
        for i in 0..4 {
            boxes.spawn(&mut interface, container, Inventory::Crafting(i));
        }
        interface.insert(boxes);

        let output = CraftingOutput::<Inventory>::new(&mut interface, "crafting_output");
        interface.insert(output);

        interface
    }

    pub fn creative_interface() -> Interface {
        let mut interface = Interface::new("creative");
        interface.captures_keyboard = true;

        Inventory::compose::<Inventory>(&mut interface);
        Inventory::compose_equipment::<Inventory>(&mut interface);

        let list = ItemList::new(&mut interface, "item_list", take_from_creative_items);
        interface.insert(list);

        interface
    }

    pub fn compose<T: ItemInterface + From<Inventory>>(interface: &mut Interface) {
        let hotbar = interface.get("hotbar");
        let storage = interface.get("inventory");

        let mut boxes = ItemBoxes::<T>::new();
        for i in 0..9 {
            boxes.spawn(interface, hotbar, Inventory::Hotbar(i).into());
        }
        for i in 0..27 {
            boxes.spawn(interface, storage, Inventory::Storage(i).into());
        }

        interface.insert(boxes);
    }

    pub fn compose_equipment<T: ItemInterface + From<Inventory>>(interface: &mut Interface) {
        let mut boxes = ItemBoxes::<T>::new();
        for (path, item_box) in [
            ("equipment/helmet", Inventory::Helmet),
            ("equipment/chestplate", Inventory::Chestplate),
            ("equipment/leggings", Inventory::Leggings),
            ("equipment/boots", Inventory::Boots),
        ] {
            let container = interface.get(path);
            boxes.spawn(interface, container, item_box.into());
        }

        interface.insert(boxes);
    }
}

fn take_from_creative_items(state: &mut State, item: Option<ItemId>, button: MouseButton) {
    let shift = state.keyboard.pressed(Key::Shift);
    let cursor = &mut state.cursor.stack;
    let is_same = item.is_some_and(|item| cursor.item() == ItemStack::new(item, 1).item());

    let update = if !cursor.is_empty() && !is_same {
        InventoryUpdate::PlaceCreative(cursor.size())
    } else {
        let Some(item) = item else {
            return;
        };
        match button {
            MouseButton::Left => {
                let count = if shift {
                    Config::item(item).unwrap().stack_size
                } else {
                    1
                };
                InventoryUpdate::TakeCreative(item, count)
            }
            MouseButton::Right => {
                if is_same {
                    InventoryUpdate::PlaceCreative(1)
                } else {
                    InventoryUpdate::TakeCreative(item, 1)
                }
            }
            MouseButton::Middle => return,
        }
    };

    if let InventoryUpdate::TakeCreative(item, count) = update {
        ItemStack::new(item, count).put(cursor, count);
    } else if let InventoryUpdate::PlaceCreative(count) = update {
        cursor.take(count);
    }

    fmc::send_server_data(update.to_message());
}