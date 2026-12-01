use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    items::{CraftingOutput, Item, ItemConfigs, ItemId, ItemStack},
};

pub trait Interface {
    fn changed(&self, state: &State) -> bool;
    fn render(&mut self, state: &State);
    fn update(&mut self, _state: &mut State) {}
    fn handle_ui_event(&mut self, _state: &mut State, _event: ui::Event) {}
}

#[derive(Serialize, Deserialize, Debug)]
pub enum InterfaceVisibility {
    Open(String),
    Close(String),
}

impl PluginPacket for InterfaceVisibility {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("visibility");
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub enum InterfaceItemInteraction<S> {
    Take { slot: S, count: u32 },
    Place { slot: S, count: u32 },
}

impl<S> InterfaceItemInteraction<S> {
    pub fn from_click(slot: S, button: MouseButton, cursor: &Cursor) -> Option<Self> {
        let count = match button {
            MouseButton::Left => u32::MAX,
            MouseButton::Right => 1,
            MouseButton::Middle => return None,
        };

        if cursor.0.is_empty() {
            Some(Self::Take { slot, count })
        } else {
            Some(Self::Place { slot, count })
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Allowed {
    Everything,
    Tag(&'static str),
    Nothing,
}

impl Allowed {
    pub fn allows(&self, item: &Item) -> bool {
        match self {
            Self::Everything => true,
            Self::Tag(tag) => item.has_tag(tag),
            Self::Nothing => false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DropCursor(pub u32);

impl PluginPacket for DropCursor {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("cursor");
}

#[derive(Default)]
pub struct Cursor(pub ItemStack);

impl Cursor {
    pub fn take(&mut self, stack: &mut ItemStack, count: u32) -> bool {
        let before = self.0.size();
        stack.put(&mut self.0, count);
        self.0.size() != before
    }

    pub fn place(&mut self, stack: &mut ItemStack, allowed: Allowed, count: u32) -> bool {
        let Some(item) = self.0.item() else {
            return false;
        };

        if !allowed.allows(item) {
            return false;
        }

        if stack.is_empty() || stack.item() == Some(item) {
            let before = self.0.size();
            self.0.put(stack, count);
            self.0.size() != before
        } else {
            std::mem::swap(&mut self.0, stack);
            true
        }
    }

    pub fn drop(&mut self, count: u32) -> bool {
        let dropped = self.0.take(count);
        if dropped.is_empty() {
            return false;
        }
        fmc::send_server_data(DropCursor(dropped.size()).to_message());
        true
    }

    pub fn take_output(&mut self, output: &mut CraftingOutput) -> Option<u32> {
        if output.stack.is_empty() || !self.0.can_hold(&output.stack) {
            return None;
        }
        let mut crafted = output.craft();
        let count = crafted.size();
        crafted.put(&mut self.0, count);
        Some(count)
    }
}

pub struct ItemBox {
    pub node: u64,
    displayed: Option<(ItemId, u32)>,
}

impl ItemBox {
    pub fn new(node: u64) -> Self {
        Self {
            node,
            displayed: None,
        }
    }

    pub fn follow_mouse(&self) {
        let Some(position) = fmc::get_mouse().position else {
            return;
        };
        ui::set_transform(
            self.node,
            ui::NodeTransform {
                translation: position - Vec2::splat(8.0),
                scale: Vec2::ONE,
                rotation: 0.0,
            },
        );
    }

    pub fn render(&mut self, displayed: Option<(ItemId, u32)>) {
        if self.displayed == displayed {
            return;
        }

        let count = ui::find(self.node, "count");
        let config = displayed.and_then(|(item, size)| Some((ItemConfigs::get(item)?, size)));

        match config {
            Some((config, size)) => {
                ui::set_image(self.node, Some(&format!("items/{}", config.image)));
                if let Some(count) = count {
                    let text = if size > 1 {
                        size.to_string()
                    } else {
                        String::new()
                    };
                    ui::set_text(count, &text);
                }
                self.displayed = displayed;
            }
            None => {
                ui::set_image(self.node, None);
                if let Some(count) = count {
                    ui::set_text(count, "");
                }
                self.displayed = None;
            }
        }
    }
}
