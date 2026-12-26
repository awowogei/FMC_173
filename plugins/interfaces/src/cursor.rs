use fmc_client_api::{self as fmc, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    crafting::Craftable,
    interface::{Composable, Interface},
    item_boxes::Allowed,
    items::{ItemId, ItemStack, draw_item},
};

#[derive(Serialize, Deserialize, Debug)]
pub struct DropCursor(pub u32);

impl PluginPacket for DropCursor {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("cursor");
}

#[derive(Default)]
pub struct Cursor {
    pub stack: ItemStack,
}

impl Cursor {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("cursor");
        let node = interface.get("stack");
        interface.insert(CursorItem {
            node,
            displayed: None,
        });
        interface
    }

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

    pub fn drop(&mut self, count: u32) {
        let dropped = self.stack.take(count);
        if !dropped.is_empty() {
            fmc::send_server_data(DropCursor(dropped.size()).to_message());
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

struct CursorItem {
    node: u64,
    displayed: Option<(ItemId, u32)>,
}

impl CursorItem {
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

impl Composable for CursorItem {
    fn changed(&self, state: &State) -> bool {
        self.displayed != Self::remaining(state)
    }

    fn render(&mut self, state: &State) {
        self.displayed = Self::remaining(state);
        draw_item(self.node, self.displayed);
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
}
