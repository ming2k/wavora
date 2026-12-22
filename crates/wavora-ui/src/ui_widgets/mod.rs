//! Wavora's product-level UI composition layer.
//!
//! Optics owns generic layout, interaction, accessibility, and animation
//! primitives. These modules combine those primitives with Wavora's design
//! tokens. Components accept presentation data and return interaction
//! results; they intentionally do not depend on application state, media
//! services, localization tables, or the visual renderer.

pub mod theme;
pub mod tokens;

pub use theme::{Appearance, Palette, SCROLLBAR_RESERVE, scrollbar_reserve};
