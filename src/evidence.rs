use regex::Regex;
use std::collections::BTreeMap;

pub fn frequencies([before, after]: [String; 2]) -> String {
    // Remove only recognized volatile fields. Preserve application codes and quantities.
    let volatile=Regex::new(r"(?i)(?:\b(?:\d{4}-\d\d-\d\d[T ])?\d\d:\d\d:\d\d(?:[.,]\d+)?Z?\b)|(?:\b(?:trace[_-]?id|request[_-]?id|span[_-]?id|timestamp)\s*[:=]\s*[\w.:-]+)").unwrap();
    let mut counts = BTreeMap::new();
    let rows = [
        before.lines().collect::<Vec<_>>(),
        after.lines().collect::<Vec<_>>(),
    ];
    for (side, source) in rows.iter().enumerate() {
        for (index, &line) in source.iter().enumerate() {
            let signature = volatile.replace_all(line, "…").into_owned();
            let entry = counts.entry(signature).or_insert(([0i32; 2], [0usize; 2]));
            entry.0[side] += 1;
            entry.1[side] = index + 1;
        }
    }
    let mut changed = counts
        .into_iter()
        .filter(|(_, (count, _))| count[0] != count[1])
        .collect::<Vec<_>>();
    changed.sort_by_key(|(_, (count, _))| std::cmp::Reverse((count[1] - count[0]).abs()));
    let mut report = format!(
        "{} changed patterns · pinned and current filtered windows\nCounts may reflect log rotation or lines leaving the window.\n\nBefore   Now   Change   Message\n",
        changed.len()
    );
    for (message, ([a, b], [old, new])) in changed {
        report.push_str(&format!("{a:>6} {b:>5} {:+8}   {message}\n", b - a));
        if a > 0 {
            report.push_str(&format!("   Baseline #{old}   {}\n", rows[0][old - 1]));
        }
        if b > 0 {
            report.push_str(&format!("   Current  #{new}   {}\n", rows[1][new - 1]));
        }
    }
    report
}

pub fn redact(report: &str, pattern: &str) -> Result<String, String> {
    if pattern.is_empty() || pattern.len() > 1024 {
        return Err("Enter a nonempty regex under 1 KiB.".into());
    }
    let regex = regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| e.to_string())?;
    let mut aliases = BTreeMap::new();
    let mut result = String::new();
    let mut end = 0;
    for hit in regex.find_iter(report) {
        if hit.is_empty() {
            return Err("Choose a pattern matching nonempty values.".into());
        }
        let next = aliases.len() + 1;
        let number = aliases.entry(hit.as_str()).or_insert(next);
        result.push_str(&report[end..hit.start()]);
        result.push_str(&format!("[redacted {number}]"));
        end = hit.end();
        if next > 20000 {
            return Err("Choose a narrower pattern.".into());
        }
    }
    if aliases.is_empty() {
        return Err("The pattern matched nothing. Check the selected change.".into());
    }
    result.push_str(&report[end..]);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_and_counts_keep_correspondence() {
        let stripped = redact("abc@a.xyz  def@a.xyz  abc@a.xyz", r"\w+@a\.xyz").unwrap();
        assert_eq!(stripped, "[redacted 1]  [redacted 2]  [redacted 1]");
        let report = frequencies([
            "11:00:00 ERR requestId=one 503\n".into(),
            "12:00:00 ERR requestId=two 503\n12:00:01 ERR requestId=three 503\n".into(),
        ]);
        assert!(
            report.contains("1 changed patterns")
                && report.contains("+1")
                && report.contains("requestId=three")
        );
    }
}
