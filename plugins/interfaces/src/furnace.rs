use fmc_client_api::{self as fmc, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    InterfaceState, State,
    interface::{Composable, Interface},
    inventory::Inventory,
    item_boxes::{Allowed, InterfaceItemInteraction, ItemBoxes, ItemInterface},
    items::ItemStack,
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Furnace {
    Crucible,
    Fuel,
    Output,
    Inventory(Inventory),
}

impl From<Inventory> for Furnace {
    fn from(item_box: Inventory) -> Self {
        Self::Inventory(item_box)
    }
}

impl ItemInterface for Furnace {
    fn changed(state: &InterfaceState) -> bool {
        state.furnace.changed() || Inventory::changed(state)
    }

    fn stack(self, state: &InterfaceState) -> &ItemStack {
        match self {
            Self::Crucible => &state.furnace.crucible,
            Self::Fuel => &state.furnace.fuel,
            Self::Output => &state.furnace.output,
            Self::Inventory(item_box) => item_box.stack(state),
        }
    }

    fn stack_mut(self, state: &mut InterfaceState) -> &mut ItemStack {
        match self {
            Self::Crucible => &mut state.furnace.crucible,
            Self::Fuel => &mut state.furnace.fuel,
            Self::Output => &mut state.furnace.output,
            Self::Inventory(item_box) => item_box.stack_mut(state),
        }
    }

    fn send(interaction: InterfaceItemInteraction<Self>) {
        fmc::send_server_data(FurnaceUpdate::Action(interaction).to_message());
    }

    fn quick_place_rules(from: Option<Self>) -> Vec<Self> {
        match from {
            Some(Self::Inventory(Inventory::Hotbar(_) | Inventory::Storage(_))) => {
                vec![Self::Fuel, Self::Crucible]
            }
            Some(Self::Inventory(equipment)) => std::iter::once(Self::Crucible)
                .chain(
                    Inventory::quick_place_rules(Some(equipment))
                        .into_iter()
                        .map(Self::Inventory),
                )
                .collect(),
            Some(Self::Crucible | Self::Fuel | Self::Output) | None => {
                let hotbar = (0..9).map(Inventory::Hotbar);
                let storage = (0..27).map(Inventory::Storage);
                hotbar.chain(storage).map(Self::Inventory).collect()
            }
        }
    }

    fn allowed(self) -> Allowed {
        match self {
            Self::Crucible => Allowed::Everything,
            Self::Fuel => Allowed::Tag("fuel"),
            Self::Output => Allowed::Nothing,
            Self::Inventory(item_box) => item_box.allowed(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum FurnaceUpdate {
    Action(InterfaceItemInteraction<Furnace>),
    ItemStacks(Vec<(Furnace, ItemStack)>),
    Stages { heat: u8, progress: u8 },
}

impl PluginPacket for FurnaceUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("furnace");
}

#[derive(Default)]
pub struct FurnaceState {
    crucible: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    heat: u8,
    progress: u8,
}

impl FurnaceState {
    pub fn handle_update(&mut self, update: FurnaceUpdate) {
        match update {
            FurnaceUpdate::ItemStacks(stacks) => {
                for (item_box, stack) in stacks {
                    match item_box {
                        Furnace::Crucible => self.crucible = stack,
                        Furnace::Fuel => self.fuel = stack,
                        Furnace::Output => self.output = stack,
                        Furnace::Inventory(_) => (),
                    }
                }
            }
            FurnaceUpdate::Stages { heat, progress } => {
                self.heat = heat;
                self.progress = progress;
            }
            FurnaceUpdate::Action(_) => (),
        }
    }
}

struct FurnaceProgress {
    fire: Vec<u64>,
    progress: Vec<u64>,
}

impl Furnace {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("furnace");
        interface.captures_keyboard = true;
        Furnace::compose(&mut interface);
        Inventory::compose::<Furnace>(&mut interface);
        Inventory::compose_equipment::<Furnace>(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        let mut boxes = ItemBoxes::new();
        for (path, item_box) in [
            ("crucible", Furnace::Crucible),
            ("fuel", Furnace::Fuel),
            ("output", Furnace::Output),
        ] {
            let container = interface.get(path);
            boxes.spawn(interface, container, item_box);
        }

        interface.insert(boxes);

        let mut fire = Vec::new();
        for i in 0..12 {
            fire.push(interface.get(&format!("fire/{i}")));
        }

        let mut progress = Vec::new();
        for i in 0..16 {
            progress.push(interface.get(&format!("progress/{i}")));
        }

        interface.insert(FurnaceProgress { fire, progress });
    }
}

impl Composable for FurnaceProgress {
    fn changed(&self, state: &State) -> bool {
        state.interfaces.furnace.changed()
    }

    fn render(&mut self, state: &State) {
        let furnace = &state.interfaces.furnace;
        for (i, node) in self.fire.iter().enumerate() {
            ui::set_visible(*node, i < furnace.heat as usize);
        }
        for (i, node) in self.progress.iter().enumerate() {
            ui::set_visible(*node, i < furnace.progress as usize);
        }
    }
}
