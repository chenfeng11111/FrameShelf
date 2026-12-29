use crate::models::DuplicateScanOptions;

/// 画面相似度容差选择框中的一个选项：最低相似度百分比与其显示文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureToleranceOption {
    /// 两个画面至少需要达到的相似度百分比。
    pub percent: i32,
    /// 显示在选择框中的文字。
    pub label: &'static str,
}

/// 画面相似度容差选项，按严格程度从高到低排列：完全相同、95%、90%。
pub const PICTURE_TOLERANCE_OPTIONS: [PictureToleranceOption; 3] = [
    PictureToleranceOption {
        percent: 100,
        label: "完全相同",
    },
    PictureToleranceOption {
        percent: 95,
        label: "95%",
    },
    PictureToleranceOption {
        percent: 90,
        label: "90%",
    },
];

/// 画面比对中仍算作相似的最低相似度百分比；默认 90%。
pub fn default_picture_tolerance_percent() -> i32 {
    DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT
}

/// 弹窗初始使用的画面容差选项：与
/// [`DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT`] 匹配的选项。
pub fn default_picture_tolerance() -> PictureToleranceOption {
    PICTURE_TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.percent == DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT)
        .unwrap_or(PICTURE_TOLERANCE_OPTIONS[PICTURE_TOLERANCE_OPTIONS.len() - 1])
}

/// 返回与给定百分比匹配的画面容差选项；没有完全匹配时返回不超过它的最大选项，
/// 小于最小选项时回退到最小选项（90%）。
pub fn resolve_picture_tolerance(percent: i32) -> PictureToleranceOption {
    if let Some(exact) = PICTURE_TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.percent == percent)
    {
        return exact;
    }

    let mut best: Option<PictureToleranceOption> = None;

    for option in PICTURE_TOLERANCE_OPTIONS {
        if option.percent <= percent && best.is_none_or(|current| option.percent > current.percent)
        {
            best = Some(option);
        }
    }

    best.unwrap_or_else(|| {
        PICTURE_TOLERANCE_OPTIONS
            .iter()
            .copied()
            .min_by_key(|option| option.percent)
            .unwrap_or(PictureToleranceOption {
                percent: DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT,
                label: "90%",
            })
    })
}

/// 容差选择框中的一个选项：允许的时长差与其显示文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateToleranceOption {
    /// 分组内最短与最长成员之间允许的最大差值（毫秒）。
    pub tolerance_ms: i64,
    /// 显示在选择框中的文字。
    pub label: &'static str,
}

/// 弹窗提供的容差选项，按容差升序排列；最大的一项为默认值。
pub const TOLERANCE_OPTIONS: [DuplicateToleranceOption; 6] = [
    DuplicateToleranceOption {
        tolerance_ms: 0,
        label: "严格相同",
    },
    DuplicateToleranceOption {
        tolerance_ms: 50,
        label: "±0.05 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 100,
        label: "±0.1 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 200,
        label: "±0.2 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 500,
        label: "±0.5 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 1_000,
        label: "±1 秒（推荐）",
    },
];

/// 弹窗初始使用的选项：与 [`DuplicateScanOptions::DEFAULT_TOLERANCE_MS`] 匹配的选项。
pub fn default_tolerance() -> DuplicateToleranceOption {
    TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.tolerance_ms == DuplicateScanOptions::DEFAULT_TOLERANCE_MS)
        .unwrap_or(TOLERANCE_OPTIONS[0])
}

/// 弹窗提供的最大容差。若某个视频的时长与其他所有视频的差都超过该值，它永远进不了任何分组，
/// 因此其画面也无需比对。
pub fn max_tolerance_ms() -> i64 {
    TOLERANCE_OPTIONS
        .iter()
        .map(|option| option.tolerance_ms)
        .max()
        .unwrap_or(0)
}

/// 返回与给定容差匹配的选项；没有完全匹配时返回不超过它的最大选项。
///
/// 负值与其他小于最小容差的值回退到第一个选项（0 毫秒）。
pub fn resolve_tolerance(tolerance_ms: i64) -> DuplicateToleranceOption {
    if let Some(exact) = TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.tolerance_ms == tolerance_ms)
    {
        return exact;
    }

    let mut best = TOLERANCE_OPTIONS[0];

    for option in TOLERANCE_OPTIONS {
        if option.tolerance_ms <= tolerance_ms && option.tolerance_ms >= best.tolerance_ms {
            best = option;
        }
    }

    best
}
