use std::collections::VecDeque;

use fmc_client_api::{self as fmc, Key, prelude::*, ui};
use serde::{Deserialize, Serialize};

use crate::{
    State,
    interface::{Composable, Interface},
};

const MAX_MESSAGES: usize = 100;
const FEED_SECONDS: f64 = 10.0;

#[derive(Serialize, Deserialize)]
pub struct ChatUpdate<'a>(pub &'a str);

impl PluginPacket for ChatUpdate<'_> {
    const PLUGIN: &'static str = "interfaces";
    const TAG: Option<&'static str> = Some("chat");
}

struct Message {
    text: String,
    time: f64,
}

#[derive(Default)]
pub struct ChatState {
    messages: VecDeque<Message>,
    received: usize,
}

impl ChatState {
    pub fn handle_update(&mut self, ChatUpdate(text): ChatUpdate, time: f64) {
        self.messages.push_back(Message {
            text: text.to_owned(),
            time,
        });
        self.received += 1;

        if self.messages.len() > MAX_MESSAGES {
            self.messages.pop_front();
        }
    }

    fn since(&self, received: usize) -> impl Iterator<Item = &Message> {
        let new = self.received - received;
        self.messages
            .iter()
            .skip(self.messages.len().saturating_sub(new))
    }
}

pub struct Chat {
    input: u64,
    text: String,
    history: u64,
    lines: VecDeque<u64>,
    received: usize,
}

impl Chat {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("chat");
        interface.captures_keyboard = true;

        let input = interface.get("input");
        let history = interface.get("history");
        interface.insert(Self {
            input,
            text: String::new(),
            history,
            lines: VecDeque::new(),
            received: 0,
        });

        interface
    }
}

impl Composable for Chat {
    fn changed(&self, state: &State) -> bool {
        state.interfaces.chat.changed()
    }

    fn render(&mut self, state: &State) {
        for message in state.interfaces.chat.since(self.received) {
            if let Some(line) = ui::spawn(self.history, "line") {
                ui::set_text(line, &message.text);
                self.lines.push_back(line);
            }

            if self.lines.len() > MAX_MESSAGES
                && let Some(oldest) = self.lines.pop_front()
            {
                ui::despawn(oldest);
            }
        }
        self.received = state.interfaces.chat.received;
    }

    fn on_open(&mut self, state: &mut State) {
        state.focus_textbox(self.input);
    }

    fn on_close(&mut self, _state: &mut State) {
        ui::set_text(self.input, "");
    }

    fn update(&mut self, state: &mut State) {
        if state.keyboard.just_pressed(Key::Enter) {
            let text = std::mem::take(&mut self.text);
            if !text.is_empty() {
                fmc::send_server_data(ChatUpdate(&text).to_message());
            }
            ui::set_text(self.input, "");
        }
    }

    fn handle_ui_event(&mut self, _state: &mut State, event: ui::Event) {
        if let ui::Event::TextChanged(input) = event {
            self.text = input.text;
        }
    }
}

pub struct ChatFeed {
    feed: u64,
    lines: VecDeque<(u64, f64)>,
    received: usize,
}

impl ChatFeed {
    pub fn interface() -> Interface {
        let mut interface = Interface::new("chat_feed");
        ChatFeed::compose(&mut interface);
        interface
    }

    fn compose(interface: &mut Interface) {
        interface.insert(Self {
            feed: ui::get("chat_feed").expect("Interface 'chat_feed' doesn't exist"),
            lines: VecDeque::new(),
            received: 0,
        });
    }
}

impl Composable for ChatFeed {
    fn changed(&self, state: &State) -> bool {
        state.interfaces.chat.changed()
    }

    fn render(&mut self, state: &State) {
        for message in state.interfaces.chat.since(self.received) {
            let expires = message.time + FEED_SECONDS;
            if expires > state.time
                && let Some(line) = ui::spawn(self.feed, "line")
            {
                ui::set_text(line, &message.text);
                self.lines.push_back((line, expires));
            }
        }
        self.received = state.interfaces.chat.received;
    }

    fn update(&mut self, state: &mut State) {
        while let Some((line, expires)) = self.lines.front()
            && *expires <= state.time
        {
            ui::despawn(*line);
            self.lines.pop_front();
        }
    }
}
