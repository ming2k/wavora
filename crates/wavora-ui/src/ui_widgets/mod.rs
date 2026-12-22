//! Wavora's product-level UI composition layer.
//!
//! Optics owns generic layout, interaction, accessibility, and animation
//! primitives. These modules combine those primitives with Wavora's design
//! tokens. Components accept presentation data and return interaction
//! results; they intentionally do not depend on application state, media
//! services, localization tables, or the visual renderer.
//!
//! This used to be a separate `wavora-ui` crate, but the application binary
//! was its only consumer — a one-client library is indistinguishable from a
//! private module, so the code moved here and the boundary cost (a workspace
//! dependency, a public API that existed only for `src/`) was dropped.

pub mod inspector;
pub mod theme;
pub mod tokens;

pub use inspector::{inspector_group, inspector_note, inspector_section, inspector_slider};
pub use theme::{Appearance, Palette, SCROLLBAR_RESERVE, scrollbar_reserve};
