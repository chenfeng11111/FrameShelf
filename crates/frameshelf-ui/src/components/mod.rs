//! Shared UI components: buttons, inputs, checkboxes, chips, stars, progress bars.

use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, col, el, row, text};

pub fn button(
    key: &'static str,
    label: &str,
    caption: impl Into<String>,
    primary: bool,
    enabled: bool,
    t: Theme,
    accent: Color,
) -> El {
    let caption = caption.into();
    let background = if primary { accent } else { t.control_off };
    let foreground = if !enabled {
        t.text_secondary
    } else if primary {
        Color::WHITE
    } else {
        t.text
    };
    el().key(key)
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
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(background)
        .hover_fill(if !enabled {
            background
        } else if primary {
            accent.brightness(1.08)
        } else {
            t.hover
        })
        .press_fill(if primary {
            accent.brightness(0.92)
        } else {
            t.press
        })
        .disabled(!enabled)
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
    el().key(key)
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
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .hover_fill(if enabled {
            danger.alpha(0.14)
        } else {
            t.control_off
        })
        .press_fill(t.press)
        .disabled(!enabled)
        .child(text(caption).font(type_::LABEL).color(if enabled {
            danger
        } else {
            t.text_secondary
        }))
}

pub fn section_heading(caption: impl Into<String>, t: Theme) -> El {
    let caption: String = caption.into();
    text(caption).font(type_::LABEL).color(t.text_secondary)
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
        .gap(6.0)
        .h(24.0)
        .child(
            el().size(16.0, 16.0)
                .radius(3.0)
                .fill(if checked { accent } else { t.bg })
                .border(1.0, if checked { accent } else { t.card_border })
                .center()
                .child(
                    text(if checked { "✓" } else { "" })
                        .font(type_::LABEL)
                        .color(Color::WHITE),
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
        .h(24.0)
        .px(8.0)
        .center()
        .radius(12.0)
        .fill(if selected {
            accent.alpha(0.18)
        } else {
            t.control_off
        })
        .border(1.0, if selected { accent } else { Color::TRANSPARENT })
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
        .h(10.0)
        .radius(5.0)
        .fill(t.control_track)
        .child(el().w(fill_width.max(2.0)).h(10.0).radius(5.0).fill(accent))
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

/// Flat, borderless text button used by tag manager rows (legacy `FlatButtonStyle`).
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
        crate::theme::danger(dark)
    } else {
        accent
    };
    el().key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(22.0)
        .px(5.0)
        .center()
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.hover)
        .press_fill(t.press)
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
        .gap(6.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
}
