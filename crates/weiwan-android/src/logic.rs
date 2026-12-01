use std::ops::Range;

pub(crate) fn mirror_range(total: usize, center: usize, full: bool) -> Range<usize> {
    let count = if full { total } else { total.min(65) };
    let start = center.saturating_sub(32).min(total - count);
    start..start + count
}

fn is_timestamp(tag: &str) -> bool {
    let Some((minutes, rest)) = tag.split_once(':') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (seconds, fraction) = rest
        .split_once('.')
        .map_or((rest, None), |(s, f)| (s, Some(f)));
    digits(minutes)
        && seconds.len() == 2
        && digits(seconds)
        && seconds < "60"
        && fraction.is_none_or(digits)
}

pub(crate) fn first_lyric_line(lyrics: &str) -> &str {
    for line in lyrics.trim_start_matches('\u{feff}').lines() {
        let mut text = line.trim();
        while let Some((tag, rest)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if is_timestamp(tag) {
                text = rest.trim_start();
            } else {
                // LRC metadata is a whole line such as [ar:Artist] or [offset:-200].
                if rest.trim().is_empty()
                    && tag.split_once(':').is_some_and(|(key, _)| {
                        !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic())
                    })
                {
                    text = "";
                }
                break;
            }
        }
        if !text.is_empty() {
            return text;
        }
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_current_track_and_clamps_to_both_ends() {
        for total in [0, 1, 64, 65, 66, 10_000] {
            for center in 0..total.max(1) {
                let r = mirror_range(total, center, false);
                assert_eq!(r.len(), total.min(65));
                assert!(r.end <= total && (total == 0 || r.contains(&center)));
            }
        }
        assert_eq!(mirror_range(10_000, 57, false), 25..90);
        assert_eq!(mirror_range(10_000, 9_999, false), 9_935..10_000);
        assert_eq!(mirror_range(10_000, 900, true), 0..10_000);
    }

    #[test]
    fn lyrics_preserve_bracketed_text_and_skip_only_metadata_and_timestamps() {
        assert_eq!(
            first_lyric_line("\u{feff}[ar:谁]\n[offset:-80]\n[00:01.2][00:02.00]副歌 [Chorus]"),
            "副歌 [Chorus]"
        );
        assert_eq!(first_lyric_line("[01:42][Chorus]"), "[Chorus]");
        assert_eq!(first_lyric_line("第一行 ] 后文"), "第一行 ] 后文");
        assert_eq!(first_lyric_line("[ti:曲名]\n[00:12.00]"), "");
    }
}
