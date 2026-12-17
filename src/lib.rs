mod assets;
pub mod chat;
pub mod cli;
pub mod explosions;
pub mod footsteps;
pub mod interfaces;
pub mod items;
pub mod mobs;
pub mod players;
pub mod settings;
pub mod skybox;
pub mod weather;
pub mod world;

pub use fmc;

pub mod prelude {
    #[doc(no_inline)]
    pub use fmc::prelude::*;
}

use fmc::app::{PluginGroup, PluginGroupBuilder};
pub struct DefaultPlugins;
impl PluginGroup for DefaultPlugins {
    fn build(self) -> PluginGroupBuilder {
        let group = PluginGroupBuilder::start::<Self>();
        group
            // This must run first so all the expected assets are present
            .add(assets::ExtractBundledAssetsPlugin)
            .add(settings::SettingsPlugin)
            .add_group(fmc::DefaultPlugins)
            .add(items::ItemPlugin)
            .add(players::PlayerPlugin)
            .add(world::WorldPlugin)
            .add(skybox::SkyPlugin)
            .add(mobs::MobsPlugin)
            .add(footsteps::FootstepsPlugin)
            .add(chat::ChatPlugin)
            .add(interfaces::InterfacesPlugin)
            .add(explosions::ExplosionsPlugin)
            .add(weather::WeatherPlugin)
    }
}
