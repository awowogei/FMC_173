use fmc_client_api::{self as fmc, Key, ui};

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
}

impl HotbarInterface {
    fn spawn() -> Option<Vec<ItemBox>> {
        let container = ui::get("hotbar/hotbar")?;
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
        let Some(nodes) = &mut self.nodes else {
            return;
        };

        for (node, stack) in nodes.iter_mut().zip(&state.inventory.hotbar) {
            node.render(stack.displayed());
        }
    }

    fn update(&mut self, state: &mut State) {
        let keyboard = fmc::get_keyboard();
        for (index, key) in KEYS.into_iter().enumerate() {
            if keyboard.just_pressed(key) {
                state.inventory.equip(index as u8);
            }
        }
    }
}
