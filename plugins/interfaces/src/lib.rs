mod chat;
mod chest;
mod crafting_table;
mod death;
mod furnace;
mod hand;
mod health;
mod hotbar;
mod interface;
mod inventory;
mod items;
mod change_detection;

use std::{collections::HashMap, sync::OnceLock};

use fmc_client_api::{self as fmc, Key, prelude::*, ui};
use serde::Deserialize;

use crate::{
    chat::{Chat, ChatUpdate},
    chest::{Chest, ChestInterface, ChestUpdate},
    crafting_table::{CraftingTable, CraftingTableInterface, CraftingTableUpdate},
    furnace::{Furnace, FurnaceInterface, FurnaceUpdate},
    hand::Hand,
    health::{Health, HealthUpdate},
    hotbar::HotbarInterface,
    interface::{Cursor, Interface, InterfaceVisibility},
    inventory::{Inventory, InventoryInterface, InventoryUpdate},
    items::{ItemConfig, ItemId},
    change_detection::Changed,
};

fmc::register_plugin!(InterfacesPlugin);

#[derive(Deserialize)]
pub struct Config {
    items: HashMap<ItemId, ItemConfig>,
    hand_model: u32,
}

impl PluginPacket for Config {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("config");
}

static CONFIG: OnceLock<Config> = OnceLock::new();

impl Config {
    pub fn item(item_id: ItemId) -> Option<&'static ItemConfig> {
        CONFIG.get()?.items.get(&item_id)
    }

    pub fn hand_model() -> Option<u32> {
        CONFIG.get().map(|config| config.hand_model)
    }
}

#[derive(Default)]
struct Toggle<T: ?Sized> {
    open: bool,
    interface: T,
}

#[derive(Default)]
struct Interfaces {
    inventory: Toggle<InventoryInterface>,
    hotbar: Toggle<HotbarInterface>,
    furnace: Toggle<FurnaceInterface>,
    chest: Toggle<ChestInterface>,
    crafting_table: Toggle<CraftingTableInterface>,
}

impl Interfaces {
    fn all(&mut self) -> [&mut Toggle<dyn Interface>; 5] {
        [
            &mut self.inventory,
            &mut self.hotbar,
            &mut self.furnace,
            &mut self.chest,
            &mut self.crafting_table,
        ]
    }

    fn get(&mut self, name: &str) -> Option<&mut Toggle<dyn Interface>> {
        match name {
            "inventory" => Some(&mut self.inventory),
            "hotbar" => Some(&mut self.hotbar),
            "furnace" => Some(&mut self.furnace),
            "chest" => Some(&mut self.chest),
            "crafting_table" => Some(&mut self.crafting_table),
            _ => None,
        }
    }

    fn open(&mut self) -> impl Iterator<Item = &mut (dyn Interface + 'static)> {
        self.all()
            .into_iter()
            .filter(|toggle| toggle.open)
            .map(|toggle| &mut toggle.interface)
    }
}

#[derive(Default)]
struct State {
    pub cursor: Changed<Cursor>,
    pub inventory: Changed<Inventory>,
    pub furnace: Changed<Furnace>,
    pub chest: Changed<Chest>,
    pub crafting_table: Changed<CraftingTable>,
    pub health: Health,
    pub chat: Chat,
}

struct InterfacesPlugin {
    state: State,
    interfaces: Interfaces,
    main: Option<String>,
    hand: Hand,
    initialized: bool,
}

const DEFAULTS: [&str; 3] = ["hotbar", "chat_feed", "crosshair"];

impl InterfacesPlugin {
    fn open(&mut self, name: &str) {
        if !DEFAULTS.contains(&name) {
            if let Some(previous) = self.main.replace(name.to_owned()) {
                self.hide(&previous);
            }
            for default in DEFAULTS {
                self.hide(default);
            }
            ui::set_cursor_visible(true);
        }
        self.show(name);
    }

    fn close(&mut self, name: &str) {
        self.hide(name);
        if self.main.as_deref() == Some(name) {
            self.main = None;
            for default in DEFAULTS {
                self.show(default);
            }
            ui::set_cursor_visible(false);
        }
    }

    fn show(&mut self, name: &str) {
        if let Some(toggle) = self.interfaces.get(name) {
            toggle.interface.render(&self.state);
            toggle.open = true;
        }
        ui::open(name);
    }

    fn hide(&mut self, name: &str) {
        if let Some(toggle) = self.interfaces.get(name) {
            toggle.open = false;
        }
        ui::close(name);
    }
}

impl fmc::Plugin for InterfacesPlugin {
    fn new() -> Self {
        ui::subscribe("death");
        ui::subscribe("chat");
        ui::subscribe("inventory");
        ui::subscribe("hotbar");
        ui::subscribe("furnace");
        ui::subscribe("chest");
        ui::subscribe("crafting_table");

        Self {
            state: State::default(),
            interfaces: Interfaces::default(),
            main: None,
            hand: Hand::default(),
            initialized: false,
        }
    }

    fn update(&mut self) {
        if !self.initialized {
            for default in DEFAULTS {
                self.show(default);
            }
            self.initialized = true;
        }

        let keyboard = fmc::get_keyboard();
        match self.main.as_deref() {
            None => {
                if keyboard.just_pressed(Key::E) {
                    self.open("inventory");
                } else if keyboard.just_pressed(Key::T) {
                    self.open("chat");
                    self.state.chat.focus();
                }
            }
            Some("death") => (),
            Some(name) => {
                if keyboard.just_pressed(Key::E) {
                    let name = name.to_owned();
                    self.state.cursor.drop(u32::MAX);
                    self.close(&name);
                }
            }
        }

        self.state.chat.update();
        self.state.health.update();

        for interface in self.interfaces.open() {
            interface.update(&mut self.state);
            if interface.changed(&self.state) {
                interface.render(&self.state);
            }
        }
        self.hand.update(&self.state, self.main.is_none());

        change_detection::advance_tick();
    }

    fn handle_server_data(&mut self, data: PluginData) {
        if let Some(config) = Config::from_message(&data) {
            let _ = CONFIG.set(config);
        } else if let Some(visibility) = InterfaceVisibility::from_message(&data) {
            match visibility {
                InterfaceVisibility::Open(name) => self.open(&name),
                InterfaceVisibility::Close(name) => self.close(&name),
            }
        } else if let Some(update) = InventoryUpdate::from_message(&data) {
            self.state.inventory.handle_update(update);
        } else if let Some(update) = FurnaceUpdate::from_message(&data) {
            self.state.furnace.handle_update(update);
        } else if let Some(update) = ChestUpdate::from_message(&data) {
            self.state.chest.handle_update(update);
        } else if let Some(update) = CraftingTableUpdate::from_message(&data) {
            self.state.crafting_table.handle_update(update);
        } else if let Some(update) = HealthUpdate::from_message(&data) {
            self.state.health.handle_update(update);
        } else if let Some(update) = ChatUpdate::from_message(&data) {
            self.state.chat.handle_update(update);
        }
    }

    fn handle_ui_event(&mut self, event: ui::Event) {
        let Some(interface) = event
            .interface_name()
            .map(str::to_owned)
            .or_else(|| self.main.clone())
        else {
            return;
        };

        match interface.as_str() {
            "death" => death::handle_ui_event(event),
            "chat" => match event {
                ui::Event::Focus(true) => self.close("chat"),
                event => self.state.chat.handle_ui_event(event),
            },
            name => {
                if let Some(toggle) = self.interfaces.get(name) {
                    toggle.interface.handle_ui_event(&mut self.state, event);
                }
            }
        }
    }
}
