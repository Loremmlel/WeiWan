use std::ops::Range;

pub(crate) fn mirror_range(total: usize, center: usize) -> Range<usize> {
    let count = total.min(65);
    let start = center.saturating_sub(32).min(total - count);
    start..start + count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_current_track_and_clamps_to_both_ends() {
        for total in [0, 1, 64, 65, 66, 10_000] {
            for center in 0..total.max(1) {
                let r = mirror_range(total, center);
                assert_eq!(r.len(), total.min(65));
                assert!(r.end <= total && (total == 0 || r.contains(&center)));
            }
        }
        assert_eq!(mirror_range(10_000, 57), 25..90);
        assert_eq!(mirror_range(10_000, 9_999), 9_935..10_000);
    }
}
