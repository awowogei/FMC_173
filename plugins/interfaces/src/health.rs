use fmc_client_api::{self as fmc, prelude::*, ui};
use serde::Deserialize;

use crate::{
    State,
    interface::{Composable, Interface},
};

const FLASH_INTERVAL: f32 = 0.15;
const FLASH_PHASES: u32 = 4;

#[derive(Deserialize)]
pub enum HealthUpdate {
    Hearts(u32),
    Visible(bool),
}

impl PluginPacket for HealthUpdate {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("health");
}

#[derive(Default)]
pub struct HealthState {
    hearts: u32,
    visible: bool,
}

impl HealthState {
    pub fn handle_update(&mut self, update: HealthUpdate) {
        match update {
            HealthUpdate::Hearts(hearts) => self.hearts = hearts,
            HealthUpdate::Visible(visible) => self.visible = visible,
        }
    }
}

struct Damage {
    previous: u32,
    phase: u32,
    remaining: f32,
}

pub struct Health {
    bar: u64,
    nodes: Vec<u64>,
    hearts: u32,
    damage: Option<Damage>,
}

impl Health {
    pub fn compose(interface: &mut Interface) {
        let bar = interface.get("health");

        let mut nodes = Vec::new();
        for i in 1..=20 {
            nodes.push(interface.get(&format!("health/{i}")));
        }

        interface.insert(Self {
            bar,
            nodes,
            hearts: 0,
            damage: None,
        });
    }

    fn draw(&self, lost: Option<u32>) {
        let bar_suffix = if lost.is_some() { "_flash" } else { "" };
        ui::set_image(
            self.bar,
            Some(&format!("interfaces/healthbar{bar_suffix}.png")),
        );

        let lost = lost.unwrap_or(self.hearts);

        for (i, node) in (1..).zip(&self.nodes) {
            let side = if i % 2 == 1 { "left" } else { "right" };
            let suffix = if i > self.hearts { "_flash" } else { "" };
            ui::set_image(*node, Some(&format!("interfaces/heart_{side}{suffix}.png")));
            ui::set_visible(*node, i <= lost);
        }
    }
}

impl Composable for Health {
    fn changed(&self, state: &State) -> bool {
        state.interfaces.health.changed()
    }

    fn render(&mut self, state: &State) {
        let health = &state.interfaces.health;
        let damaged = health.changed() && health.hearts < self.hearts;
        self.damage = damaged.then_some(Damage {
            previous: self.hearts,
            phase: 0,
            remaining: FLASH_INTERVAL,
        });
        self.hearts = health.hearts;

        ui::set_visible(self.bar, health.visible);
        self.draw(None);
    }

    fn update(&mut self, _state: &mut State) {
        let Some(damage) = &mut self.damage else {
            return;
        };

        damage.remaining -= fmc::delta_time();
        if damage.remaining > 0.0 {
            return;
        }

        damage.phase += 1;
        damage.remaining += FLASH_INTERVAL;

        let lost = (damage.phase % 2 == 1).then_some(damage.previous);

        if damage.phase >= FLASH_PHASES {
            self.damage = None;
        }

        self.draw(lost);
    }
}
