use std::collections::HashMap;

use fmc_client_api::{Key, Mouse, MouseButton, ui};
use serde::{Deserialize, Serialize};

use crate::{
    InterfaceState, State,
    cursor::Cursor,
    interface::{Composable, Interface},
    items::{Item, ItemId, ItemStack, draw_item},
};

pub const HOVER_COLOR: ui::Color = ui::Color::Srgba((1.0, 1.0, 1.0, 0.15));
pub const NO_COLOR: ui::Color = ui::Color::Srgba((0.0, 0.0, 0.0, 0.0));

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub enum InterfaceItemInteraction<T> {
    Take { item_box: T, count: u32 },
    Place { item_box: T, count: u32 },
    Drop { count: u32 },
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

pub trait ItemInterface: Copy + Send + Sync + 'static {
    fn changed(state: &InterfaceState) -> bool;
    fn stack(self, state: &InterfaceState) -> &ItemStack;
    fn stack_mut(self, state: &mut InterfaceState) -> &mut ItemStack;
    fn send(interaction: InterfaceItemInteraction<Self>);
    fn quick_place_rules(from: Option<Self>) -> Vec<Self>;

    fn allowed(self) -> Allowed {
        Allowed::Everything
    }

    fn take(self, state: &mut State, count: u32) -> bool {
        let stack = self.stack_mut(&mut state.interfaces);
        if !state.cursor.take(stack, count) {
            return false;
        }
        Self::send(InterfaceItemInteraction::Take {
            item_box: self,
            count,
        });
        true
    }

    fn place(self, state: &mut State, count: u32) {
        let stack = self.stack_mut(&mut state.interfaces);
        if state.cursor.place(stack, self.allowed(), count) {
            Self::send(InterfaceItemInteraction::Place {
                item_box: self,
                count,
            });
        }
    }

    fn drop_cursor(state: &mut State, count: u32) {
        let dropped = state.cursor.stack.take(count);
        if !dropped.is_empty() {
            Self::send(InterfaceItemInteraction::Drop {
                count: dropped.size(),
            });
        }
    }

    fn return_cursor(state: &mut State) {
        quick_place::<Self>(state, None);
        Self::drop_cursor(state, u32::MAX);
    }
}

pub fn quick_place_room<T: ItemInterface>(
    state: &InterfaceState,
    from: Option<T>,
    stack: &ItemStack,
) -> u32 {
    let Some(item) = stack.item() else {
        return 0;
    };

    let mut room = 0;
    for item_box in T::quick_place_rules(from) {
        let target = item_box.stack(state);
        if !item_box.allowed().allows(item) {
            continue;
        }
        if target.is_empty() {
            room += stack.size() + stack.remaining_capacity();
        } else if target.item() == Some(item) {
            room += target.remaining_capacity();
        }
    }
    room
}

pub fn quick_place<T: ItemInterface>(state: &mut State, from: Option<T>) {
    let item_boxes = T::quick_place_rules(from);

    for fill_empty in [false, true] {
        for item_box in item_boxes.iter().copied() {
            let stack = item_box.stack(&state.interfaces);
            let accepts = if fill_empty {
                stack.is_empty()
            } else {
                stack.item() == state.cursor.stack.item()
            };
            if accepts {
                item_box.place(state, state.cursor.stack.size());
            }
        }
    }
}

#[derive(Default)]
pub struct ItemBoxSplit {
    button: Option<MouseButton>,
    share: u32,
    boxes: HashMap<u64, u32>,
}

impl ItemBoxSplit {
    fn start(&mut self, button: MouseButton) {
        self.clear();
        self.button = Some(button);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_active(&self) -> bool {
        self.button.is_some()
    }

    pub fn is_cancelled(&self, mouse: &Mouse) -> bool {
        match self.button {
            Some(MouseButton::Left) => mouse.just_pressed(MouseButton::Right),
            Some(_) => mouse.just_pressed(MouseButton::Left),
            None => false,
        }
    }

    pub fn is_finished(&self, mouse: &Mouse) -> bool {
        match self.button {
            Some(button) => !mouse.pressed(button),
            None => false,
        }
    }

    fn add(&mut self, node: u64, stack: &ItemStack, allowed: Allowed, held: &ItemStack) {
        let Some(button) = self.button else {
            return;
        };
        let Some(item) = held.item() else {
            return;
        };

        let room = if stack.is_empty() {
            u32::MAX
        } else if stack.item() == Some(item) {
            stack.remaining_capacity()
        } else {
            0
        };

        if room == 0 || !allowed.allows(item) || self.boxes.len() as u32 >= held.size() {
            return;
        }

        self.boxes.insert(node, room);
        if button == MouseButton::Left {
            self.share = held.size() / self.boxes.len() as u32;
        } else {
            self.share = 1;
        }
    }

    fn remove(&mut self, node: u64) -> Option<u32> {
        let room = self.boxes.remove(&node)?;
        Some(self.share.min(room))
    }

    fn count(&self, node: u64) -> Option<u32> {
        let room = self.boxes.get(&node)?;
        Some(self.share.min(*room))
    }

    pub fn total(&self) -> u32 {
        let mut total = 0;
        for room in self.boxes.values() {
            total += self.share.min(*room);
        }
        total
    }
}

struct Slot<T> {
    item_box: T,
    node: u64,
    item_node: u64,
    displayed: Option<(ItemId, u32)>,
}

pub struct ItemBoxes<T> {
    slots: Vec<Slot<T>>,
    interactive: bool,
    last_click: Option<(u64, f64)>,
}

impl<T: ItemInterface> ItemBoxes<T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            interactive: true,
            last_click: None,
        }
    }

    pub fn display() -> Self {
        Self {
            slots: Vec::new(),
            interactive: false,
            last_click: None,
        }
    }

    pub fn spawn(&mut self, interface: &mut Interface, container: u64, item_box: T) -> u64 {
        let node = interface.spawn(container, "item_box");
        self.slots.push(Slot {
            item_box,
            node,
            item_node: ui::find(node, "item").unwrap(),
            displayed: None,
        });
        node
    }

    fn slot(&self, node: u64) -> Option<&Slot<T>> {
        self.slots.iter().find(|slot| slot.node == node)
    }

    fn try_collect(&mut self, state: &mut State, node: u64, button: MouseButton) -> bool {
        const DOUBLE_CLICK_TIME: f64 = 0.2;

        let last_click = self.last_click.take();
        if button != MouseButton::Left {
            return false;
        }

        let is_double_click = last_click.is_some_and(|(last_node, time)| {
            last_node == node && state.time - time < DOUBLE_CLICK_TIME
        });
        if !is_double_click {
            self.last_click = Some((node, state.time));
            return false;
        }

        let Some(clicked) = self.slot(node) else {
            return false;
        };

        let stack = clicked.item_box.stack(&state.interfaces);
        let held = &state.cursor.stack;
        if stack.is_empty() && held.is_empty() {
            return false;
        }
        if !stack.is_empty() && !held.is_empty() && stack.item() != held.item() {
            return false;
        }

        for slot in std::iter::once(clicked).chain(self.slots.iter()) {
            slot.item_box.take(state, u32::MAX);
        }

        true
    }

    fn quick_move(&self, state: &mut State, node: u64) {
        let Some(slot) = self.slot(node) else {
            return;
        };

        let item_box = slot.item_box;
        let stack = item_box.stack(&state.interfaces);
        let count = quick_place_room(&state.interfaces, Some(item_box), stack);
        if item_box.take(state, count) {
            quick_place(state, Some(item_box));
        }
    }

    fn interact(&self, state: &mut State, node: u64, button: MouseButton) {
        let Some(slot) = self.slot(node) else {
            return;
        };
        if button == MouseButton::Middle {
            return;
        }

        let item_box = slot.item_box;
        let stack = item_box.stack(&state.interfaces);
        let held = &state.cursor.stack;

        if held.is_empty() {
            let count = if button == MouseButton::Left {
                u32::MAX
            } else {
                stack.size().div_ceil(2)
            };
            item_box.take(state, count);
        } else if stack.is_empty() || stack.item() == held.item() {
            let split = &mut state.item_box_split;
            split.start(button);
            split.add(node, stack, item_box.allowed(), held);
        } else {
            item_box.place(state, u32::MAX);
        }
    }
}

impl<T: ItemInterface> Composable for ItemBoxes<T> {
    fn on_insert(interface: &mut Interface) {
        interface.set_default_ui_handler(Cursor::<T>::new());
    }

    fn changed(&self, state: &State) -> bool {
        T::changed(&state.interfaces) || state.item_box_split.changed()
    }

    fn render(&mut self, state: &State) {
        for slot in self.slots.iter_mut() {
            let stack = slot.item_box.stack(&state.interfaces);
            let item = if let Some(count) = state.item_box_split.count(slot.node)
                && let Some(held) = state.cursor.stack.item()
            {
                Some((held.id, stack.size() + count))
            } else {
                stack.displayed()
            };
            if slot.displayed != item {
                draw_item(slot.item_node, item);
                slot.displayed = item;
            }
        }
    }

    fn update(&mut self, state: &mut State) {
        if !state.item_box_split.is_finished(&state.mouse) {
            return;
        }

        for slot in self.slots.iter() {
            let Some(count) = state.item_box_split.remove(slot.node) else {
                continue;
            };

            let stack = slot.item_box.stack(&state.interfaces);
            if stack.is_empty() || stack.item() == state.cursor.stack.item() {
                slot.item_box.place(state, count);
            }
        }
    }

    fn on_close(&mut self, _state: &mut State) {
        for slot in self.slots.iter() {
            ui::set_color(slot.item_node, NO_COLOR);
        }
    }

    fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        if !self.interactive {
            return;
        }

        match &event {
            ui::Event::Pressed(pointer) => {
                // Unfocus any "search", so you can exit the interface with "e" after finding the
                // item you want instead of having to reach for escape.
                state.unfocus_textbox();

                let node = event.node().unwrap();

                if pointer.button == MouseButton::Left
                    && state.keyboard.pressed(Key::Shift)
                    && state.cursor.stack.is_empty()
                {
                    self.quick_move(state, node);
                    return;
                }

                // Double left click handler
                if self.try_collect(state, node, pointer.button) {
                    return;
                }

                self.interact(state, node, pointer.button);
            }
            ui::Event::Entered(target) => {
                if let Some(slot) = self.slot(target.node) {
                    ui::set_color(slot.item_node, HOVER_COLOR);

                    if state.item_box_split.is_active() {
                        let stack = slot.item_box.stack(&state.interfaces);
                        let allowed = slot.item_box.allowed();
                        let held = &state.cursor.stack;
                        state.item_box_split.add(target.node, stack, allowed, held);
                    }
                }
            }
            ui::Event::Left(target) => {
                if let Some(slot) = self.slot(target.node) {
                    ui::set_color(slot.item_node, NO_COLOR);
                }
            }
            _ => (),
        }
    }
}
