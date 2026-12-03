use fmc_client_api::{self as fmc, MouseButton};

use crate::{Config, State};

#[derive(Default)]
pub struct Hand {
    model: Option<u32>,
    target: Option<u32>,
    unequipping: bool,
}

impl Hand {
    pub fn update(&mut self, state: &State, active: bool) {
        if state.inventory.changed() {
            self.target = state.inventory.hotbar[state.inventory.equipped()]
                .item()
                .and_then(|item| item.config())
                .map(|config| config.model)
                .or_else(Config::hand_model);
        }

        self.update_equip();
        if active {
            self.update_use();
        }
    }

    fn update_equip(&mut self) {
        let progress = fmc::camera::model_animation_progress("equip");

        if self.unequipping {
            if progress >= 1.0 {
                self.unequipping = false;
                self.equip();
            } else if self.target == self.model {
                fmc::camera::set_model_animation_speed("equip", 1.0);
                self.unequipping = false;
            }
        } else if self.target != self.model {
            if self.model.is_none() {
                self.equip();
            } else if progress < 1.0 {
                fmc::camera::set_model_animation_speed("equip", -1.0);
                self.unequipping = true;
            } else {
                fmc::camera::play_model_animation("equip", -1.0, false);
                self.unequipping = true;
            }
        }
    }

    fn update_use(&self) {
        if self.model.is_none() {
            return;
        }

        let mouse = fmc::get_mouse();
        if mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Right) {
            fmc::camera::play_model_animation("left_click", 1.0, false);
        } else if mouse.pressed(MouseButton::Left)
            && fmc::camera::model_animation_progress("left_click") > 0.65
        {
            fmc::camera::play_model_animation("left_click", 1.0, false);
        }
    }

    fn equip(&mut self) {
        self.model = self.target;
        fmc::camera::set_model(self.model);
        if self.model.is_some() {
            fmc::camera::play_model_animation("equip", 1.0, false);
        }
    }
}
