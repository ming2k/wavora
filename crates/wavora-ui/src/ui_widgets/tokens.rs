//! Wavora design tokens.
//!
//! One scale per dimension; product code picks a step, never a literal. The
//! values follow a 4-unit rhythm (2 is reserved for hairline nudges) so
//! adjacent components line up without per-site arithmetic.

/// Spacing in logical pixels.
pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 24.0;
    pub const XXXL: f32 = 32.0;
}

/// Corner radii in logical pixels.
pub mod radius {
    /// Thumbnails, chips, small badges.
    pub const XS: f32 = 6.0;
    /// List rows, inline controls.
    pub const SM: f32 = 8.0;
    /// Tiles, fields, buttons.
    pub const MD: f32 = 12.0;
    /// Cards and artwork.
    pub const LG: f32 = 14.0;
    /// Shell panels (content card, player card, popovers).
    pub const XL: f32 = 18.0;
    /// Fully rounded ends.
    pub const PILL: f32 = 999.0;
}

/// Typography sizes in logical pixels.
pub mod type_scale {
    /// Page titles.
    pub const DISPLAY: f32 = 26.0;
    /// Section headings.
    pub const TITLE: f32 = 17.0;
    /// Card titles, emphasized rows.
    pub const HEADLINE: f32 = 14.5;
    /// Default reading size.
    pub const BODY: f32 = 13.5;
    /// Secondary lines, table cells.
    pub const LABEL: f32 = 12.5;
    /// Metadata, timestamps.
    pub const CAPTION: f32 = 11.5;
    /// Badges and overlines.
    pub const MICRO: f32 = 10.5;
}

/// Icon box sizes in logical pixels (the glyph grid is 24 units).
pub mod icon {
    pub const XS: f32 = 12.0;
    pub const SM: f32 = 16.0;
    pub const MD: f32 = 18.0;
    pub const LG: f32 = 20.0;
    pub const XL: f32 = 24.0;
}

/// Control heights in logical pixels.
pub mod control {
    /// Micro pill buttons and inline utility actions.
    pub const XS: f32 = 24.0;
    /// Compact icon buttons and chips.
    pub const SM: f32 = 32.0;
    /// Default buttons, fields and list rows.
    pub const MD: f32 = 40.0;
    /// Navigation tiles' minimum.
    pub const LG: f32 = 48.0;
}
