use std::ops::{Index, IndexMut};

use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    interface::{Allowed, Cursor, Interface, InterfaceItemInteraction, ItemBox},
    inventory::{InventorySlot, InventoryUpdate},
    items::ItemStack,
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChestSlot(pub u8);

#[derive(Serialize, Deserialize, Debug)]
pub enum ChestUpdate {
    Action(InterfaceItemInteraction<ChestSlot>),
    ItemStacks(Vec<(ChestSlot, ItemStack)>),
}

impl PluginPacket for ChestUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("chest");
}

#[derive(Default)]
pub struct Chest {
    storage: [ItemStack; 27],
}

impl Index<ChestSlot> for Chest {
    type Output = ItemStack;

    fn index(&self, ChestSlot(index): ChestSlot) -> &ItemStack {
        &self.storage[index as usize]
    }
}

impl IndexMut<ChestSlot> for Chest {
    fn index_mut(&mut self, ChestSlot(index): ChestSlot) -> &mut ItemStack {
        &mut self.storage[index as usize]
    }
}

impl Chest {
    pub fn handle_update(&mut self, update: ChestUpdate) {
        match update {
            ChestUpdate::ItemStacks(stacks) => {
                for (slot, stack) in stacks {
                    self[slot] = stack;
                }
            }
            ChestUpdate::Action(_) => (),
        }
    }

    fn click(
        &mut self,
        cursor: &mut Cursor,
        slot: ChestSlot,
        button: MouseButton,
    ) -> Option<InterfaceItemInteraction<ChestSlot>> {
        let action = InterfaceItemInteraction::from_click(slot, button, cursor)?;
        let stack = &mut self[slot];
        let moved = match action {
            InterfaceItemInteraction::Take { count, .. } => cursor.take(stack, count),
            InterfaceItemInteraction::Place { count, .. } => {
                cursor.place(stack, Allowed::Everything, count)
            }
        };
        moved.then_some(action)
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Inventory(InventorySlot),
    Chest(ChestSlot),
}

const LAYOUT: [(&str, Slot, u8); 3] = [
    ("chest/chest", Slot::Chest(ChestSlot(0)), 27),
    ("chest/hotbar", Slot::Inventory(InventorySlot::Inventory(0)), 9),
    ("chest/inventory", Slot::Inventory(InventorySlot::Inventory(9)), 27),
];

struct Nodes {
    item_boxes: Vec<(Slot, ItemBox)>,
    held: ItemBox,
}

impl Nodes {
    fn spawn() -> Option<Self> {
        let held = ItemBox::new(ui::get("chest/held")?);

        let mut item_boxes = Vec::new();
        for (path, first, count) in LAYOUT {
            let container = ui::get(path)?;
            for n in 0..count {
                let slot = match first {
                    Slot::Inventory(slot) => Slot::Inventory(slot.offset(n)),
                    Slot::Chest(ChestSlot(index)) => Slot::Chest(ChestSlot(index + n)),
                };
                let node = ui::spawn(container, "item_box")?;
                item_boxes.push((slot, ItemBox::new(node)));
            }
        }

        Some(Self { item_boxes, held })
    }
}

#[derive(Default)]
pub struct ChestInterface {
    nodes: Option<Nodes>,
}

impl ChestInterface {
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

        match self.slot_at(target.node) {
            Some(Slot::Inventory(slot)) => {
                let action = state
                    .inventory
                    .click(&mut state.cursor, slot, pointer.button);
                if let Some(action) = action {
                    fmc::send_server_data(InventoryUpdate::Action(action).to_message());
                }
            }
            Some(Slot::Chest(slot)) => {
                let action = state.chest.click(&mut state.cursor, slot, pointer.button);
                if let Some(action) = action {
                    fmc::send_server_data(ChestUpdate::Action(action).to_message());
                }
            }
            None => (),
        }
    }

    fn slot_at(&self, node: u64) -> Option<Slot> {
        let nodes = self.nodes.as_ref()?;
        nodes
            .item_boxes
            .iter()
            .find(|(_, rendered)| rendered.node == node)
            .map(|(slot, _)| *slot)
    }
}

impl Interface for ChestInterface {
    fn changed(&self, state: &State) -> bool {
        state.chest.changed() || state.inventory.changed() || state.cursor.changed()
    }

    fn render(&mut self, state: &State) {
        if self.nodes.is_none() {
            self.nodes = Nodes::spawn();
        }
        let Some(nodes) = &mut self.nodes else {
            return;
        };

        for (slot, node) in nodes.item_boxes.iter_mut() {
            let stack = match *slot {
                Slot::Inventory(slot) => &state.inventory[slot],
                Slot::Chest(slot) => &state.chest[slot],
            };
            node.render(stack.displayed());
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
