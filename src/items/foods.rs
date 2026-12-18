use fmc::{players::Player, prelude::*};

use crate::players::{HealEvent, Inventory};

use super::{ItemAction, ItemEvents, Items};

pub struct FoodPlugin;
impl Plugin for FoodPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, register_foods)
            .add_systems(Update, eat_food.in_set(super::ItemSystems));
    }
}

const FOODS: [(&str, u32); 3] = [("bread", 8), ("porkchop", 2), ("cooked_porkchop", 8)];

#[derive(Component)]
struct Food {
    healing: u32,
}

fn register_foods(mut commands: Commands, items: Res<Items>) {
    for (name, healing) in FOODS {
        let item_id = items.get_id(name).unwrap();
        commands.spawn((ItemEvents::new(item_id), Food { healing }));
    }
}

fn eat_food(
    mut food_query: Query<(&mut ItemEvents, &Food), Changed<ItemEvents>>,
    mut player_query: Query<&mut Inventory, With<Player>>,
    mut heal_events: MessageWriter<HealEvent>,
) {
    for (mut events, food) in food_query.iter_mut() {
        for event in events.read() {
            if event.action != ItemAction::Use {
                continue;
            }

            let mut inventory = player_query.get_mut(event.player_entity).unwrap();

            heal_events.write(HealEvent {
                player_entity: event.player_entity,
                healing: food.healing,
            });

            inventory.held_item_stack_mut().pop();
        }
    }
}
