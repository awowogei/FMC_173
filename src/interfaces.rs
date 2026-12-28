use std::collections::{HashMap, HashSet};

use fmc::{
    blocks::BlockPosition,
    ecs::system::SystemParam,
    items::{Item, ItemId, ItemStack},
    math::DVec3,
    models::{ModelAssetId, Models},
    networking::Server,
    physics::Physics,
    players::{Camera, Player},
    prelude::*,
    protocol::{
        messages,
        plugins::{PluginId, PluginPacket},
    },
    random::Rng,
};
use serde::{Deserialize, Serialize};

use crate::{
    items::{DroppedItem, Items},
    players::GameMode,
};

pub struct InterfacesPlugin;
impl Plugin for InterfacesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_remove_interface)
            .add_observer(on_remove_interface_targets)
            .add_observer(setup)
            .add_systems(Startup, sort_items)
            .add_systems(Update, (drop_cursor, close_out_of_range));
    }
}

#[derive(Component)]
pub struct Interface {
    name: &'static str,
    viewers: HashSet<Entity>,
}

impl Interface {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            viewers: HashSet::new(),
        }
    }
}

#[derive(Component, Default)]
struct InterfaceTargets(HashMap<&'static str, Entity>);

// TODO: This is really not good. Confusing use of SystemParam, needs strings to match interfaces,
// mixing concerns, strange type layout. Bevy 0.21 will maybe have many-to-many relationships, maybe
// this can be used to make a component react to changes in the InterfaceTargets, then we
// manipulate it only through that.
//
// Maps players to the interfaces they can view
#[derive(SystemParam)]
pub struct InterfaceViewers<'w, 's> {
    interfaces: Query<'w, 's, &'static mut Interface>,
    targets: Query<'w, 's, &'static mut InterfaceTargets>,
}

impl InterfaceViewers<'_, '_> {
    pub fn register(&mut self, player_entity: Entity, interface_entity: Entity) {
        let Ok(mut interface) = self.interfaces.get_mut(interface_entity) else {
            return;
        };
        let name = interface.name;
        interface.viewers.insert(player_entity);

        let Ok(mut targets) = self.targets.get_mut(player_entity) else {
            return;
        };

        if let Some(old_interface_entity) = targets.0.insert(name, interface_entity) {
            if old_interface_entity != interface_entity {
                if let Ok(mut old_interface) = self.interfaces.get_mut(old_interface_entity) {
                    old_interface.viewers.remove(&player_entity);
                }
            }
        }
    }

    pub fn get(&self, interface_entity: Entity) -> impl Iterator<Item = &Entity> {
        self.interfaces
            .get(interface_entity)
            .ok()
            .into_iter()
            .flat_map(|interface| interface.viewers.iter())
    }

    pub fn get_player_target(&self, player_entity: Entity, name: &str) -> Option<Entity> {
        self.targets.get(player_entity).ok()?.0.get(name).copied()
    }
}

fn on_remove_interface(
    remove: On<Remove<Interface>>,
    net: Res<Server>,
    interfaces: Query<&Interface>,
    mut targets: Query<&mut InterfaceTargets>,
) {
    let interface_entity = remove.entity;
    let Ok(interface) = interfaces.get(interface_entity) else {
        return;
    };

    for &player_entity in interface.viewers.iter() {
        let Ok(mut player_targets) = targets.get_mut(player_entity) else {
            continue;
        };

        if player_targets.0.get(interface.name) == Some(&interface_entity) {
            player_targets.0.remove(interface.name);
            net.send_one(
                player_entity,
                InterfaceVisibility::Close(interface.name.to_owned()).to_message(),
            );
        }
    }
}

fn on_remove_interface_targets(
    remove: On<Remove<InterfaceTargets>>,
    targets: Query<&InterfaceTargets>,
    mut interfaces: Query<&mut Interface>,
) {
    let player_entity = remove.entity;
    let Ok(player_targets) = targets.get(player_entity) else {
        return;
    };

    for &interface_entity in player_targets.0.values() {
        if let Ok(mut interface) = interfaces.get_mut(interface_entity) {
            interface.viewers.remove(&player_entity);
        }
    }
}

fn close_out_of_range(
    net: Res<Server>,
    mut players: Query<
        (Entity, &GlobalTransform, &Camera, &mut InterfaceTargets),
        (With<Player>, Changed<GlobalTransform>),
    >,
    mut interfaces: Query<(
        &mut Interface,
        Option<&GlobalTransform>,
        Option<&BlockPosition>,
    )>,
) {
    for (player_entity, player_transform, camera, mut targets) in players.iter_mut() {
        let eye = player_transform.translation() + camera.offset;

        targets.0.retain(|name, interface_entity| {
            let Ok((mut interface, transform, block_position)) =
                interfaces.get_mut(*interface_entity)
            else {
                return false;
            };

            let position = transform
                .map(|transform| transform.translation())
                .or_else(|| {
                    block_position
                        .map(|block_position| block_position.as_dvec3() + DVec3::splat(0.5))
                });

            let Some(position) = position else {
                return true;
            };

            if eye.distance_squared(position) <= 8.0 * 8.0 {
                return true;
            }

            interface.viewers.remove(&player_entity);
            net.send_one(
                player_entity,
                InterfaceVisibility::Close(name.to_string()).to_message(),
            );
            false
        });
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub enum InterfaceItemInteraction<S> {
    Take { slot: S, count: u32 },
    Place { slot: S, count: u32 },
    Drop { count: u32 },
}

impl<S: Copy> InterfaceItemInteraction<S> {
    pub fn slot(&self) -> Option<S> {
        match *self {
            Self::Take { slot, .. } | Self::Place { slot, .. } => Some(slot),
            Self::Drop { .. } => None,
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

pub trait ItemInterface {
    type Slot: Copy;

    fn slot(&mut self, slot: Self::Slot) -> Option<(&mut ItemStack, Allowed)>;

    fn apply(
        &mut self,
        action: InterfaceItemInteraction<Self::Slot>,
        cursor: &mut InterfaceCursor,
    ) {
        match action {
            InterfaceItemInteraction::Take { slot, count } => {
                if let Some((stack, _)) = self.slot(slot) {
                    cursor.take(stack, count);
                }
            }
            InterfaceItemInteraction::Place { slot, count } => {
                if let Some((stack, allowed)) = self.slot(slot) {
                    cursor.place(stack, &allowed, count);
                }
            }
            InterfaceItemInteraction::Drop { count } => cursor.drop(count),
        }
    }
}

#[derive(Component, Default, Deref, DerefMut)]
pub struct InterfaceCursor {
    #[deref]
    stack: ItemStack,
    dropped: Vec<ItemStack>,
}

impl InterfaceCursor {
    pub fn take(&mut self, stack: &mut ItemStack, count: u32) {
        stack.put(&mut self.stack, count);
    }

    pub fn place(&mut self, stack: &mut ItemStack, allowed: &Allowed, count: u32) {
        let Some(item) = self.stack.item() else {
            return;
        };

        if !allowed.allows(item) {
            return;
        }

        if stack.is_empty() || stack.item() == Some(item) {
            self.stack.put(stack, count);
        } else {
            std::mem::swap(&mut self.stack, stack);
        }
    }

    pub fn drop(&mut self, count: u32) {
        let stack = self.stack.take(count);
        if !stack.is_empty() {
            self.dropped.push(stack);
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

fn setup(
    add: On<Add<Player>>,
    mut commands: Commands,
    net: Res<Server>,
    items: Res<Items>,
    item_order: Res<ItemOrder>,
    models: Res<Models>,
) {
    commands
        .entity(add.entity)
        .insert((InterfaceCursor::default(), InterfaceTargets::default()));

    net.send_one(
        add.entity,
        messages::Plugin::Enable(PluginId::new("interfaces")),
    );
    net.send_one(
        add.entity,
        InterfacePacket::config(&items, &item_order, &models).to_message(),
    );
}

fn drop_cursor(
    mut commands: Commands,
    mut players: Query<
        (&mut InterfaceCursor, &GlobalTransform, &Camera),
        (With<Player>, Changed<InterfaceCursor>),
    >,
    mut rng: Local<Rng>,
) {
    let mut spread = || (rng.next_f32() as f64 - 0.5) * 1.2;

    for (mut cursor, transform, camera) in players.iter_mut() {
        let position = transform.translation() + camera.offset + camera.forward() * 0.4;
        for stack in cursor.dropped.drain(..) {
            commands.spawn((
                DroppedItem::new(stack).with_delay(1.0),
                Transform::from_translation(position),
                Physics {
                    velocity: camera.forward() * 6.0
                        + DVec3::new(spread(), spread().abs(), spread()),
                    ..default()
                },
            ));
        }
    }
}

#[derive(Serialize)]
pub(crate) struct InterfaceItemConfig<'a> {
    name: &'a str,
    image: &'a str,
    model: ModelAssetId,
    tags: &'a HashSet<String>,
    stack_size: u32,
}

#[derive(Serialize)]
pub(crate) enum InterfacePacket<'a> {
    Config {
        items: HashMap<ItemId, InterfaceItemConfig<'a>>,
        item_order: &'a [ItemId],
        hand_model: ModelAssetId,
    },
    GameMode(GameMode),
}

impl PluginPacket for InterfacePacket<'_> {
    const PLUGIN: &'static str = "interfaces";
}

impl<'a> InterfacePacket<'a> {
    fn config(items: &'a Items, item_order: &'a ItemOrder, models: &Models) -> Self {
        let configs = items
            .ids()
            .values()
            .map(|id| {
                let config = items.get_config(id);
                (
                    *id,
                    InterfaceItemConfig {
                        name: &config.name,
                        image: &config.image,
                        model: config.model_id,
                        tags: Item::new(*id).tags(),
                        stack_size: config.stack_size,
                    },
                )
            })
            .collect();

        let hand_model = models.get_config_by_name("hand").expect("No hand model").id;

        Self::Config {
            items: configs,
            item_order: &item_order.0,
            hand_model,
        }
    }
}

#[derive(Resource)]
struct ItemOrder(Vec<ItemId>);

fn sort_items(mut commands: Commands, items: Res<Items>) {
    let mut order: Vec<ItemId> = items.ids().values().copied().collect();
    order.sort_by_cached_key(|id| {
        let config = items.get_config(id);
        let name = config.name.to_lowercase();
        let words: Vec<String> = name.rsplit(' ').map(str::to_owned).collect();
        (config.block.is_none(), words, *id)
    });

    commands.insert_resource(ItemOrder(order));
}
