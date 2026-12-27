use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// A stored command snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub id: i64,
    pub title: String,
    pub cmd: String,
    pub tags: Vec<String>,
    pub use_count: i64,
    /// Unix timestamp in seconds.
    pub updated_at: i64,
}

/// Current Unix time in seconds.
pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Trim, lowercase and deduplicate tags, dropping empty ones.
pub fn normalize_tags<I>(tags: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().trim_start_matches('#').to_lowercase();
        if !tag.is_empty() && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// Tags are stored as a comma-separated list; the FTS tokenizer splits on commas.
pub fn tags_to_db(tags: &[String]) -> String {
    tags.join(",")
}

pub fn tags_from_db(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_string)
        .collect()
}

/// Keep at most `max` characters (including the trailing ellipsis).
pub fn truncate_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_tags_trims_lowercases_and_dedupes() {
        let tags = normalize_tags([
            " Docker ".to_string(),
            "#GHCR".to_string(),
            "docker".to_string(),
            "  ".to_string(),
        ]);
        assert_eq!(tags, vec!["docker", "ghcr"]);
    }

    #[test]
    fn tags_roundtrip_through_db_representation() {
        let tags = vec!["docker".to_string(), "ghcr".to_string()];
        assert_eq!(tags_from_db(&tags_to_db(&tags)), tags);
        assert!(tags_from_db("").is_empty());
        assert_eq!(tags_from_db("git, ,cli"), vec!["git", "cli"]);
    }

    #[test]
    fn truncate_chars_never_exceeds_the_limit() {
        assert_eq!(truncate_chars("hello", 5), "hello");
        assert_eq!(truncate_chars("hello world", 8), "hello w…");
        assert_eq!(truncate_chars("ação longa", 6), "ação …");
        assert_eq!(truncate_chars("abc", 0), "");
    }
}
