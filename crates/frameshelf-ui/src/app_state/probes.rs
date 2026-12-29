use std::cell::Cell;

#[derive(Default)]
pub struct LayoutProbe {
    pub pane_total: Cell<f32>,
    pub column_height: Cell<f32>,
    pub left_avail: Cell<f32>,
    pub right_avail: Cell<f32>,
    pub center_width: Cell<f32>,
    /// Actual laid-out width of the virtual card grid; drives the auto-flow column count.
    pub grid_width: Cell<f32>,
    pub grid_viewport_h: Cell<f32>,
    pub dialog_size: Cell<(f32, f32)>,
    pub window_size: Cell<(f32, f32)>,
    pub duplicate_left_width: Cell<f32>,
    /// Actual rect of the browse tag-filter dropdown button, used to anchor its popup.
    pub tag_filter_rect: Cell<[f32; 4]>,
    /// Actual rect of the browse sort dropdown button, used to anchor its popup.
    pub sort_rect: Cell<[f32; 4]>,
    /// Available image preview area (logical points), used for zoom/pan clamping.
    pub preview_image_size: Cell<(f32, f32)>,
}

#[derive(Default)]
pub struct ScrollProbe {
    pub y: Cell<f64>,
    pub max_y: Cell<f64>,
    pub viewport_h: Cell<f32>,
}
