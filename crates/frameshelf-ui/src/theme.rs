//! Rune theme tokens aligned with the legacy `Theme.xaml` palette semantics.

use rune::Color;
use rune::tok::{self, Theme};

/// Shared font for expand/collapse triangle arrows across trees and lists.
pub const ARROW_FONT: rune::TextStyle = rune::TextStyle::new(16.0, 600.0);

pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color { r, g, b, a }
}

pub fn accent(dark: bool) -> Color {
    tok::accent(0, dark)
}

pub fn secondary_accent(dark: bool) -> Color {
    tok::accent(1, dark)
}

pub fn danger(dark: bool) -> Color {
    if dark {
        rgba(0.86, 0.36, 0.36, 1.0)
    } else {
        rgba(0.76, 0.20, 0.20, 1.0)
    }
}

pub fn warning(dark: bool) -> Color {
    if dark {
        rgba(0.92, 0.70, 0.30, 1.0)
    } else {
        rgba(0.72, 0.48, 0.05, 1.0)
    }
}

pub fn success(dark: bool) -> Color {
    if dark {
        rgba(0.42, 0.78, 0.50, 1.0)
    } else {
        rgba(0.16, 0.56, 0.27, 1.0)
    }
}

pub fn missing_fill(dark: bool) -> Color {
    if dark {
        rgba(0.30, 0.12, 0.12, 1.0)
    } else {
        rgba(0.98, 0.88, 0.88, 1.0)
    }
}

pub fn missing_border(dark: bool) -> Color {
    if dark {
        rgba(0.72, 0.26, 0.26, 1.0)
    } else {
        rgba(0.78, 0.22, 0.22, 1.0)
    }
}

pub fn keep_row_fill(dark: bool) -> Color {
    if dark {
        rgba(0.13, 0.24, 0.36, 1.0)
    } else {
        rgba(0.88, 0.94, 1.0, 1.0)
    }
}

pub fn remove_row_fill(dark: bool) -> Color {
    if dark {
        rgba(0.33, 0.14, 0.14, 1.0)
    } else {
        rgba(1.0, 0.90, 0.90, 1.0)
    }
}

pub fn blue() -> Color {
    rgba(0.28, 0.56, 0.96, 1.0)
}

pub fn backdrop() -> Color {
    rgba(0.0, 0.0, 0.0, 0.48)
}

pub fn card(t: Theme) -> Theme {
    t
}
