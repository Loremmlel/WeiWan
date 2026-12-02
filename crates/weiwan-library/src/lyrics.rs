use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub ms: u64,
    pub text: String,
    pub translation: String,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub plain: String,
    pub offset: i64,
}

pub fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, skip)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(&bytes[skip..])
            .0
            .into_owned();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    encoding_rs::GB18030
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

fn stamp(s: &str) -> Option<u64> {
    let (min, sec) = s.split_once(':')?;
    let (sec, frac) = sec.split_once('.').unwrap_or((sec, ""));
    if min.is_empty()
        || sec.len() != 2
        || frac.len() > 3
        || ![min, sec, frac]
            .iter()
            .all(|v| v.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let sec: u64 = sec.parse().ok()?;
    if sec >= 60 {
        return None;
    }
    min.parse::<u64>().ok()?.checked_mul(60000)?.checked_add(
        sec * 1000 + frac.parse::<u64>().unwrap_or(0) * 10_u64.pow((3 - frac.len()) as u32),
    )
}

fn strip_word_stamps(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        if let Some((time, tail)) = after.split_once('>')
            && stamp(time).is_some()
        {
            rest = tail;
        } else {
            out.push('<');
            rest = after;
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

impl Lyrics {
    pub fn parse(text: &str) -> Self {
        let mut result = Self::default();
        let mut groups: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        let mut plain = Vec::new();
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let mut line = raw.trim();
            let lower = line.to_ascii_lowercase();
            if let Some(v) = lower
                .strip_prefix("[offset:")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.trim().parse().ok())
            {
                result.offset = v;
                continue;
            }
            if ["[ti:", "[ar:", "[al:", "[by:", "[re:", "[ve:"]
                .iter()
                .any(|p| lower.starts_with(p))
            {
                continue;
            }
            let mut times = Vec::new();
            while let Some((tag, tail)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) {
                let Some(time) = stamp(tag) else { break };
                times.push(time);
                line = tail;
            }
            let line = strip_word_stamps(line);
            if times.is_empty() {
                plain.push(line);
            } else {
                for time in times {
                    groups.entry(time).or_default().push(line.clone());
                }
            }
        }
        result.plain = plain.join("\n").trim().to_owned();
        result.lines = groups
            .into_iter()
            .map(|(ms, parts)| Line {
                ms,
                text: parts[0].clone(),
                translation: parts[1..].join("\n"),
            })
            .collect();
        result
    }
    pub fn target_ms(&self, index: usize, user_offset: i64) -> Option<u64> {
        self.lines.get(index).map(|l| {
            l.ms.saturating_add_signed(self.offset.saturating_add(user_offset).saturating_neg())
        })
    }
    pub fn active(&self, position: u64, user_offset: i64) -> Option<usize> {
        let t = i128::from(position) + i128::from(self.offset) + i128::from(user_offset);
        self.lines
            .partition_point(|l| i128::from(l.ms) <= t)
            .checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_translation_offsets_and_plain() {
        let l = Lyrics::parse(
            "[ti:x]\n[offset:+100]\n[00:01.20][01:30.02]<00:01.2>夜 [Live]\n[00:01.200]Night",
        );
        assert_eq!(
            (
                l.lines.len(),
                l.lines[0].text.as_str(),
                l.lines[0].translation.as_str()
            ),
            (2, "夜 [Live]", "Night")
        );
        assert_eq!(l.active(599, 500), None);
        assert_eq!(l.active(600, 500), Some(0));
        assert_eq!(l.target_ms(0, 500), Some(600));
        assert_eq!(Lyrics::parse("第一行\n第二行").plain, "第一行\n第二行");
        assert_eq!(Lyrics::parse("[00:00.00]晚半秒").active(0, -500), None);
        let uppercase = Lyrics::parse("[OFFSET:+500]\n[00:01.00]一行");
        assert_eq!(uppercase.target_ms(0, 0), Some(500));
        assert!(uppercase.plain.is_empty());
        assert_eq!(decode(&[0xff, 0xfe, 0x41, 0]), "A");
    }
}
