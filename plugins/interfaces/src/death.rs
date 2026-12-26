use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::Serialize;

use crate::{
    State,
    interface::{Composable, Interface},
};

#[derive(Serialize)]
struct Respawn;

impl PluginPacket for Respawn {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("death");
}

pub struct Death;

impl Death {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("death");
        interface.captures_keyboard = true;
        Death::compose(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        interface.get("respawn_button");
        interface.insert(Self);
    }
}

impl Composable for Death {
    fn changed(&self, _state: &State) -> bool {
        false
    }

    fn render(&mut self, _state: &State) {}

    fn handle_ui_event(&mut self, _state: &mut State, event: ui::Event) {
        if let ui::Event::Pressed(pointer) = event
            && pointer.button == MouseButton::Left
        {
            fmc::send_server_data(Respawn.to_message());
        }
    }
}
