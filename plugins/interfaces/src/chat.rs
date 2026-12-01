use std::collections::VecDeque;

use fmc_client_api::{self as fmc, prelude::*, ui};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct ChatUpdate<'a>(pub &'a str);

impl PluginPacket for ChatUpdate<'_> {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("chat");
}

#[derive(Default)]
pub struct Chat {
    history: VecDeque<u64>,
    feed: VecDeque<(u64, f32)>,
}

impl Chat {
    pub fn focus(&self) {
        if let Some(input) = ui::get("chat/input") {
            ui::focus_textbox(input);
        }
    }

    pub fn update(&mut self) {
        let delta_time = fmc::delta_time();
        for (_, remaining) in self.feed.iter_mut() {
            *remaining -= delta_time;
        }

        while let Some((line, remaining)) = self.feed.front()
            && *remaining <= 0.0
        {
            ui::despawn(*line);
            self.feed.pop_front();
        }
    }

    pub fn handle_update(&mut self, ChatUpdate(text): ChatUpdate) {
        if let Some(history) = ui::get("chat/history")
            && let Some(line) = ui::spawn(history, "line")
        {
            ui::set_text(line, &text);
            self.history.push_back(line);

            if self.history.len() > 100
                && let Some(oldest) = self.history.pop_front()
            {
                ui::despawn(oldest);
            }
        }

        if let Some(feed) = ui::get("chat_feed")
            && let Some(line) = ui::spawn(feed, "line")
        {
            ui::set_text(line, &text);
            self.feed.push_back((line, 10.0));
        }
    }

    pub fn handle_ui_event(&mut self, event: ui::Event) {
        if let ui::Event::TextSubmitted(input) = event
            && Some(input.target.node) == ui::get("chat/input")
        {
            if !input.text.is_empty() {
                fmc::send_server_data(ChatUpdate(&input.text).to_message());
            }
            ui::set_text(input.target.node, "");
        }
    }
}
