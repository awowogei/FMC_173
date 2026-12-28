use std::marker::PhantomData;

use fmc_client_api::{MouseButton, prelude::*, ui};

use crate::{
    State,
    crafting::Craftable,
    interface::Composable,
    item_boxes::{Allowed, ItemInterface},
    items::{ItemId, ItemStack, draw_item},
};

#[derive(Default)]
pub struct CursorState {
    pub stack: ItemStack,
}

impl CursorState {
    pub fn take(&mut self, stack: &mut ItemStack, count: u32) -> bool {
        let before = self.stack.size();
        stack.put(&mut self.stack, count);
        self.stack.size() != before
    }

    pub fn place(&mut self, stack: &mut ItemStack, allowed: Allowed, count: u32) -> bool {
        let Some(item) = self.stack.item() else {
            return false;
        };

        if !allowed.allows(item) {
            return false;
        }

        if stack.is_empty() || stack.item() == Some(item) {
            let before = self.stack.size();
            self.stack.put(stack, count);
            self.stack.size() != before
        } else {
            std::mem::swap(&mut self.stack, stack);
            true
        }
    }

    pub fn craft(&mut self, craftable: &mut Craftable) -> Option<u32> {
        if craftable.stack.is_empty() || !self.stack.can_hold(&craftable.stack) {
            return None;
        }
        let mut crafted = craftable.craft();
        let count = crafted.size();
        crafted.put(&mut self.stack, count);
        Some(count)
    }
}

pub struct Cursor<T> {
    node: u64,
    displayed: Option<(ItemId, u32)>,
    item_interface: PhantomData<T>,
}

impl<T: ItemInterface> Cursor<T> {
    pub fn new() -> Self {
        Self {
            node: ui::get("cursor/stack").expect("Interface node 'cursor/stack' doesn't exist"),
            displayed: None,
            item_interface: PhantomData,
        }
    }

    fn remaining(state: &State) -> Option<(ItemId, u32)> {
        let stack = &state.cursor.stack;
        let item = stack.item()?;
        let size = stack.size().saturating_sub(state.item_box_split.total());
        if size == 0 {
            return None;
        }
        Some((item.id, size))
    }
}

impl<T: ItemInterface> Composable for Cursor<T> {
    fn changed(&self, state: &State) -> bool {
        self.displayed != Self::remaining(state)
    }

    fn render(&mut self, state: &State) {
        self.displayed = Self::remaining(state);
        draw_item(self.node, self.displayed);
    }

    fn on_close(&mut self, state: &mut State) {
        T::return_cursor(state);
        self.render(state);
    }

    fn update(&mut self, state: &mut State) {
        if !state.cursor.stack.is_empty()
            && let Some(position) = state.mouse.position
        {
            ui::set_transform(
                self.node,
                ui::NodeTransform {
                    translation: position - Vec2::splat(8.0),
                    scale: Vec2::ONE,
                    rotation: 0.0,
                },
            );
        }
    }

    fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        if let ui::Event::Pressed(pointer) = event {
            match pointer.button {
                MouseButton::Left => T::drop_cursor(state, u32::MAX),
                MouseButton::Right => T::drop_cursor(state, 1),
                MouseButton::Middle => (),
            }
        }
    }
}
