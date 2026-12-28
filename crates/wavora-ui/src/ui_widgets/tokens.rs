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
    /// Shell panels (content card and queue).
    pub const XL: f32 = 18.0;
    /// Fully rounded ends.
    pub const PILL: f32 = 999.0;
}

/// Glyph contour in logical pixels over live video effects.
pub const STAGE_HALO: f32 = 1.5;
pub const STAGE_THIN_CONTOUR: f32 = 0.65;
pub const STAGE_CONTOUR: f32 = 1.25;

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
    /// Contrast of the window controls when the compositor deactivates the window.
    pub const INACTIVE_OPACITY: f32 = 0.72;
    /// Micro pill buttons and inline utility actions.
    pub const XS: f32 = 24.0;
    /// Page tab label and its indicator occupy separate layout rows.
    pub const TAB_ITEM: f32 = 34.0;
    pub const TAB_INDICATOR: f32 = 3.0;
    pub const TAB_BAR: f32 = TAB_ITEM + TAB_INDICATOR;
    /// Compact icon buttons and chips.
    pub const SM: f32 = 32.0;
    /// Default buttons, fields and list rows.
    pub const MD: f32 = 40.0;
    /// Width limits for labelled audio faders and compact choice groups.
    pub const FADER_MIN: f32 = 216.0;
    pub const FADER_MAX: f32 = 360.0;
    pub const LIMITER_WIDTH: f32 = 200.0;
    pub const SPEED_MIN: f32 = 336.0;
    pub const SPEED_MAX: f32 = 420.0;
    pub const MODE_MIN: f32 = 260.0;
    pub const MODE_MAX: f32 = 320.0;
    pub const FORMAT_TILE_MIN: f32 = 104.0;
    /// Large controls and comfortable drag targets.
    pub const LG: f32 = 48.0;
}

/// Desktop playback bar. Keep seek geometry independent of hover state.
pub mod player {
    use super::{control, space};
    pub const COVER: f32 = 44.0;
    pub const COVER_COMPACT: f32 = control::SM;
    pub const HEIGHT: f32 = control::SM + space::XS + SEEK_HEIGHT + space::XS * 2.0;
    pub const SEEK_HEIGHT: f32 = 20.0;
    pub const TRACK: f32 = 3.0;
    pub const TRACK_ACTIVE: f32 = 4.0;
    pub const KNOB: f32 = 10.0;
    pub const TIME_WIDTH: f32 = 40.0;
    pub const TIME_GAP: f32 = space::SM;
    pub const MIN_CONTROLS: f32 = 260.0;
    pub const MAX_CONTROLS: f32 = 480.0;
    pub const MIN_ALBUM_WIDTH: f32 = 48.0;
    pub const MIN_FAVORITE_WIDTH: f32 = 176.0;
    pub const MIN_COVER_WIDTH: f32 = 132.0;
    pub const MIN_COMPACT_WIDTH: f32 = 96.0;
}

/// Centered track-info popover (details and lyrics inspection).
pub mod track_info {
    pub const DEFAULT_WIDTH: f32 = 376.0;
    pub const MIN_WIDTH: f32 = 280.0;
    pub const ARTWORK: f32 = 60.0;
    pub const PREVIEW_MIN_HEIGHT: f32 = 88.0;
    pub const PREVIEW_SCROLL_MIN: f32 = 150.0;
    pub const PREVIEW_SCROLL_MAX: f32 = 224.0;
    pub const PREVIEW_SCROLL_DEFAULT: f32 = 210.0;
    pub const PREVIEW_CHROME_RESERVE: f32 = 380.0;
}

/// Shared alignment inside collection panels, relative to the panel padding.
pub mod collection {
    pub const TOP: f32 = super::space::LG;
    pub const INSET: f32 = super::space::MD;
    pub const TOOLBAR_GAP: f32 = super::space::SM;
    pub const CARD_PAD_Y: f32 = super::space::SM;
}

/// The album header shrinks with the artwork in compact panels.
pub mod album {
    pub const DETAIL_HEADER: f32 = 176.0;
    pub const DETAIL_COVER_COMPACT: f32 = 120.0;
}

/// Playlist gallery and anchored name editor.
pub mod playlist {
    pub const CARD_MIN: f32 = 184.0;
    pub const CARD_MAX: f32 = 224.0;
    pub const DETAIL_COVER_MIN_WIDTH: f32 = 420.0;
    pub const DETAIL_COVER: f32 = 152.0;
    pub const DETAIL_TITLE: f32 = 34.0;
    pub const DETAIL_RECORD_RATIO: f32 = 1.22;
    pub const DETAIL_INFO_HEIGHT: f32 = 132.0;
    pub const DETAIL_INFO_COMPACT: f32 = 108.0;
    pub const DETAIL_PLAY_WIDTH: f32 = 116.0;
    pub const DETAIL_ACTIONS_MIN: f32 =
        DETAIL_PLAY_WIDTH + 3.0 * (super::control::SM + super::space::SM);
    pub const DETAIL_COVER_COMPACT: f32 = 104.0;
    pub const SLEEVE_MAX: f32 = 248.0;
    pub const EDITOR_MAX: f32 = 360.0;
}

/// Search stays usable when the queue reduces the content width.
pub mod search {
    pub const MIN_WIDTH: f32 = 216.0;
    pub const MAX_WIDTH: f32 = 320.0;
    pub const SUMMARY_MIN: f32 = 96.0;
}

/// Track table breakpoints and preferred column widths.
pub mod track_table {
    pub const ROW_HEIGHT: f32 = super::control::MD;
    pub const ROW_GAP: f32 = super::space::XXS;
    pub const HEADER_HEIGHT: f32 = 30.0;
    pub const MENU_WIDTH: f32 = 224.0;
    pub const ALBUM_MIN_WIDTH: f32 = 640.0;
    pub const DURATION: f32 = 70.0;
}

/// Equalizer analyzer dimensions in logical pixels.
pub mod analyzer {
    pub const HEIGHT: f32 = 136.0;
    pub const GRID: f32 = 0.5;
    pub const ROW_PITCH: f32 = 4.0;
    pub const ROW_GAP: f32 = 1.0;
    pub const COLUMN_GAP_MIN: f32 = 1.0;
    pub const COLUMN_GAP_MAX: f32 = 2.0;
    pub const STRIP_MIN: f32 = 36.0;
    pub const RESPONSE: f32 = 2.0;
    pub const NODE: f32 = 6.0;
    pub const HALO: f32 = 14.0;
}
