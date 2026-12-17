//! S.A.M. – Schul-Ausleih- und Medienverwaltung (Rust-Portierung)
#![allow(clippy::too_many_arguments)]
#![recursion_limit = "512"]

#[macro_use]
pub mod util;
#[macro_use]
pub mod log;
#[macro_use]
pub mod error;
#[macro_use]
pub mod db;
pub mod ad;
pub mod api;
pub mod auth;
pub mod backup;
pub mod config;
pub mod domain;
pub mod http;
pub mod jobs;
pub mod mail;
pub mod meta;
pub mod restore;
pub mod settings;
pub mod state;
pub mod update;
