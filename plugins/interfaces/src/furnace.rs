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
pub enum FurnaceSlot {
    Crucible,
    Fuel,
    Output,
}

impl FurnaceSlot {
    fn allowed(self) -> Allowed {
        match self {
            Self::Crucible | Self::Fuel => Allowed::Everything,
            Self::Output => Allowed::Nothing,
        }
    }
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

#[derive(Default)]
pub struct Furnace {
    crucible: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    heat: u8,
    progress: u8,
}

impl Index<FurnaceSlot> for Furnace {
    type Output = ItemStack;

    fn index(&self, slot: FurnaceSlot) -> &ItemStack {
        match slot {
            FurnaceSlot::Crucible => &self.crucible,
            FurnaceSlot::Fuel => &self.fuel,
            FurnaceSlot::Output => &self.output,
        }
    }
}

impl IndexMut<FurnaceSlot> for Furnace {
    fn index_mut(&mut self, slot: FurnaceSlot) -> &mut ItemStack {
        match slot {
            FurnaceSlot::Crucible => &mut self.crucible,
            FurnaceSlot::Fuel => &mut self.fuel,
            FurnaceSlot::Output => &mut self.output,
        }
    }
}

impl Furnace {
    pub fn handle_update(&mut self, update: FurnaceUpdate) {
        match update {
            FurnaceUpdate::ItemStacks(stacks) => {
                for (slot, stack) in stacks {
                    self[slot] = stack;
                }
            }
            FurnaceUpdate::Stages { heat, progress } => {
                self.heat = heat;
                self.progress = progress;
            }
            FurnaceUpdate::Action(_) => (),
        }
    }

    fn click(
        &mut self,
        cursor: &mut Cursor,
        slot: FurnaceSlot,
        button: MouseButton,
    ) -> Option<InterfaceItemInteraction<FurnaceSlot>> {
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
    Furnace(FurnaceSlot),
}

const LAYOUT: [(&str, Slot, u8); 5] = [
    ("furnace/hotbar", Slot::Inventory(InventorySlot::Inventory(0)), 9),
    ("furnace/inventory", Slot::Inventory(InventorySlot::Inventory(9)), 27),
    ("furnace/crucible", Slot::Furnace(FurnaceSlot::Crucible), 1),
    ("furnace/fuel", Slot::Furnace(FurnaceSlot::Fuel), 1),
    ("furnace/output", Slot::Furnace(FurnaceSlot::Output), 1),
];

const HEAT_STAGES: usize = 12;
const PROGRESS_STAGES: usize = 16;

struct Nodes {
    item_boxes: Vec<(Slot, ItemBox)>,
    held: ItemBox,
    fire: Vec<u64>,
    progress: Vec<u64>,
}

impl Nodes {
    fn spawn() -> Option<Self> {
        let held = ItemBox::new(ui::get("furnace/held")?);

        let mut item_boxes = Vec::new();
        for (path, first, count) in LAYOUT {
            let container = ui::get(path)?;
            for n in 0..count {
                let slot = match first {
                    Slot::Inventory(slot) => Slot::Inventory(slot.offset(n)),
                    slot => slot,
                };
                let node = ui::spawn(container, "item_box")?;
                item_boxes.push((slot, ItemBox::new(node)));
            }
        }

        let fire = (0..HEAT_STAGES)
            .map(|i| ui::get(&format!("furnace/fire/{i}")))
            .collect::<Option<_>>()?;
        let progress = (0..PROGRESS_STAGES)
            .map(|i| ui::get(&format!("furnace/progress/{i}")))
            .collect::<Option<_>>()?;

        Some(Self {
            item_boxes,
            held,
            fire,
            progress,
        })
    }
}

#[derive(Default)]
pub struct FurnaceInterface {
    nodes: Option<Nodes>,
}

impl FurnaceInterface {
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
            Some(Slot::Furnace(slot)) => {
                let action = state.furnace.click(&mut state.cursor, slot, pointer.button);
                if let Some(action) = action {
                    fmc::send_server_data(FurnaceUpdate::Action(action).to_message());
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

impl Interface for FurnaceInterface {
    fn changed(&self, state: &State) -> bool {
        state.furnace.changed() || state.inventory.changed() || state.cursor.changed()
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
                Slot::Furnace(slot) => &state.furnace[slot],
            };
            node.render(stack.displayed());
        }
        nodes.held.render(state.cursor.0.displayed());

        for (i, node) in nodes.fire.iter().enumerate() {
            ui::set_visible(*node, i < state.furnace.heat as usize);
        }
        for (i, node) in nodes.progress.iter().enumerate() {
            ui::set_visible(*node, i < state.furnace.progress as usize);
        }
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
