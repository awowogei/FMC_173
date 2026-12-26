use std::collections::{HashMap, HashSet};

use fmc_client_api::ui;
use serde::{Deserialize, Serialize};

use crate::Config;

pub type ItemId = u32;

#[derive(Deserialize)]
pub struct ItemConfig {
    pub name: String,
    pub image: String,
    pub model: u32,
    pub tags: HashSet<String>,
    pub stack_size: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub properties: HashMap<String, String>,
}

impl Item {
    pub fn config(&self) -> Option<&'static ItemConfig> {
        Config::item(self.id)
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
    pub fn new(item_id: ItemId, size: u32) -> Self {
        Self {
            item: Some(Item {
                id: item_id,
                properties: HashMap::new(),
            }),
            size,
            capacity: Config::item(item_id).unwrap().stack_size,
        }
    }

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

pub fn draw_item(node: u64, item: Option<(ItemId, u32)>) {
    let count = ui::find(node, "count");
    let config = item.and_then(|(item, size)| Some((Config::item(item)?, size)));

    match config {
        Some((config, size)) => {
            ui::set_image(node, Some(&format!("items/{}", config.image)));
            if let Some(count) = count {
                let text = if size > 1 {
                    size.to_string()
                } else {
                    String::new()
                };
                ui::set_text(count, &text);
            }
        }
        None => {
            ui::set_image(node, None);
            if let Some(count) = count {
                ui::set_text(count, "");
            }
        }
    }
}
