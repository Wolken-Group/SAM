//! API-Handler (Api.*.ps1) und die Zuordnung der Handlernamen (dispatch).

pub mod ad_servers;
pub mod admin;
pub mod backup;
pub mod booking;
pub mod browse;
mod dispatch;
pub mod groups;
pub mod meta;
pub mod meta_changes;
pub mod public;
pub mod staff;
pub mod update;

pub use dispatch::dispatch;
