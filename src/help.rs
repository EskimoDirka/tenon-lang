//! `tenon help`: the short reference, or one part of SPEC.md. Text, not JSON.

const SHORT: &str = include_str!("../REFERENCE.md");
const SPEC: &str = include_str!("../SPEC.md");

/// `topic` is empty, a section number of SPEC.md, `vectors`, `pointers`, `avx2`, `sha`, or an error code. `None` if there is nothing on it.
pub fn help(topic: &str) -> Option<String> {
    if topic.is_empty() {
        return Some(SHORT.into());
    }
    let section = |n: &str| {
        let start = SPEC.find(&format!("\n## {n}. "))? + 1;
        let end = SPEC[start..].find("\n## ").map_or(SPEC.len(), |i| start + i + 1);
        Some(SPEC[start..end].to_string())
    };
    if topic.bytes().all(|b| b.is_ascii_digit()) {
        return section(topic);
    }
    if topic == "vectors" {
        return section("14");
    }
    if topic == "pointers" {
        return section("15");
    }
    if topic == "avx2" {
        return section("16");
    }
    if topic == "sha" {
        return section("17");
    }
    let code = format!("`{topic}`");
    let lines: Vec<&str> = SPEC.lines().filter(|l| l.contains(&code)).collect();
    let is_code = topic.starts_with("E-") || topic.starts_with("C-");
    (is_code && !lines.is_empty()).then(|| lines.join("\n") + "\n")
}

/// What can be asked for.
pub fn topics() -> String {
    let titles: Vec<&str> = SPEC.lines().filter_map(|l| l.strip_prefix("## ")).collect();
    format!("no such topic. Give an error code such as E-INV, or a section number: {}", titles.join("; "))
}
