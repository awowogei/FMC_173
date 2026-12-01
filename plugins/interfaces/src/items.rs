use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

use fmc_client_api::prelude::*;
use serde::{Deserialize, Serialize};

pub type ItemId = u32;

#[derive(Deserialize)]
pub struct ItemConfig {
    pub image: String,
    pub model: u32,
    pub tags: HashSet<String>,
}

#[derive(Deserialize)]
pub struct ItemConfigs(HashMap<ItemId, ItemConfig>);

impl PluginPacket for ItemConfigs {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("items");
}

static ITEM_CONFIGS: OnceLock<ItemConfigs> = OnceLock::new();

impl ItemConfigs {
    pub fn set(self) {
        let _ = ITEM_CONFIGS.set(self);
    }

    pub fn get(item_id: ItemId) -> Option<&'static ItemConfig> {
        ITEM_CONFIGS.get()?.0.get(&item_id)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub properties: HashMap<String, String>,
}

impl Item {
    pub fn config(&self) -> Option<&'static ItemConfig> {
        ItemConfigs::get(self.id)
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.config().is_some_and(|config| config.tags.contains(tag))
    }
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.properties.is_empty() && other.properties.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct ItemStack {
    item: Option<Item>,
    size: u32,
    capacity: u32,
}

impl ItemStack {
    pub fn item(&self) -> Option<&Item> {
        self.item.as_ref()
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn remaining_capacity(&self) -> u32 {
        self.capacity.saturating_sub(self.size)
    }

    pub fn is_empty(&self) -> bool {
        self.item.is_none()
    }

    pub fn can_hold(&self, other: &ItemStack) -> bool {
        self.is_empty() || (self.item == other.item && self.remaining_capacity() >= other.size)
    }

    pub fn displayed(&self) -> Option<(ItemId, u32)> {
        self.item.as_ref().map(|item| (item.id, self.size))
    }

    pub fn take(&mut self, amount: u32) -> ItemStack {
        let size = amount.min(self.size).min(self.capacity);
        if size == 0 {
            return ItemStack::default();
        }

        let taken = ItemStack {
            item: self.item.clone(),
            size,
            capacity: self.capacity,
        };

        self.size -= size;
        if self.size == 0 {
            *self = ItemStack::default();
        }

        taken
    }

    pub fn put(&mut self, other: &mut ItemStack, amount: u32) {
        if other.is_empty() {
            *other = self.take(amount);
        } else if self.item == other.item {
            let taken = self.take(amount.min(other.remaining_capacity()));
            other.size += taken.size;
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct CraftingOutput {
    pub stack: ItemStack,
    max_craft: u32,
}

impl CraftingOutput {
    pub fn craft(&mut self) -> ItemStack {
        let crafted = self.stack.clone();
        self.max_craft -= self.stack.size();
        if self.max_craft < self.stack.size() {
            *self = Self::default();
        }
        crafted
    }
}
