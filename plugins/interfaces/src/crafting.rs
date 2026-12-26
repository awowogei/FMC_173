use std::marker::PhantomData;

use fmc_client_api::{Key, MouseButton, ui};
use serde::{Deserialize, Serialize};

use crate::{
    InterfaceState, State,
    interface::{Composable, Interface},
    item_boxes::{HOVER_COLOR, ItemInterface, NO_COLOR, quick_place, quick_place_room},
    items::{ItemStack, draw_item},
};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Craftable {
    pub stack: ItemStack,
    max_craft: u32,
}

impl Craftable {
    pub fn craft(&mut self) -> ItemStack {
        let crafted = self.stack.clone();
        self.max_craft -= self.stack.size();
        if self.max_craft < self.stack.size() {
            *self = Self::default();
        }
        crafted
    }
}

pub trait Crafting: ItemInterface {
    fn craftable(state: &InterfaceState) -> &Craftable;
    fn craftable_mut(state: &mut InterfaceState) -> &mut Craftable;
    fn handle_craft(count: u32);
}

pub struct CraftingOutput<T> {
    node: u64,
    item_node: u64,
    crafting: PhantomData<T>,
}

impl<T: Crafting> CraftingOutput<T> {
    pub fn new(interface: &mut Interface, path: &str) -> Self {
        let container = interface.get(path);
        let node = interface.spawn(container, "item_box");
        Self {
            node,
            item_node: ui::find(node, "item").unwrap(),
            crafting: PhantomData,
        }
    }

    fn quick_craft(&self, state: &mut State) {
        let output = &T::craftable(&state.interfaces).stack;
        let per_craft = output.size();
        let room = quick_place_room::<T>(&state.interfaces, None, output);

        let mut crafted = 0;
        while crafted + per_craft <= room
            && let Some(count) = state.cursor.craft(T::craftable_mut(&mut state.interfaces))
        {
            crafted += count;
        }

        if crafted > 0 {
            T::handle_craft(crafted);
            quick_place::<T>(state, None);
        }
    }
}

impl<T: Crafting> Composable for CraftingOutput<T> {
    fn changed(&self, state: &State) -> bool {
        T::changed(&state.interfaces)
    }

    fn render(&mut self, state: &State) {
        let craftable = T::craftable(&state.interfaces);
        draw_item(self.item_node, craftable.stack.displayed());
    }

    fn on_close(&mut self, _state: &mut State) {
        ui::set_color(self.item_node, NO_COLOR);
    }

    fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        match event {
            ui::Event::Pressed(pointer) => {
                if pointer.button == MouseButton::Left
                    && state.keyboard.pressed(Key::Shift)
                    && state.cursor.stack.is_empty()
                {
                    self.quick_craft(state);
                    return;
                }

                let craftable = T::craftable_mut(&mut state.interfaces);
                if let Some(count) = state.cursor.craft(craftable) {
                    T::handle_craft(count);
                }
            }
            ui::Event::Entered(target) => {
                if target.node == self.node {
                    ui::set_color(self.item_node, HOVER_COLOR);
                }
            }
            ui::Event::Left(target) => {
                if target.node == self.node {
                    ui::set_color(self.item_node, NO_COLOR);
                }
            }
            _ => (),
        }
    }
}
