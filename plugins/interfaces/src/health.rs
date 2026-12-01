use fmc_client_api::{self as fmc, prelude::*, ui};
use serde::Deserialize;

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

struct Damage {
    previous: u32,
    phase: u32,
    remaining: f32,
}

#[derive(Default)]
pub struct Health {
    hearts: u32,
    damage: Option<Damage>,
}

impl Health {
    pub fn handle_update(&mut self, update: HealthUpdate) {
        match update {
            HealthUpdate::Hearts(hearts) => {
                self.damage = (hearts < self.hearts).then(|| Damage {
                    previous: self.hearts,
                    phase: 0,
                    remaining: FLASH_INTERVAL,
                });
                self.hearts = hearts;
                render(hearts, None);
            }
            HealthUpdate::Visible(visible) => {
                if let Some(node) = ui::get("hotbar/health") {
                    ui::set_visible(node, visible);
                }
            }
        }
    }

    pub fn update(&mut self) {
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

        render(self.hearts, lost);
    }
}

fn render(hearts: u32, lost: Option<u32>) {
    let bar_suffix = if lost.is_some() { "_flash" } else { "" };

    if let Some(bar) = ui::get("hotbar/health") {
        ui::set_image(bar, Some(&format!("interfaces/healthbar{bar_suffix}.png")));
    }

    let lost = lost.unwrap_or(hearts);

    for i in 1..=20 {
        if let Some(node) = ui::get(&format!("hotbar/health/{i}")) {
            let side = if i % 2 == 1 { "left" } else { "right" };
            let suffix = if i > hearts { "_flash" } else { "" };
            ui::set_image(node, Some(&format!("interfaces/heart_{side}{suffix}.png")));
            ui::set_visible(node, i <= lost);
        }
    }
}
