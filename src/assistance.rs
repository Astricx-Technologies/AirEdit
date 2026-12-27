//! On-demand extractive summary using a bounded sentence similarity graph.
//! No model download, background process or communication outside the app.
use std::collections::HashSet;
pub fn summarize(input: &str) -> Result<String, String> {
    if input.len() > 128 << 10 {
        return Err("Select up to 128 KiB.".into());
    }
    let mut seen = HashSet::new();
    let lines: Vec<_> = input
        .split_inclusive(['\n', '.', '?', '!', '।', '。', '！', '？'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && seen.insert(*s))
        .take(257)
        .collect();
    let n = lines.len();
    if !(3..=256).contains(&n) {
        return Err("Select 3 to 256 distinct sentences.".into());
    }
    let words: Vec<HashSet<String>> = lines
        .iter()
        .map(|s| {
            s.split(|c: char| !c.is_alphanumeric())
                .filter(|s| s.chars().count() > 2 && s.len() < 128)
                .take(80)
                .map(str::to_lowercase)
                .collect()
        })
        .collect();
    let mut graph = vec![vec![]; n];
    let mut total = vec![0.; n];
    for i in 0..n {
        for j in 0..i {
            let shared = words[i].intersection(&words[j]).count();
            if shared == 0 {
                continue;
            }
            let weight = (shared as f64) / ((words[i].len() * words[j].len()) as f64).sqrt();
            graph[i].push((j, weight));
            graph[j].push((i, weight));
            total[i] += weight;
            total[j] += weight;
        }
    }
    let mut rank = vec![1.; n];
    for _ in 0..16 {
        let mut next = vec![0.15; n];
        for (i, neighbors) in graph.iter().enumerate() {
            for &(j, weight) in neighbors {
                next[j] += 0.85 * rank[i] * weight / total[i]
            }
        }
        rank = next;
    }
    let mut top: Vec<_> = (0..n).collect();
    top.sort_by(|&a, &b| rank[b].total_cmp(&rank[a]));
    top.truncate(n.div_ceil(4).clamp(2, 5));
    top.sort_unstable();
    Ok(top
        .iter()
        .map(|&i| lines[i])
        .collect::<Vec<_>>()
        .join("\n\n"))
}
#[test]
fn output_uses_original_sentences_in_order() {
    let s = "Our cargo shipment arrived. The price of cargo rose. New shipment prices changed. Other news.";
    let result = summarize(s).unwrap();
    let positions: Vec<_> = result.split("\n\n").map(|x| s.find(x).unwrap()).collect();
    assert_eq!(positions.len(), 2);
    assert!(positions[0] < positions[1]);
    assert!(summarize(&"a".repeat(150000)).is_err());
}
