use std::ops::{Index, IndexMut};

use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    interface::{Allowed, Cursor, Interface, InterfaceItemInteraction, ItemBox},
    inventory::{InventorySlot, InventoryUpdate},
    items::{CraftingOutput, ItemStack},
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum CraftingTableSlot {
    Input(u8),
    Output,
}

impl CraftingTableSlot {
    fn allowed(self) -> Allowed {
        match self {
            Self::Input(_) => Allowed::Everything,
            Self::Output => Allowed::Nothing,
        }
    }

    fn offset(self, n: u8) -> Self {
        match self {
            Self::Input(index) => Self::Input(index + n),
            Self::Output => Self::Output,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum CraftingTableUpdate {
    Action(InterfaceItemInteraction<CraftingTableSlot>),
    ItemStacks {
        stacks: Vec<(CraftingTableSlot, ItemStack)>,
        output: Option<CraftingOutput>,
    },
}

impl PluginPacket for CraftingTableUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("crafting_table");
}

#[derive(Default)]
pub struct CraftingTable {
    input: [ItemStack; 9],
    output: CraftingOutput,
}

impl Index<CraftingTableSlot> for CraftingTable {
    type Output = ItemStack;

    fn index(&self, slot: CraftingTableSlot) -> &ItemStack {
        match slot {
            CraftingTableSlot::Input(i) => &self.input[i as usize],
            CraftingTableSlot::Output => &self.output.stack,
        }
    }
}

impl IndexMut<CraftingTableSlot> for CraftingTable {
    fn index_mut(&mut self, slot: CraftingTableSlot) -> &mut ItemStack {
        match slot {
            CraftingTableSlot::Input(i) => &mut self.input[i as usize],
            CraftingTableSlot::Output => &mut self.output.stack,
        }
    }
}

impl CraftingTable {
    pub fn handle_update(&mut self, update: CraftingTableUpdate) {
        match update {
            CraftingTableUpdate::ItemStacks { stacks, output } => {
                for (slot, stack) in stacks {
                    self[slot] = stack;
                }
                self.output = output.unwrap_or_default();
            }
            CraftingTableUpdate::Action(_) => (),
        }
    }

    fn click(
        &mut self,
        cursor: &mut Cursor,
        slot: CraftingTableSlot,
        button: MouseButton,
    ) -> Option<InterfaceItemInteraction<CraftingTableSlot>> {
        if slot == CraftingTableSlot::Output {
            let count = cursor.take_output(&mut self.output)?;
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

#[derive(Clone, Copy)]
enum Slot {
    Inventory(InventorySlot),
    Table(CraftingTableSlot),
}

const LAYOUT: [(&str, Slot, u8); 4] = [
    (
        "crafting_table/hotbar",
        Slot::Inventory(InventorySlot::Inventory(0)),
        9,
    ),
    (
        "crafting_table/inventory",
        Slot::Inventory(InventorySlot::Inventory(9)),
        27,
    ),
    (
        "crafting_table/input",
        Slot::Table(CraftingTableSlot::Input(0)),
        9,
    ),
    (
        "crafting_table/output",
        Slot::Table(CraftingTableSlot::Output),
        1,
    ),
];

struct Nodes {
    item_boxes: Vec<(Slot, ItemBox)>,
    held: ItemBox,
}

impl Nodes {
    fn spawn() -> Option<Self> {
        let held = ItemBox::new(ui::get("crafting_table/held")?);

        let mut item_boxes = Vec::new();
        for (path, first, count) in LAYOUT {
            let container = ui::get(path)?;
            for n in 0..count {
                let slot = match first {
                    Slot::Inventory(slot) => Slot::Inventory(slot.offset(n)),
                    Slot::Table(slot) => Slot::Table(slot.offset(n)),
                };
                let node = ui::spawn(container, "item_box")?;
                item_boxes.push((slot, ItemBox::new(node)));
            }
        }

        Some(Self { item_boxes, held })
    }
}

#[derive(Default)]
pub struct CraftingTableInterface {
    nodes: Option<Nodes>,
}

impl CraftingTableInterface {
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
            Some(Slot::Table(slot)) => {
                let action = state
                    .crafting_table
                    .click(&mut state.cursor, slot, pointer.button);
                if let Some(action) = action {
                    fmc::send_server_data(CraftingTableUpdate::Action(action).to_message());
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

impl Interface for CraftingTableInterface {
    fn changed(&self, state: &State) -> bool {
        state.crafting_table.changed() || state.inventory.changed() || state.cursor.changed()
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
                Slot::Table(slot) => &state.crafting_table[slot],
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
