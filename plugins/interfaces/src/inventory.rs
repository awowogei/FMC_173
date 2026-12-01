use std::ops::{Index, IndexMut};

use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    interface::{Allowed, Cursor, Interface, InterfaceItemInteraction, ItemBox},
    items::{CraftingOutput, ItemStack},
};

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

    pub fn offset(self, n: u8) -> Self {
        match self {
            Self::Inventory(index) => Self::Inventory(index + n),
            Self::Crafting(index) => Self::Crafting(index + n),
            slot => slot,
        }
    }
}

const LAYOUT: [(&str, InventorySlot, u8); 8] = [
    ("inventory/hotbar", InventorySlot::Inventory(0), 9),
    ("inventory/inventory", InventorySlot::Inventory(9), 27),
    ("inventory/equipment/helmet", InventorySlot::Helmet, 1),
    (
        "inventory/equipment/chestplate",
        InventorySlot::Chestplate,
        1,
    ),
    ("inventory/equipment/leggings", InventorySlot::Leggings, 1),
    ("inventory/equipment/boots", InventorySlot::Boots, 1),
    (
        "inventory/inventory/crafting_input",
        InventorySlot::Crafting(0),
        4,
    ),
    (
        "inventory/inventory/crafting_output",
        InventorySlot::CraftingOutput,
        1,
    ),
];

struct Nodes {
    item_boxes: Vec<(InventorySlot, ItemBox)>,
    held: ItemBox,
}

impl Nodes {
    fn spawn() -> Option<Self> {
        let held = ItemBox::new(ui::get("inventory/held")?);

        let mut item_boxes = Vec::new();
        for (path, first, count) in LAYOUT {
            let container = ui::get(path)?;
            for n in 0..count {
                let node = ui::spawn(container, "item_box")?;
                item_boxes.push((first.offset(n), ItemBox::new(node)));
            }
        }

        Some(Self { item_boxes, held })
    }
}

#[derive(Default)]
pub struct Inventory {
    pub hotbar: [ItemStack; 9],
    storage: [ItemStack; 27],
    helmet: ItemStack,
    chestplate: ItemStack,
    leggings: ItemStack,
    boots: ItemStack,
    crafting: [ItemStack; 4],
    crafting_output: CraftingOutput,
    equipped: u8,
}

impl Index<InventorySlot> for Inventory {
    type Output = ItemStack;

    fn index(&self, slot: InventorySlot) -> &ItemStack {
        match slot {
            InventorySlot::Inventory(i @ 0..9) => &self.hotbar[i as usize],
            InventorySlot::Inventory(i) => &self.storage[i as usize - 9],
            InventorySlot::Helmet => &self.helmet,
            InventorySlot::Chestplate => &self.chestplate,
            InventorySlot::Leggings => &self.leggings,
            InventorySlot::Boots => &self.boots,
            InventorySlot::Crafting(i) => &self.crafting[i as usize],
            InventorySlot::CraftingOutput => &self.crafting_output.stack,
        }
    }
}

impl IndexMut<InventorySlot> for Inventory {
    fn index_mut(&mut self, slot: InventorySlot) -> &mut ItemStack {
        match slot {
            InventorySlot::Inventory(i @ 0..9) => &mut self.hotbar[i as usize],
            InventorySlot::Inventory(i) => &mut self.storage[i as usize - 9],
            InventorySlot::Helmet => &mut self.helmet,
            InventorySlot::Chestplate => &mut self.chestplate,
            InventorySlot::Leggings => &mut self.leggings,
            InventorySlot::Boots => &mut self.boots,
            InventorySlot::Crafting(i) => &mut self.crafting[i as usize],
            InventorySlot::CraftingOutput => &mut self.crafting_output.stack,
        }
    }
}

impl Inventory {
    pub fn handle_update(&mut self, update: InventoryUpdate) {
        match update {
            InventoryUpdate::ItemStacks(stacks) => {
                for (slot, stack) in stacks {
                    self[slot] = stack;
                }
            }
            InventoryUpdate::CraftingOutput(output) => {
                self.crafting_output = output.unwrap_or_default();
            }
            InventoryUpdate::Equip(index) => self.equipped = index,
            InventoryUpdate::Action(_) => (),
        }
    }

    pub fn equip(&mut self, index: u8) {
        if index == self.equipped {
            return;
        }
        self.equipped = index;
        fmc::send_server_data(InventoryUpdate::Equip(index).to_message());
    }

    pub fn equipped(&self) -> &ItemStack {
        &self.hotbar[self.equipped as usize]
    }

    pub fn click(
        &mut self,
        cursor: &mut Cursor,
        slot: InventorySlot,
        button: MouseButton,
    ) -> Option<InterfaceItemInteraction<InventorySlot>> {
        if slot == InventorySlot::CraftingOutput {
            let count = cursor.take_output(&mut self.crafting_output)?;
            return Some(InterfaceItemInteraction::Take { slot, count });
        }

        let action = InterfaceItemInteraction::from_click(slot, button, cursor)?;
        let stack = &mut self[slot];
        let moved = match action {
            InterfaceItemInteraction::Take { count, .. } => cursor.take(stack, count),
            InterfaceItemInteraction::Place { count, .. } => {
                cursor.place(stack, slot.allowed(), count)
            }
        };
        moved.then_some(action)
    }
}

#[derive(Default)]
pub struct InventoryInterface {
    nodes: Option<Nodes>,
}

impl InventoryInterface {
    fn press(&mut self, state: &mut State, pointer: ui::Pointer) {
        let Some(target) = pointer.target else {
            let count = match pointer.button {
                MouseButton::Left => u32::MAX,
                MouseButton::Right => 1,
                MouseButton::Middle => return,
            };
            state.cursor.drop(count);
            return;
        };

        let Some(slot) = self.slot_at(target.node) else {
            return;
        };

        let action = state
            .inventory
            .click(&mut state.cursor, slot, pointer.button);
        if let Some(action) = action {
            fmc::send_server_data(InventoryUpdate::Action(action).to_message());
        }
    }

    fn slot_at(&self, node: u64) -> Option<InventorySlot> {
        let nodes = self.nodes.as_ref()?;
        nodes
            .item_boxes
            .iter()
            .find(|(_, rendered)| rendered.node == node)
            .map(|(slot, _)| *slot)
    }
}

impl Interface for InventoryInterface {
    fn changed(&self, state: &State) -> bool {
        state.inventory.changed() || state.cursor.changed()
    }

    fn render(&mut self, state: &State) {
        if self.nodes.is_none() {
            self.nodes = Nodes::spawn();
        }
        let Some(nodes) = &mut self.nodes else {
            return;
        };

        for (slot, node) in nodes.item_boxes.iter_mut() {
            node.render(state.inventory[*slot].displayed());
        }
        nodes.held.render(state.cursor.0.displayed());
    }

    fn update(&mut self, state: &mut State) {
        if let Some(nodes) = &self.nodes
            && !state.cursor.0.is_empty()
        {
            nodes.held.follow_mouse();
        }
    }

    fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        if let ui::Event::Pressed(pointer) = event {
            self.press(state, pointer);
        }
    }
}
