use fmc_client_api::{self as fmc, MouseButton, prelude::*, ui};
use serde::Serialize;

#[derive(Serialize)]
struct Respawn;

impl PluginPacket for Respawn {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("death");
}

pub fn handle_ui_event(event: ui::Event) {
    if let ui::Event::Pressed(pointer) = &event
        && pointer.button == MouseButton::Left
        && event.node() == ui::get("death/respawn_button")
    {
        fmc::send_server_data(Respawn.to_message());
    }
}
