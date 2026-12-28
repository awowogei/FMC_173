use fmc_client_api::{Key, prelude::*, ui};

use crate::{
    State,
    health::Health,
    interface::{Composable, Interface},
    inventory::Inventory,
    item_boxes::{ItemBoxes, ItemInterface},
};

const KEYS: [Key; 9] = [
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
];

pub struct Hotbar {
    nodes: Vec<u64>,
    equipped: u64,
}

impl Hotbar {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("hotbar");
        Health::compose(&mut interface);
        Hotbar::compose(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        let container = interface.get("items");

        let mut boxes = ItemBoxes::display();
        let mut nodes = Vec::new();
        for i in 0..9 {
            nodes.push(boxes.spawn(interface, container, Inventory::Hotbar(i)));
        }

        interface.insert(boxes);

        let equipped = interface.get("items/equipped");
        interface.insert(Self { nodes, equipped });
    }
}

impl Composable for Hotbar {
    fn changed(&self, state: &State) -> bool {
        state.interfaces.inventory.changed()
    }

    fn render(&mut self, state: &State) {
        for (index, node) in self.nodes.iter().enumerate() {
            let y = if index == state.interfaces.inventory.equipped() {
                -0.5
            } else {
                0.0
            };
            ui::set_transform(
                *node,
                ui::NodeTransform {
                    translation: Vec2::new(0.0, y),
                    scale: Vec2::ONE,
                    rotation: 0.0,
                },
            );
        }

        ui::set_transform(
            self.equipped,
            ui::NodeTransform {
                translation: Vec2::new(19.0 * state.interfaces.inventory.equipped() as f32, 0.0),
                scale: Vec2::ONE,
                rotation: 0.0,
            },
        );
    }

    fn update(&mut self, state: &mut State) {
        for (index, key) in KEYS.into_iter().enumerate() {
            if state.keyboard.just_pressed(key) {
                state.interfaces.inventory.equip(index);
            }
        }

        let scroll = state.mouse.scroll.y;
        if scroll != 0.0 {
            let step = if scroll > 0.0 { -1 } else { 1 };
            let index = (state.interfaces.inventory.equipped() as i32 + step).rem_euclid(9);
            state.interfaces.inventory.equip(index as usize);
        }

        if state.keyboard.just_pressed(Key::Q) {
            let equipped = Inventory::Hotbar(state.interfaces.inventory.equipped() as u8);
            if equipped.take(state, 1) {
                Inventory::drop_cursor(state, 1);
            }
        }
    }
}
