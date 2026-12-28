use std::{any::TypeId, collections::HashMap};

use fmc_client_api::{input, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::State;

pub trait Composable: Send + Sync {
    fn changed(&self, state: &State) -> bool;
    fn render(&mut self, state: &State);
    fn on_insert(_interface: &mut Interface)
    where
        Self: Sized,
    {
    }
    fn on_open(&mut self, _state: &mut State) {}
    fn on_close(&mut self, _state: &mut State) {}
    fn update(&mut self, _state: &mut State) {}
    fn handle_ui_event(&mut self, _state: &mut State, _event: ui::Event) {}
}

pub struct Interface {
    name: &'static str,
    composables: Vec<Box<dyn Composable>>,
    node_to_composable: HashMap<u64, usize>,
    default_ui_handler: Option<(TypeId, usize)>,
    is_open: bool,
    pub captures_keyboard: bool,
}

impl Interface {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            composables: Vec::new(),
            node_to_composable: HashMap::new(),
            default_ui_handler: None,
            is_open: false,
            captures_keyboard: false,
        }
    }

    pub fn get(&mut self, path: &str) -> u64 {
        let Some(node) = ui::get(&format!("{}/{path}", self.name)) else {
            panic!("Interface node '{}/{path}' doesn't exist", self.name);
        };
        self.node_to_composable.insert(node, self.composables.len());
        node
    }

    pub fn spawn(&mut self, container: u64, template: &str) -> u64 {
        let Some(node) = ui::spawn(container, template) else {
            panic!(
                "Interface '{}' couldn't spawn template '{template}'",
                self.name
            );
        };
        self.node_to_composable.insert(node, self.composables.len());
        node
    }

    pub fn insert<C: Composable + 'static>(&mut self, composable: C) {
        self.composables.push(Box::new(composable));
        C::on_insert(self);
    }

    pub fn set_default_ui_handler<C: Composable + 'static>(&mut self, composable: C) {
        let type_id = TypeId::of::<C>();
        if let Some((current, _)) = self.default_ui_handler {
            assert!(
                current == type_id,
                "Interface '{}' already has a different default handler",
                self.name
            );
            return;
        }

        self.default_ui_handler = Some((type_id, self.composables.len()));
        self.insert(composable);
    }

    pub fn open(&mut self, state: &mut State) {
        self.render(state);
        self.is_open = true;
        if self.captures_keyboard {
            input::capture_keyboard(true);
        }
        for composable in self.composables.iter_mut() {
            composable.on_open(state);
        }
    }

    pub fn close(&mut self, state: &mut State) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        state.unfocus_textbox();
        if self.captures_keyboard {
            input::capture_keyboard(false);
        }
        for composable in self.composables.iter_mut() {
            composable.on_close(state);
        }
    }

    fn render(&mut self, state: &State) {
        for composable in self.composables.iter_mut() {
            composable.render(state);
        }
    }

    pub fn update(&mut self, state: &mut State) {
        if !self.is_open {
            return;
        }

        for composable in self.composables.iter_mut() {
            composable.update(state);
        }

        for composable in self.composables.iter_mut() {
            if composable.changed(state) {
                composable.render(state);
            }
        }
    }

    pub fn handle_ui_event(&mut self, state: &mut State, event: ui::Event) {
        if let Some(node) = event.node()
            && let Some(index) = self.node_to_composable.get(&node)
        {
            self.composables[*index].handle_ui_event(state, event);
        } else if let Some((_, index)) = self.default_ui_handler {
            // Handles any interaction that isn't with a node or with any node that doesn't have a
            // registered composable.
            self.composables[index].handle_ui_event(state, event);
        }
    }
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
