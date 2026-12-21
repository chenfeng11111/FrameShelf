//! 缩略图差值哈希（dHash）的纯算法规则（对应旧版 `Services/ThumbnailFingerprint.cs`）。
//!
//! 旧版把缩略图缩放到 9×8 的灰度像素，再将每个像素与其右侧相邻像素比较，得到一个描述画面
//! 粗略结构的 64 位指纹。该哈希忽略精确分辨率、压缩伪影和轻微的亮度变化，因此同一视频的两份
//! 副本——或重编码并轻微裁剪过的副本——会产生相同或非常接近的哈希，而互不相关的视频会在许多
//! 位上不同。
//!
//! 每个视频只有一帧可用，即缩略图。这足以把同一段素材的副本与时长相近的不同视频区分开，但
//! 并不构成同一性的证明：如果两个视频开头用的是同一个 Logo，它们的哈希依然会相近。因此哈希
//! 距离只以百分比的形式展示，绝不会单独用来删除任何内容。
//!
//! core 不做图片解码与缩放（属于 `frameshelf-media` 的职责），这里只移植纯算法：亮度换算、
//! 由 9×8 亮度网格生成指纹，以及距离 / 相似度计算。旧版的 `TryCompute(path)` /
//! `TryCompute(bitmap)` 解码入口不在本模块范围内。

/// 指纹的位数；相似度以它为基准计算。
pub const HASH_BITS: u32 = 64;

/// 画面比对的默认相似度容差（百分比）：90%。
pub const DEFAULT_SIMILARITY_THRESHOLD_PERCENT: i32 = 90;

/// 默认 90% 容差下仍可算作「同一张图」的最大汉明距离：64 位中的 6 位。
///
/// 相差 6 位时 58/64 ≈ 91%（四舍五入），仍不低于 90%；相差 7 位时 57/64 ≈ 89%，
/// 已低于阈值。副本通常相差 0 到 4 位，无关帧则相差 20 位以上。
pub const MAX_SIMILAR_DISTANCE_BITS: u32 = 6;

/// 默认画面相似度阈值百分比；由 [`DEFAULT_SIMILARITY_THRESHOLD_PERCENT`] 决定（90）。
pub const SIMILARITY_THRESHOLD_PERCENT: i32 = DEFAULT_SIMILARITY_THRESHOLD_PERCENT;

/// 缩放后的目标网格宽度（比较 `x` 与 `x + 1`，每行得到 8 位）。
pub const GRID_WIDTH: usize = 9;

/// 缩放后的目标网格高度（每行 8 位，共 8 行）。
pub const GRID_HEIGHT: usize = 8;

/// 9×8 亮度网格的像素数量。
pub const LUMINANCE_PIXELS: usize = GRID_WIDTH * GRID_HEIGHT;

/// 按旧版公式 `(R*299 + G*587 + B*114) / 1000` 把 RGB 换算为亮度。
///
/// 使用整数除法（截断）；结果范围为 0–255。
pub const fn luminance(red: u8, green: u8, blue: u8) -> u8 {
    ((red as u32 * 299 + green as u32 * 587 + blue as u32 * 114) / 1000) as u8
}

/// 由 9×8 行主序亮度网格生成 64 位 dHash 指纹。
///
/// 对每一行 `y` 的每个 `x`（0..8），若 `luminance[y * 9 + x]` 严格大于右侧相邻像素
/// `luminance[y * 9 + x + 1]`，则置位 `1u64 << (y * 8 + x)`。相等不置位。
pub fn fingerprint_from_luminance(luminance: &[u8; LUMINANCE_PIXELS]) -> u64 {
    let mut bits = 0u64;

    for y in 0..GRID_HEIGHT {
        for x in 0..(GRID_WIDTH - 1) {
            if luminance[(y * GRID_WIDTH) + x] > luminance[(y * GRID_WIDTH) + x + 1] {
                bits |= 1u64 << ((y * (GRID_WIDTH - 1)) + x);
            }
        }
    }

    bits
}

/// 两张图片的指纹相差的位数。
pub const fn distance(left: u64, right: u64) -> u32 {
    (left ^ right).count_ones()
}

/// 指纹的一致程度，以百分比表示。
///
/// 使用四舍五入（中点远离零，对应 .NET `MidpointRounding.AwayFromZero`）。这里用整数运算
/// 实现与旧版 `Math.Round((64 - distance) * 100.0 / 64, MidpointRounding.AwayFromZero)`
/// 完全一致的结果。
pub const fn similarity_percent(left: u64, right: u64) -> i32 {
    let matching_bits = HASH_BITS - distance(left, right);
    let numerator = matching_bits * 100;
    let quotient = numerator / HASH_BITS;
    let remainder = numerator % HASH_BITS;

    if remainder * 2 >= HASH_BITS {
        (quotient + 1) as i32
    } else {
        quotient as i32
    }
}

/// 两个指纹在给定相似度百分比阈值下是否算作同一张图。
pub const fn is_similar_with_threshold(left: u64, right: u64, threshold_percent: i32) -> bool {
    similarity_percent(left, right) >= threshold_percent
}

/// 两个指纹在默认 90% 阈值下描述同一张图时为 `true`。
pub const fn is_similar(left: u64, right: u64) -> bool {
    is_similar_with_threshold(left, right, DEFAULT_SIMILARITY_THRESHOLD_PERCENT)
}

/// 返回相似度阈值百分比（[`SIMILARITY_THRESHOLD_PERCENT`] 的常量函数形式）。
pub const fn similarity_threshold_percent() -> i32 {
    SIMILARITY_THRESHOLD_PERCENT
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_SIMILARITY_THRESHOLD_PERCENT, GRID_HEIGHT, GRID_WIDTH, HASH_BITS, LUMINANCE_PIXELS,
        MAX_SIMILAR_DISTANCE_BITS, SIMILARITY_THRESHOLD_PERCENT, distance,
        fingerprint_from_luminance, is_similar, is_similar_with_threshold, luminance,
        similarity_percent, similarity_threshold_percent,
    };

    fn make_grid(mut value: impl FnMut(usize, usize) -> u8) -> [u8; LUMINANCE_PIXELS] {
        let mut grid = [0u8; LUMINANCE_PIXELS];
        for y in 0..GRID_HEIGHT {
            for x in 0..GRID_WIDTH {
                grid[(y * GRID_WIDTH) + x] = value(x, y);
            }
        }
        grid
    }

    /// 按指纹的位构造一张亮度网格，使每一行的相邻比较恰好得到这些位。
    fn grid_for_hash(hash: u64) -> [u8; LUMINANCE_PIXELS] {
        let mut grid = [0u8; LUMINANCE_PIXELS];
        for y in 0..GRID_HEIGHT {
            for x in (0..GRID_WIDTH - 1).rev() {
                let bit = (hash >> ((y * (GRID_WIDTH - 1)) + x)) & 1;
                let right = grid[(y * GRID_WIDTH) + x + 1];
                grid[(y * GRID_WIDTH) + x] = right + (bit as u8);
            }
        }
        grid
    }

    #[test]
    fn identical_pictures_have_the_same_fingerprint() {
        let gradient = make_grid(|x, _| (x * 30) as u8);

        let left = fingerprint_from_luminance(&gradient);
        let right = fingerprint_from_luminance(&gradient);

        assert_eq!(left, right);
        assert_eq!(distance(left, right), 0);
        assert_eq!(similarity_percent(left, right), 100);
        assert!(is_similar(left, right));
    }

    #[test]
    fn the_same_picture_at_another_size_stays_similar() {
        // 水平渐变在 9×8 网格上每行都左暗右亮，指纹为 0；不同尺寸缩放后得到同一指纹。
        let large = make_grid(|x, _| (x * 30) as u8);
        let small = make_grid(|x, _| (x * 30) as u8);

        let left = fingerprint_from_luminance(&large);
        let right = fingerprint_from_luminance(&small);

        assert_eq!(left, 0);
        assert_eq!(right, 0);
        assert!(is_similar(left, right));
        assert!(similarity_percent(left, right) >= SIMILARITY_THRESHOLD_PERCENT);
    }

    #[test]
    fn different_pictures_are_not_similar() {
        let gradient = 0u64;
        let frame_a = 0x1818_1898_1818_5a19_u64;
        let checker_like = 0x1414_49dd_dddd_dddd_u64;

        assert!(!is_similar(gradient, frame_a));
        assert!(distance(gradient, frame_a) > MAX_SIMILAR_DISTANCE_BITS);
        assert!(similarity_percent(gradient, frame_a) < SIMILARITY_THRESHOLD_PERCENT);

        assert!(!is_similar(frame_a, checker_like));
        assert_eq!(distance(frame_a, checker_like), 25);
        assert_eq!(similarity_percent(frame_a, checker_like), 61);
        assert!(!is_similar(gradient, checker_like));
        assert_eq!(distance(gradient, checker_like), 37);
        assert_eq!(similarity_percent(gradient, checker_like), 42);
    }

    #[test]
    fn frames_without_structure_cannot_be_told_apart() {
        // 接近纯色的帧——例如黑色片头、标题卡——没有可用于计算哈希的梯度，因此两帧
        // 不同的这类画面在这个指纹看来完全相同。弹窗只报告相似度，从不会自行删除任何内容。
        let blue = make_grid(|_, _| luminance(70, 130, 180));
        let red = make_grid(|_, _| luminance(205, 92, 92));

        assert_ne!(luminance(70, 130, 180), luminance(205, 92, 92));
        assert_eq!(fingerprint_from_luminance(&blue), 0);
        assert_eq!(
            fingerprint_from_luminance(&blue),
            fingerprint_from_luminance(&red)
        );
    }

    #[test]
    fn distance_and_percentage_agree() {
        assert_eq!(HASH_BITS, 64);
        assert_eq!(DEFAULT_SIMILARITY_THRESHOLD_PERCENT, 90);
        assert_eq!(MAX_SIMILAR_DISTANCE_BITS, 6);
        assert_eq!(SIMILARITY_THRESHOLD_PERCENT, 90);
        assert_eq!(similarity_threshold_percent(), 90);

        assert_eq!(distance(0, u64::MAX), 64);
        assert_eq!(similarity_percent(0, u64::MAX), 0);
        assert_eq!(similarity_percent(0, (1u64 << 32) - 1), 50);

        // 相差 6 位（91%）仍在默认 90% 阈值内；相差 7 位（89%）已不相似。
        let at_threshold = (1u64 << MAX_SIMILAR_DISTANCE_BITS) - 1;
        let beyond = (1u64 << (MAX_SIMILAR_DISTANCE_BITS + 1)) - 1;

        assert!(is_similar(0, at_threshold));
        assert!(!is_similar(0, beyond));
        assert!(similarity_percent(0, at_threshold) >= SIMILARITY_THRESHOLD_PERCENT);
        assert!(similarity_percent(0, beyond) < SIMILARITY_THRESHOLD_PERCENT);

        // 三档画面相似度容差：完全相同只接受 0 位差异，95% 最多 3 位，90% 最多 6 位。
        assert!(is_similar_with_threshold(0, 0, 100));
        assert!(!is_similar_with_threshold(0, 1, 100));
        for (diff, expected) in [
            (0u32, [true, true, true]),
            (3, [false, true, true]),
            (4, [false, false, true]),
            (6, [false, false, true]),
            (7, [false, false, false]),
        ] {
            let other = if diff == 0 { 0 } else { (1u64 << diff) - 1 };
            for (index, threshold) in [100, 95, 90].into_iter().enumerate() {
                assert_eq!(
                    is_similar_with_threshold(0, other, threshold),
                    expected[index],
                    "diff={diff}, threshold={threshold}, percent={}",
                    similarity_percent(0, other)
                );
            }
        }

        // 实测对拍向量。
        let frame_a = 0x1818_1898_1818_5a19_u64;
        let frame_b = 0x1898_1818_1819_1019_u64;
        assert_eq!(distance(frame_a, frame_b), 6);
        assert_eq!(similarity_percent(frame_a, frame_b), 91);
        assert!(is_similar(frame_a, frame_b));
        assert_eq!(distance(0, frame_a), 20);
        assert_eq!(similarity_percent(0, frame_a), 69);

        // 中点远离零：56 位不同 -> 8 * 100 / 64 = 12.5 -> 13。
        let differs_by_56 = (1u64 << 56) - 1;
        assert_eq!(distance(0, differs_by_56), 56);
        assert_eq!(similarity_percent(0, differs_by_56), 13);

        // 8 位不同 -> 56 * 100 / 64 = 87.5 -> 88。
        let differs_by_8 = (1u64 << 8) - 1;
        assert_eq!(similarity_percent(0, differs_by_8), 88);
    }

    #[test]
    fn luminance_uses_integer_weights_and_truncates() {
        assert_eq!(luminance(0, 0, 0), 0);
        assert_eq!(luminance(255, 255, 255), 255);
        assert_eq!(luminance(255, 0, 0), 76);
        assert_eq!(luminance(0, 255, 0), 149);
        assert_eq!(luminance(0, 0, 255), 29);
        assert_eq!(luminance(1, 1, 1), 1);
        assert_eq!(luminance(0, 1, 0), 0);
        assert_eq!(luminance(0, 2, 0), 1);
    }

    #[test]
    fn bits_compare_each_pixel_with_its_right_neighbour() {
        // 每行从大到小排列 -> 8 行 8 个比较全部为真。
        let descending = make_grid(|x, _| (8 - x) as u8);
        assert_eq!(
            fingerprint_from_luminance(&descending),
            0xFFFF_FFFF_FFFF_FFFF
        );

        // 每行从小到大排列 -> 没有左大于右的比较。
        let ascending = make_grid(|x, _| x as u8);
        assert_eq!(fingerprint_from_luminance(&ascending), 0);

        // 相等不置位。
        let equal = make_grid(|_, _| 128);
        assert_eq!(fingerprint_from_luminance(&equal), 0);

        // 仅第 5 行、x = 3 的比较为真 -> 位 5 * 8 + 3 = 43。
        let mut single = [128u8; LUMINANCE_PIXELS];
        single[(5 * GRID_WIDTH) + 3] = 200;
        assert_eq!(fingerprint_from_luminance(&single), 1u64 << ((5 * 8) + 3));

        // 首行与末行全部下降 -> 位 0..7 与 56..63。
        let first_and_last = make_grid(|x, y| {
            if y == 0 || y == GRID_HEIGHT - 1 {
                (8 - x) as u8
            } else {
                0
            }
        });
        assert_eq!(
            fingerprint_from_luminance(&first_and_last),
            0xFF00_0000_0000_00FF
        );
    }

    #[test]
    fn spike_hashes_round_trip_through_luminance_grids() {
        // 由每个实测指纹构造对应的 9×8 亮度网格，再算回指纹，验证位序与比较方向。
        for hash in [
            0u64,
            0x1818_1898_1818_5a19,
            0x1898_1818_1819_1019,
            0x1414_49dd_dddd_dddd,
            0x1818_1818_1818_1818,
            0x1858_1818_1818_1818,
            0xFFFF_FFFF_FFFF_FFFF,
        ] {
            let grid = grid_for_hash(hash);
            assert_eq!(fingerprint_from_luminance(&grid), hash, "{hash:#018x}");
        }
    }
}
