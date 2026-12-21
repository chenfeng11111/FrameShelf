//! Shared UI components: buttons, inputs, checkboxes, chips, stars, progress bars.
//!
//! Styling follows the `rune-kit` neutral palette: raised controls use the card surface
//! with a hairline border, primary actions use the high-contrast ink surface, and
//! pointers get soft hover/press overlays from the shared theme tokens.

use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, col, el, row, text};

use crate::theme::{self, RADIUS_SURFACE};

pub fn button(
    key: &'static str,
    label: &str,
    caption: impl Into<String>,
    primary: bool,
    enabled: bool,
    t: Theme,
    _accent: Color,
) -> El {
    let caption = caption.into();
    let background = if !enabled {
        if primary { t.control_off } else { t.card }
    } else if primary {
        t.text
    } else {
        t.card
    };
    let foreground = if !enabled {
        t.text_secondary
    } else if primary {
        t.card
    } else {
        t.text
    };
    let hover_fill = t.text.mix(t.bg, 0.12);
    let press_fill = t.text.mix(t.bg, 0.22);
    let mut base = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .focusable(enabled)
        .press_on_return()
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .h(28.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(background)
        .border(1.0, if primary && enabled { t.text } else { t.card_border });
    if enabled {
        base = if primary {
            base.hover_fill(hover_fill).press_fill(press_fill)
        } else {
            base.hover(t.hover).press(t.press)
        }
        .shadow(1.0, 1.5, t.shadow_soft);
    }
    base.disabled(!enabled)
        .child(text(caption).font(type_::LABEL).color(foreground))
}

pub fn small_button(
    key: &'static str,
    label: &str,
    caption: impl Into<String>,
    enabled: bool,
    t: Theme,
) -> El {
    button(key, label, caption, false, enabled, t, t.text)
}

pub fn danger_button(
    key: &'static str,
    label: &str,
    caption: impl Into<String>,
    enabled: bool,
    t: Theme,
    danger: Color,
) -> El {
    let caption = caption.into();
    let mut base = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .focusable(enabled)
        .press_on_return()
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .h(28.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border);
    if enabled {
        base = base
            .hover(t.hover)
            .press(t.press)
            .shadow(1.0, 1.5, t.shadow_soft);
    }
    base.disabled(!enabled)
        .child(text(caption).font(type_::LABEL).color(if enabled {
            danger
        } else {
            t.text_secondary
        }))
}

/// Shared style for every button that opens a dropdown menu or popup panel.
///
/// Keeps dropdown triggers aligned with the neutral raised-button look: card surface,
/// hairline border, trailing chevron, and the same hover/press/shadow feedback.
pub fn dropdown_trigger(
    key: impl Into<String>,
    role: &'static str,
    label: impl Into<String>,
    caption: impl Into<String>,
    enabled: bool,
    active: bool,
    t: Theme,
    accent: Color,
) -> El {
    let caption = caption.into();
    let background = if active { accent.alpha(0.16) } else { t.card };
    let border = if active { accent } else { t.card_border };
    let foreground = if enabled { t.text } else { t.text_secondary };
    let caret = if active {
        accent
    } else if enabled {
        t.text_secondary
    } else {
        t.text_secondary
    };
    let mut base = el()
        .key(key.into())
        .role(role)
        .label(label.into())
        .focusable(enabled)
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .justify_between()
        .items_center()
        .radius(radius::SM)
        .fill(background)
        .border(1.0, border);
    if enabled {
        base = base
            .hover(t.hover)
            .press(t.press)
            .shadow(1.0, 1.5, t.shadow_soft);
    }
    base.disabled(!enabled)
        .child(
            text(caption)
                .font(type_::LABEL)
                .color(foreground)
                .truncate(),
        )
        .child(text("▾").font(theme::CAPTION).color(caret))
}

pub fn section_heading(caption: impl Into<String>, t: Theme) -> El {
    let caption: String = caption.into();
    text(caption).font(type_::SECTION).color(t.text_secondary)
}

pub fn checkbox(
    key: impl Into<String>,
    label: impl Into<String>,
    caption: impl Into<String>,
    checked: bool,
    t: Theme,
    accent: Color,
) -> El {
    let caption = caption.into();
    row()
        .key(key.into())
        .role("checkbox")
        .label(label.into())
        .checked(checked)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .items_center()
        .gap(8.0)
        .h(24.0)
        .child(
            el().size(16.0, 16.0)
                .radius(4.0)
                .fill(if checked { accent } else { t.card })
                .border(1.0, if checked { accent } else { t.separator })
                .center()
                .child(
                    text(if checked { "✓" } else { "" })
                        .font(type_::LABEL)
                        .color(t.card),
                ),
        )
        .child(text(caption).font(type_::BODY).color(t.text).truncate())
}

pub fn chip(
    key: impl Into<String>,
    caption: impl Into<String>,
    selected: bool,
    t: Theme,
    accent: Color,
) -> El {
    let caption: String = caption.into();
    el().key(key.into())
        .h(22.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(if selected {
            accent.alpha(0.16)
        } else {
            t.control_track
        })
        .border(1.0, if selected { accent } else { t.card_border })
        .child(
            text(caption)
                .font(type_::LABEL)
                .color(if selected { accent } else { t.text }),
        )
}

pub fn progress_bar(
    key: &'static str,
    percent: f64,
    indeterminate: bool,
    t: Theme,
    accent: Color,
) -> El {
    let width = 160.0_f32;
    let fill_width = if indeterminate {
        width * 0.35
    } else {
        width * (percent.clamp(0.0, 100.0) as f32 / 100.0)
    };
    el().key(key)
        .role("progressbar")
        .label("进度")
        .range_value(percent.clamp(0.0, 100.0), 0.0, 100.0)
        .w(width)
        .h(8.0)
        .radius(4.0)
        .fill(t.control_track)
        .child(
            el().w(fill_width.max(2.0))
                .h(8.0)
                .radius(4.0)
                .fill(accent),
        )
}

pub fn field_label(caption: impl Into<String>, t: Theme) -> El {
    let caption: String = caption.into();
    text(caption)
        .font(type_::LABEL)
        .color(t.text_secondary)
        .w(92.0)
}

/// Compact label column used by the detail panel (legacy width 56).
pub fn compact_field_label(caption: impl Into<String>, t: Theme) -> El {
    let caption: String = caption.into();
    text(caption)
        .font(type_::LABEL)
        .color(t.text_secondary)
        .w(56.0)
}

/// Flat, borderless ghost text button used by tag manager rows.
pub fn flat_button(
    key: impl Into<String>,
    label: impl Into<String>,
    caption: impl Into<String>,
    danger: bool,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let caption = caption.into();
    let label = label.into();
    let foreground = if danger {
        theme::danger(dark)
    } else {
        accent
    };
    el().key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover(t.hover)
        .press(t.press)
        .child(text(caption).font(type_::LABEL).color(foreground))
}

pub fn info_text(caption: impl Into<String>, t: Theme) -> El {
    let caption: String = caption.into();
    text(caption).font(type_::BODY).color(t.text).truncate()
}

pub fn divider(t: Theme) -> El {
    el().w_full().h(1.0).fill(t.separator)
}

pub fn vertical_separator(t: Theme) -> El {
    el().w(1.0).h_full().fill(t.separator)
}

pub fn panel(key: &'static str, label: &str, t: Theme) -> El {
    col()
        .key(key)
        .role("region")
        .label(label)
        .gap(8.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(RADIUS_SURFACE)
}

/// 为滚动视口附加常显垂直滚动条：内容可滚动时始终显示，内容未溢出时自动隐藏。
/// 滚动条使用独立占位的 gutter，并在右侧预留出轨道宽度，避免覆盖视口内容。
pub fn with_scrollbar(viewport: El, dark: bool) -> El {
    use rune_kit_core::{ScrollBar as _, ScrollBarStyle};
    use rune::tok;

    let t = tok::theme(dark);
    let style = ScrollBarStyle::native(t.text_secondary.alpha(0.35), t.text_secondary.alpha(0.65))
        .gutter()
        .always_visible()
        .thumb_press(t.text_secondary.alpha(0.8));
    let gutter = style.strip();
    viewport.scroll_bar_styled(style).pr(gutter)
}
