//! Stateless OS primitives isolated behind platform-agnostic facades (ADR-0025).
//!
//! All operating-system conditional compilation inside this crate is confined
//! strictly to `sys/`.

pub mod fs;
mod sys;
pub mod thread;
pub mod uri;
