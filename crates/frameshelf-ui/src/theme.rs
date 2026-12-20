//! Rune design tokens and semantic helpers.
//!
//! Colours come from `rune::tok::theme`; status, focus and selection colours follow the
//! `rune-kit` neutral palette (OKLCH state tints) so the whole app shares one look.

use frameshelf_core::models::AppTheme;
use rune::tok::{self, Theme};
use rune::{Color, ColorScheme, TextStyle, oklch, oklcha};

/// Shared font for expand/collapse triangle arrows across trees and lists.
pub const ARROW_FONT: TextStyle = TextStyle::new(12.0, 600.0);
/// Theme toggle glyph (sun / moon) in the toolbar.
pub const ICON_FONT: TextStyle = TextStyle::new(15.0, 500.0).lh(18.0);

/// Small caption text (11/16), matching Rune's compact label scale.
pub const CAPTION: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0);
/// Medium-weight caption text (11/16).
pub const CAPTION_MEDIUM: TextStyle = TextStyle::new(11.0, 500.0).lh(16.0);
/// Semibold section caption (11/16).
pub const CAPTION_STRONG: TextStyle = TextStyle::new(11.0, 600.0).lh(16.0);
/// Tiny badge/meta text (10/14).
pub const MICRO: TextStyle = TextStyle::new(10.0, 500.0).lh(14.0);
/// Tiny semibold badge text (10/14).
pub const MICRO_STRONG: TextStyle = TextStyle::new(10.0, 600.0).lh(14.0);
/// Dialog title (15/20), matching Rune Kit dialogs with a description.
pub const DIALOG_TITLE: TextStyle = TextStyle::new(15.0, 600.0).lh(20.0);
/// Display heading (16/24).
pub const DISPLAY: TextStyle = TextStyle::new(16.0, 600.0).lh(24.0);
/// Medium-weight body copy (13/20).
pub const BODY_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0);
/// Large star glyph (18/22).
pub const STAR_FONT: TextStyle = TextStyle::new(18.0, 400.0).lh(22.0);
/// Large extension placeholder on an unloaded thumbnail (18/24).
pub const PLACEHOLDER_FONT: TextStyle = TextStyle::new(18.0, 600.0).lh(24.0);

/// Control radius for buttons, inputs and compact rows.
pub const RADIUS_CONTROL: f32 = tok::radius::SM;
/// Surface radius for panels and cards.
pub const RADIUS_SURFACE: f32 = tok::radius::MD;
/// Overlay radius for dialogs.
pub const RADIUS_OVERLAY: f32 = tok::radius::LG;

pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color { r, g, b, a }
}

/// 把应用主题映射为 Rune 原生窗口外观，使标题栏、原生菜单与页面配色一致。
pub const fn color_scheme(theme: AppTheme) -> ColorScheme {
    match theme {
        AppTheme::Light => ColorScheme::Light,
        AppTheme::Dark => ColorScheme::Dark,
    }
}

pub fn accent(dark: bool) -> Color {
    tok::accent(0, dark)
}

pub fn secondary_accent(dark: bool) -> Color {
    tok::accent(1, dark)
}

fn state_fg(dark: bool, hue: f32) -> Color {
    oklch(if dark { 0.75 } else { 0.5 }, 0.15, hue)
}

fn state_bg(dark: bool, hue: f32) -> Color {
    oklcha(if dark { 0.3 } else { 0.95 }, 0.04, hue, 1.0)
}

fn state_border(dark: bool, hue: f32) -> Color {
    oklch(if dark { 0.4 } else { 0.85 }, 0.08, hue)
}

/// Keyboard focus ring colour (Rune neutral blue).
pub fn focus(dark: bool) -> Color {
    oklch(if dark { 0.70 } else { 0.58 }, 0.15, 264.0)
}

pub fn danger(dark: bool) -> Color {
    state_fg(dark, 25.0)
}

pub fn danger_bg(dark: bool) -> Color {
    state_bg(dark, 25.0)
}

pub fn danger_border(dark: bool) -> Color {
    state_border(dark, 25.0)
}

pub fn warning(dark: bool) -> Color {
    state_fg(dark, 80.0)
}

pub fn success(dark: bool) -> Color {
    state_fg(dark, 150.0)
}

pub fn info(dark: bool) -> Color {
    state_fg(dark, 256.0)
}

pub fn info_bg(dark: bool) -> Color {
    state_bg(dark, 256.0)
}

/// Rating stars and the rating-note dot use the warning hue, matching Rune's semantic palette.
pub fn star(dark: bool) -> Color {
    warning(dark)
}

/// Raised tile surface for previews and thumbnails (`layer_02` in Rune neutral).
pub fn tile(dark: bool) -> Color {
    tok::theme(dark).control_track
}

/// Secondary text colour.
pub fn muted(dark: bool) -> Color {
    tok::theme(dark).text_secondary
}

pub fn missing_fill(dark: bool) -> Color {
    danger_bg(dark)
}

pub fn missing_border(dark: bool) -> Color {
    danger_border(dark)
}

pub fn keep_row_fill(dark: bool) -> Color {
    info_bg(dark)
}

pub fn remove_row_fill(dark: bool) -> Color {
    danger_bg(dark)
}

/// Modal scrim colour (Rune neutral `scrim`).
pub fn backdrop() -> Color {
    Color::BLACK.alpha(0.32)
}

pub fn card(t: Theme) -> Theme {
    t
}
