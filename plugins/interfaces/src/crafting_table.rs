use fmc_client_api::{self as fmc, prelude::*};
use serde::{Deserialize, Serialize};

use crate::{
    InterfaceState,
    crafting::{Craftable, Crafting, CraftingOutput},
    interface::Interface,
    inventory::Inventory,
    item_boxes::{Allowed, InterfaceItemInteraction, ItemBoxes, ItemInterface},
    items::ItemStack,
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum CraftingTable {
    Input(u8),
    Inventory(Inventory),
}

impl From<Inventory> for CraftingTable {
    fn from(item_box: Inventory) -> Self {
        Self::Inventory(item_box)
    }
}

impl ItemInterface for CraftingTable {
    fn changed(state: &InterfaceState) -> bool {
        state.crafting_table.changed() || Inventory::changed(state)
    }

    fn stack(self, state: &InterfaceState) -> &ItemStack {
        match self {
            Self::Input(i) => &state.crafting_table.input[i as usize],
            Self::Inventory(item_box) => item_box.stack(state),
        }
    }

    fn stack_mut(self, state: &mut InterfaceState) -> &mut ItemStack {
        match self {
            Self::Input(i) => &mut state.crafting_table.input[i as usize],
            Self::Inventory(item_box) => item_box.stack_mut(state),
        }
    }

    fn send(interaction: InterfaceItemInteraction<Self>) {
        fmc::send_server_data(CraftingTableUpdate::Action(interaction).to_message());
    }

    fn quick_place_rules(from: Option<Self>) -> Vec<Self> {
        match from {
            // hotbar/inventory goes to crafting table input
            Some(Self::Inventory(Inventory::Hotbar(_) | Inventory::Storage(_))) => {
                (0..9).map(Self::Input).collect()
            }
            // Equipment goes to the inventory
            Some(Self::Inventory(equipment)) => Inventory::quick_place_rules(Some(equipment))
                .into_iter()
                .map(Self::Inventory)
                .collect(),
            Some(Self::Input(_)) | None => {
                let hotbar = (0..9).map(Inventory::Hotbar);
                let storage = (0..27).map(Inventory::Storage);
                hotbar.chain(storage).map(Self::Inventory).collect()
            }
        }
    }

    fn allowed(self) -> Allowed {
        match self {
            Self::Input(_) => Allowed::Everything,
            Self::Inventory(item_box) => item_box.allowed(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum CraftingTableUpdate {
    Action(InterfaceItemInteraction<CraftingTable>),
    ItemStacks {
        stacks: Vec<(CraftingTable, ItemStack)>,
        craftable: Craftable,
    },
    Craft(u32),
}

impl PluginPacket for CraftingTableUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("crafting_table");
}

#[derive(Default)]
pub struct CraftingTableState {
    input: [ItemStack; 9],
    craftable: Craftable,
}

impl CraftingTableState {
    pub fn handle_update(&mut self, update: CraftingTableUpdate) {
        match update {
            CraftingTableUpdate::ItemStacks { stacks, craftable } => {
                for (item_box, stack) in stacks {
                    if let CraftingTable::Input(i) = item_box {
                        self.input[i as usize] = stack;
                    }
                }
                self.craftable = craftable;
            }
            CraftingTableUpdate::Action(_) | CraftingTableUpdate::Craft(_) => (),
        }
    }
}

impl Crafting for CraftingTable {
    fn craftable(state: &InterfaceState) -> &Craftable {
        &state.crafting_table.craftable
    }

    fn craftable_mut(state: &mut InterfaceState) -> &mut Craftable {
        &mut state.crafting_table.craftable
    }

    fn handle_craft(count: u32) {
        fmc::send_server_data(CraftingTableUpdate::Craft(count).to_message());
    }
}

impl CraftingTable {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("crafting_table");
        interface.captures_keyboard = true;
        CraftingTable::compose(&mut interface);
        Inventory::compose::<CraftingTable>(&mut interface);
        Inventory::compose_equipment::<CraftingTable>(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        let container = interface.get("input");

        let mut boxes = ItemBoxes::new();
        for i in 0..9 {
            boxes.spawn(interface, container, CraftingTable::Input(i));
        }

        interface.insert(boxes);

        let output = CraftingOutput::<CraftingTable>::new(interface, "output");
        interface.insert(output);
    }
}
