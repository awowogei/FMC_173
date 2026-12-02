use fmc_client_api::{self as fmc, Key, prelude::*, ui};

use crate::{
    State,
    interface::{Interface, ItemBox},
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

#[derive(Default)]
pub struct HotbarInterface {
    nodes: Option<Vec<ItemBox>>,
    equip: Option<u64>,
}

impl HotbarInterface {
    fn spawn() -> Option<Vec<ItemBox>> {
        let container = ui::get("hotbar/items")?;
        (0..9)
            .map(|_| Some(ItemBox::new(ui::spawn(container, "item_box")?)))
            .collect()
    }
}

impl Interface for HotbarInterface {
    fn changed(&self, state: &State) -> bool {
        state.inventory.changed()
    }

    fn render(&mut self, state: &State) {
        if self.nodes.is_none() {
            self.nodes = Self::spawn();
        }
        if self.equip.is_none() {
            self.equip = ui::get("hotbar/items/equipped");
        }

        if let Some(nodes) = &mut self.nodes {
            for (index, (node, stack)) in nodes
                .iter_mut()
                .zip(&state.inventory.hotbar)
                .enumerate()
            {
                node.render(stack.displayed());
                let y = if index == state.inventory.equipped() {
                    -0.5
                } else {
                    0.0
                };
                ui::set_transform(
                    node.node,
                    ui::NodeTransform {
                        translation: Vec2::new(0.0, y),
                        scale: Vec2::ONE,
                        rotation: 0.0,
                    },
                );
            }
        }

        if let Some(equip) = self.equip {
            ui::set_transform(
                equip,
                ui::NodeTransform {
                    translation: Vec2::new(19.0 * state.inventory.equipped() as f32, 0.0),
                    scale: Vec2::ONE,
                    rotation: 0.0,
                },
            );
        }
    }

    fn update(&mut self, state: &mut State) {
        let keyboard = fmc::get_keyboard();
        for (index, key) in KEYS.into_iter().enumerate() {
            if keyboard.just_pressed(key) {
                state.inventory.equip(index);
            }
        }

        let scroll = fmc::get_mouse().scroll.y;
        if scroll != 0.0 {
            let step = if scroll > 0.0 { -1 } else { 1 };
            let index = (state.inventory.equipped() as i32 + step).rem_euclid(9);
            state.inventory.equip(index as usize);
        }
    }
}
