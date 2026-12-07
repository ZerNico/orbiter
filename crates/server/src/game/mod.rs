//! Being in the game: the connection to a game server, the world as we know it, and the bot that
//! plays in it.

pub mod atlas;
pub mod behaviours;
pub mod bot;
pub mod cbs;
pub mod chat;
pub mod clan;
pub mod company;
pub mod condition;
pub mod connection;
pub mod death_log;
pub mod event_log;
pub mod events;
pub mod expression;
pub mod fleet;
pub mod fmt;
pub mod gate_rewards;
pub mod gates;
pub mod geometry;
pub mod hub;
pub mod human;
pub mod items;
pub mod jump_cpu;
pub mod levels;
pub mod loadout;
pub mod manual;
pub mod modules;
pub mod pathfinder;
pub mod quest_giver;
pub mod requests;
pub mod rng;
pub mod said;
pub mod shop;
pub mod stats;
pub mod tasks;
#[cfg(test)]
pub mod testing;
pub mod travel;
pub mod viewer;
pub mod windows;
pub mod world;
pub mod zones;

pub use connection::{Credentials, Events, Problem, logout_request, run};
