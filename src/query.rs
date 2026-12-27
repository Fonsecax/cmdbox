/// Convert free-form user input into a safe FTS5 `MATCH` expression.
///
/// Every alphanumeric run becomes a quoted prefix term, so punctuation, quotes
/// and FTS5 operators typed by the user can never break the query:
///
/// ```text
/// ghcr.io --force  ->  "ghcr"* AND "io"* AND "force"*
/// "OR" AND NOT (x) ->  "OR"* AND "AND"* AND "NOT"* AND "x"*
/// ```
///
/// Returns `None` when the input has no searchable token.
pub fn to_fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect();

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_punctuation_only_yield_none() {
        assert_eq!(to_fts_query(""), None);
        assert_eq!(to_fts_query("   "), None);
        assert_eq!(to_fts_query("-- ... \"\" ()"), None);
    }

    #[test]
    fn single_term_is_a_prefix_query() {
        assert_eq!(to_fts_query("ghcr").as_deref(), Some("\"ghcr\"*"));
    }

    #[test]
    fn punctuation_splits_into_and_terms() {
        assert_eq!(
            to_fts_query("ghcr.io --force").as_deref(),
            Some("\"ghcr\"* AND \"io\"* AND \"force\"*")
        );
        assert_eq!(
            to_fts_query("git_branch-a").as_deref(),
            Some("\"git\"* AND \"branch\"* AND \"a\"*")
        );
    }

    #[test]
    fn quotes_and_operators_are_neutralized() {
        assert_eq!(
            to_fts_query("\"OR\" AND NOT (x)").as_deref(),
            Some("\"OR\"* AND \"AND\"* AND \"NOT\"* AND \"x\"*")
        );
        assert_eq!(
            to_fts_query("a:b ^start NEAR/2 *").as_deref(),
            Some("\"a\"* AND \"b\"* AND \"start\"* AND \"NEAR\"* AND \"2\"*")
        );
    }

    #[test]
    fn keeps_unicode_letters() {
        assert_eq!(
            to_fts_query("configuração de rede").as_deref(),
            Some("\"configuração\"* AND \"de\"* AND \"rede\"*")
        );
    }
}
