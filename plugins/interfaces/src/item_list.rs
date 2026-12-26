use std::collections::HashMap;

use fmc_client_api::{Key, MouseButton, ui};

use crate::{
    Config, State,
    interface::{Composable, Interface},
    items::{ItemId, draw_item},
};

const SLOT_COLOR: ui::Color = ui::Color::Srgba((0.718, 0.69, 0.675, 1.0));
const HOVER_COLOR: ui::Color = ui::Color::Srgba((0.92, 0.91, 0.90, 1.0));

pub struct ItemList {
    search: u64,
    query: String,
    nodes: Vec<u64>,
    node_items: HashMap<u64, ItemId>,
    on_click: fn(&mut State, Option<ItemId>, MouseButton),
}

impl ItemList {
    pub fn new(
        interface: &mut Interface,
        path: &str,
        on_click: fn(&mut State, Option<ItemId>, MouseButton),
    ) -> Self {
        let search = interface.get(&format!("{path}/search"));
        let container = interface.get(&format!("{path}/items"));

        let mut nodes = Vec::new();
        for _ in 0..30 {
            nodes.push(interface.spawn(container, "menu_item"));
        }

        Self {
            search,
            query: String::new(),
            nodes,
            node_items: HashMap::new(),
            on_click,
        }
    }
}

impl Composable for ItemList {
    fn changed(&self, _state: &State) -> bool {
        false
    }

    fn render(&mut self, _state: &State) {
        self.node_items.clear();

        let mut items = Config::items().filter(|item| {
            let name = &Config::item(*item).unwrap().name;
            name.to_lowercase().contains(&self.query)
        });
        for node in self.nodes.iter() {
            let item = items.next();
            draw_item(*node, item.map(|item| (item, 1)));
            if let Some(item) = item {
                self.node_items.insert(*node, item);
            }
        }
    }

    fn on_close(&mut self, _state: &mut State) {
        ui::set_text(self.search, "");
        for node in self.nodes.iter() {
            ui::set_color(*node, SLOT_COLOR);
        }
    }

    fn update(&mut self, state: &mut State) {
        if state.is_typing() {
            if state.keyboard.just_pressed(Key::Enter) {
                state.unfocus_textbox();
            }
        } else if state.keyboard.just_pressed(Key::T) || state.keyboard.just_pressed(Key::Slash) {
            ui::set_text(self.search, "");
            state.focus_textbox(self.search);
        }
    }

    fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        let node = event.node().unwrap();

        match event {
            ui::Event::Pressed(pointer) => {
                if node == self.search {
                    state.focus_textbox(self.search);
                } else {
                    let item = self.node_items.get(&node).copied();
                    state.unfocus_textbox();
                    (self.on_click)(state, item, pointer.button);
                }
            }
            ui::Event::Entered(_) => {
                if self.nodes.contains(&node) {
                    ui::set_color(node, HOVER_COLOR);
                }
            }
            ui::Event::Left(_) => {
                if self.nodes.contains(&node) {
                    ui::set_color(node, SLOT_COLOR);
                }
            }
            ui::Event::TextChanged(input) => {
                self.query = input.text.to_lowercase();
                self.render(state);
            }
            _ => (),
        }
    }
}
