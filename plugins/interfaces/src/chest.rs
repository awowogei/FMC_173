use fmc_client_api::{self as fmc, prelude::*};
use serde::{Deserialize, Serialize};

use crate::{
    InterfaceState,
    interface::Interface,
    inventory::Inventory,
    item_boxes::{Allowed, InterfaceItemInteraction, ItemBoxes, ItemInterface},
    items::ItemStack,
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chest {
    Storage(u8),
    Inventory(Inventory),
}

impl From<Inventory> for Chest {
    fn from(item_box: Inventory) -> Self {
        Self::Inventory(item_box)
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ChestUpdate {
    Action(InterfaceItemInteraction<Chest>),
    ItemStacks(Vec<(Chest, ItemStack)>),
}

impl PluginPacket for ChestUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("chest");
}

impl ItemInterface for Chest {
    fn changed(state: &InterfaceState) -> bool {
        state.chest.changed() || Inventory::changed(state)
    }

    fn stack(self, state: &InterfaceState) -> &ItemStack {
        match self {
            Self::Storage(i) => &state.chest.storage[i as usize],
            Self::Inventory(item_box) => item_box.stack(state),
        }
    }

    fn stack_mut(self, state: &mut InterfaceState) -> &mut ItemStack {
        match self {
            Self::Storage(i) => &mut state.chest.storage[i as usize],
            Self::Inventory(item_box) => item_box.stack_mut(state),
        }
    }

    fn send(interaction: InterfaceItemInteraction<Self>) {
        fmc::send_server_data(ChestUpdate::Action(interaction).to_message());
    }

    fn quick_place_rules(from: Option<Self>) -> Vec<Self> {
        match from {
            Some(Self::Inventory(_)) => (0..27).map(Self::Storage).collect(),
            Some(Self::Storage(_)) | None => {
                let hotbar = (0..9).map(Inventory::Hotbar);
                let storage = (0..27).map(Inventory::Storage);
                hotbar.chain(storage).map(Self::Inventory).collect()
            }
        }
    }

    fn allowed(self) -> Allowed {
        match self {
            Self::Storage(_) => Allowed::Everything,
            Self::Inventory(item_box) => item_box.allowed(),
        }
    }
}

#[derive(Default)]
pub struct ChestState {
    storage: [ItemStack; 27],
}

impl ChestState {
    pub fn handle_update(&mut self, update: ChestUpdate) {
        match update {
            ChestUpdate::ItemStacks(stacks) => {
                for (item_box, stack) in stacks {
                    if let Chest::Storage(i) = item_box {
                        self.storage[i as usize] = stack;
                    }
                }
            }
            ChestUpdate::Action(_) => (),
        }
    }
}

impl Chest {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("chest");
        interface.captures_keyboard = true;
        Chest::compose(&mut interface);
        Inventory::compose::<Chest>(&mut interface);
        Inventory::compose_equipment::<Chest>(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        let container = interface.get("chest");

        let mut boxes = ItemBoxes::new();
        for i in 0..27 {
            boxes.spawn(interface, container, Chest::Storage(i));
        }

        interface.insert(boxes);
    }
}
