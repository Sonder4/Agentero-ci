//! Writing review (Papilot M1): an Agent edits a disk copy of a writing
//! project; the author accepts or rejects line hunks of one TeX file and
//! applies the accepted ones to the Vault. See
//! `docs/development/papilot-integration.md`.

pub mod commands;
pub mod models;
mod service;

pub use service::ReviewService;
