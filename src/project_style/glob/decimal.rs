//! Compile a signed decimal interval as digit prefixes. Work depends on the
//! length of the bounds, never the number of values between them.
use std::fmt::Write;

pub(super) fn range(lo: i64, hi: i64) -> String {
    let mut choices = Vec::new();
    if lo < 0 {
        unsigned(
            &mut choices,
            "-",
            hi.min(-1).unsigned_abs(),
            lo.unsigned_abs(),
        );
    }
    if hi >= 0 {
        unsigned(&mut choices, "", lo.max(0) as u64, hi as u64);
    }
    format!("(?:{})", choices.join("|"))
}

fn unsigned(choices: &mut Vec<String>, sign: &str, lo: u64, hi: u64) {
    let low = lo.to_string();
    let high = hi.to_string();
    for digits in low.len()..=high.len() {
        let lower = if low.len() == digits {
            low.clone()
        } else {
            format!("1{}", "0".repeat(digits - 1))
        };
        let upper = if high.len() == digits {
            high.clone()
        } else {
            "9".repeat(digits)
        };
        let mut part = sign.to_string();
        interval(&mut part, lower.as_bytes(), upper.as_bytes());
        choices.push(part);
    }
}

// Bounds are nonempty, ordered, equal-length ASCII. Keep common digits,
// then split once for each partially covered edge and emit the middle at once.
fn interval(out: &mut String, lo: &[u8], hi: &[u8]) {
    if lo == hi {
        out.extend(lo.iter().copied().map(char::from));
        return;
    }
    if lo[0] == hi[0] {
        out.push(lo[0] as char);
        interval(out, &lo[1..], &hi[1..]);
        return;
    }
    let tail = lo.len() - 1;
    let lower = lo[1..].iter().any(|d| *d != b'0');
    let upper = hi[1..].iter().any(|d| *d != b'9');
    let first = lo[0] + u8::from(lower);
    let last = hi[0] - u8::from(upper);
    if lower || upper {
        out.push_str("(?:");
    }
    if lower {
        out.push(lo[0] as char);
        interval(out, &lo[1..], &[b'9'; 19][..tail]);
        out.push('|');
    }
    if first <= last {
        if first == last {
            out.push(first as char);
        } else {
            write!(out, "[{}-{}]", first as char, last as char).unwrap();
        }
        if tail != 0 {
            write!(out, "[0-9]{{{tail}}}").unwrap();
        }
        if upper {
            out.push('|');
        }
    }
    if upper {
        out.push(hi[0] as char);
        interval(out, &[b'0'; 19][..tail], &hi[1..]);
    }
    if lower || upper {
        out.push(')');
    }
}

#[test]
fn compact_intervals_match_only_canonical_decimal_names() {
    for (lo, hi) in [
        (i64::MIN, i64::MAX),
        (i64::MIN, -1234),
        (0, i64::MAX),
        (-99, 1),
        (-10002, -9989),
        (1218, 1221),
        (119, 23012),
        (5, 120),
        (1, 9),
        (19, 20),
        (980, 1090),
        (-1, 0),
        (0, 1),
    ] {
        let source = range(lo, hi);
        assert!(source.len() < 2048);
        let re = regex::Regex::new(&format!(r"\A{source}\z")).unwrap();
        for n in (-12000..=24000).chain([
            i64::MIN,
            lo,
            hi,
            lo.saturating_sub(1),
            hi.saturating_add(1),
            i64::MAX,
        ]) {
            assert_eq!(
                re.is_match(&n.to_string()),
                (lo..=hi).contains(&n),
                "{n} in {lo}..{hi}"
            );
        }
        for name in [
            "",
            "001",
            "+1",
            "-0",
            "0.1",
            "１２",
            "9223372036854775808",
            "-9223372036854775809",
        ] {
            assert!(!re.is_match(name), "{name} in {lo}..{hi}");
        }
    }
}
