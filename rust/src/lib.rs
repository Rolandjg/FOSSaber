//! FOSSaber — game logic as a Godot 4 GDExtension (godot-rust / gdext).

use godot::prelude::*;

mod arcs;
mod arena;
mod audio;
mod autoplay;
mod cmdline;
mod fonts;
mod game;
mod cut_flash;
mod gel_fx;
mod graphics;
mod gameplay;
mod hit_popups;
mod hit_sounds;
mod hit_styles;
mod jelly;
mod maps;
mod mesh_build;
mod mods;
mod net;
mod game_session;
mod main_scene;
mod map_library;
mod hall;
mod note_field;
mod saber;
mod saber_models;
mod saber_hand;
mod score_hud;
mod results_panel;
mod score_store;
mod settings_store;
mod song_player;
mod ui;
mod user_files;
mod walls;
mod xr;
mod xr_boot;

struct JelloSaberExtension;

#[gdextension]
unsafe impl ExtensionLibrary for JelloSaberExtension {}
