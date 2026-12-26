mod chat;
mod chest;
mod crafting;
mod crafting_table;
mod cursor;
mod death;
mod furnace;
mod hand;
mod health;
mod hotbar;
mod interface;
mod inventory;
mod item_boxes;
mod item_list;
mod items;
mod change_detection;

use std::{collections::HashMap, sync::OnceLock};

use fmc_client_api::{self as fmc, Key, Keyboard, Mouse, MouseButton, input, prelude::*, ui};
use serde::Deserialize;

use crate::{
    chat::{Chat, ChatFeed, ChatState, ChatUpdate},
    chest::{Chest, ChestState, ChestUpdate},
    crafting_table::{CraftingTable, CraftingTableState, CraftingTableUpdate},
    cursor::Cursor,
    death::Death,
    furnace::{Furnace, FurnaceState, FurnaceUpdate},
    hand::Hand,
    health::{HealthState, HealthUpdate},
    hotbar::Hotbar,
    interface::{Interface, InterfaceVisibility},
    inventory::{Inventory, InventoryState, InventoryUpdate},
    item_boxes::ItemBoxSplit,
    items::{ItemConfig, ItemId},
    change_detection::Changed,
};

fmc::register_plugin!(InterfacesPlugin);

#[derive(Deserialize)]
pub struct Config {
    items: HashMap<ItemId, ItemConfig>,
    item_order: Vec<ItemId>,
    hand_model: u32,
}

#[derive(Deserialize, Clone, Copy, Default)]
enum GameMode {
    #[default]
    Survival,
    Creative,
    Spectator,
}

impl GameMode {
    fn inventory(self) -> &'static str {
        match self {
            Self::Creative => "creative",
            Self::Survival | Self::Spectator => "inventory",
        }
    }
}

#[derive(Deserialize)]
enum InterfacePacket {
    Config(Config),
    GameMode(GameMode),
}

impl PluginPacket for InterfacePacket {
    const PLUGIN: &'static str = "interfaces";
}

static CONFIG: OnceLock<Config> = OnceLock::new();

impl Config {
    pub fn item(item_id: ItemId) -> Option<&'static ItemConfig> {
        CONFIG.get()?.items.get(&item_id)
    }

    pub fn items() -> impl Iterator<Item = ItemId> {
        CONFIG
            .get()
            .into_iter()
            .flat_map(|config| config.item_order.iter().copied())
    }

    pub fn hand_model() -> Option<u32> {
        CONFIG.get().map(|config| config.hand_model)
    }
}

static INTERFACES: [(&str, fn() -> Interface); 10] = [
    ("chat", Chat::interface),
    ("chat_feed", ChatFeed::interface),
    ("inventory", Inventory::survival_interface),
    ("creative", Inventory::creative_interface),
    ("chest", Chest::interface),
    ("furnace", Furnace::interface),
    ("crafting_table", CraftingTable::interface),
    ("hotbar", Hotbar::interface),
    ("death", Death::interface),
    ("cursor", Cursor::interface),
];

#[derive(Default)]
struct State {
    cursor: Cursor,
    item_box_split: Changed<ItemBoxSplit>,
    interfaces: InterfaceState,
    time: f64,
    keyboard: Keyboard,
    mouse: Mouse,
    typing: bool,
}

#[derive(Default)]
struct InterfaceState {
    inventory: Changed<InventoryState>,
    furnace: Changed<FurnaceState>,
    chest: Changed<ChestState>,
    crafting_table: Changed<CraftingTableState>,
    health: Changed<HealthState>,
    chat: Changed<ChatState>,
}

impl State {
    pub fn focus_textbox(&mut self, node: u64) {
        ui::focus_textbox(node);
        self.typing = true;
    }

    pub fn unfocus_textbox(&mut self) {
        if self.typing {
            ui::unfocus_textbox();
            self.typing = false;
        }
    }

    pub fn is_typing(&self) -> bool {
        self.typing
    }
}

struct InterfacesPlugin {
    state: State,
    interfaces: HashMap<&'static str, Interface>,
    main: Option<String>,
    game_mode: GameMode,
    hand: Hand,
    initialized: bool,
}

const DEFAULTS: [&str; 3] = ["hotbar", "chat_feed", "crosshair"];

impl InterfacesPlugin {
    fn open(&mut self, name: &str) {
        if !DEFAULTS.contains(&name) {
            if let Some(previous) = self.main.replace(name.to_owned()) {
                self.hide(&previous);
                self.state.item_box_split.clear();
            }
            for default in DEFAULTS {
                self.hide(default);
            }
            self.show("cursor");
            ui::set_cursor_visible(true);
        }
        self.show(name);
    }

    fn close(&mut self, name: &str) {
        self.hide(name);
        if self.main.as_deref() == Some(name) {
            self.main = None;
            self.state.item_box_split.clear();
            self.state.cursor.drop(u32::MAX);
            self.hide("cursor");

            for default in DEFAULTS {
                self.show(default);
            }

            ui::set_cursor_visible(false);
        }
    }

    fn show(&mut self, name: &str) {
        if !self.interfaces.contains_key(name)
            && let Some((key, interface)) = INTERFACES.iter().find(|(key, _)| *key == name)
        {
            self.interfaces.insert(*key, interface());
        }

        if let Some(interface) = self.interfaces.get_mut(name) {
            interface.open(&mut self.state);
        }
        ui::open(name);
    }

    fn hide(&mut self, name: &str) {
        if let Some(interface) = self.interfaces.get_mut(name) {
            interface.close(&mut self.state);
        }
        ui::close(name);
    }
}

impl fmc::Plugin for InterfacesPlugin {
    fn new() -> Self {
        for (name, _) in INTERFACES.iter() {
            ui::subscribe(name);
        }

        Self {
            state: State::default(),
            interfaces: HashMap::new(),
            main: None,
            game_mode: GameMode::default(),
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

        self.state.keyboard = input::get_keyboard();
        self.state.mouse = input::get_mouse();

        match self.main.as_deref() {
            None => {
                if self.state.keyboard.just_pressed(Key::E) {
                    self.open(self.game_mode.inventory());
                } else if self.state.keyboard.just_pressed(Key::T) {
                    self.open("chat");
                }
            }
            Some("death") => (),
            Some(name) => {
                if self.state.keyboard.just_pressed(Key::Escape)
                    || (self.state.keyboard.just_pressed(Key::E) && !self.state.is_typing())
                {
                    let name = name.to_owned();
                    self.close(&name);
                }
            }
        }

        self.state.time += fmc::delta_time() as f64;

        if self.state.item_box_split.is_cancelled(&self.state.mouse) {
            self.state.item_box_split.clear();
        }

        for interface in self.interfaces.values_mut() {
            interface.update(&mut self.state);
        }

        if self.state.item_box_split.is_finished(&self.state.mouse) {
            self.state.item_box_split.clear();
        }

        self.hand.update(&self.state, self.main.is_none());

        change_detection::advance_tick();
    }

    fn handle_server_data(&mut self, data: PluginData) {
        if let Some(packet) = InterfacePacket::from_message(&data) {
            match packet {
                InterfacePacket::Config(config) => {
                    let _ = CONFIG.set(config);
                }
                InterfacePacket::GameMode(game_mode) => self.game_mode = game_mode,
            }
        } else if let Some(visibility) = InterfaceVisibility::from_message(&data) {
            match visibility {
                InterfaceVisibility::Open(name) => self.open(&name),
                InterfaceVisibility::Close(name) => self.close(&name),
            }
        } else if let Some(update) = InventoryUpdate::from_message(&data) {
            self.state.interfaces.inventory.handle_update(update);
        } else if let Some(update) = FurnaceUpdate::from_message(&data) {
            self.state.interfaces.furnace.handle_update(update);
        } else if let Some(update) = ChestUpdate::from_message(&data) {
            self.state.interfaces.chest.handle_update(update);
        } else if let Some(update) = CraftingTableUpdate::from_message(&data) {
            self.state.interfaces.crafting_table.handle_update(update);
        } else if let Some(update) = HealthUpdate::from_message(&data) {
            self.state.interfaces.health.handle_update(update);
        } else if let Some(update) = ChatUpdate::from_message(&data) {
            self.state.interfaces.chat.handle_update(update, self.state.time);
        }
    }

    fn handle_ui_event(&mut self, event: ui::Event) {
        if let ui::Event::Pressed(_) = &event
            && self.state.item_box_split.is_active()
        {
            return;
        }

        if let ui::Event::Pressed(pointer) = &event
            && pointer.target.is_none()
            && self.main.is_some()
        {
            let count = match pointer.button {
                MouseButton::Left => u32::MAX,
                MouseButton::Right => 1,
                MouseButton::Middle => return,
            };
            self.state.cursor.drop(count);
            return;
        }

        if let Some(name) = event.interface_name()
            && let Some(interface) = self.interfaces.get_mut(name)
        {
            interface.handle_ui_event(&mut self.state, event);
        }
    }
}
