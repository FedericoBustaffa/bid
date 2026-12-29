//! Fuzzy search over paths, as in fzf.

use nucleo_matcher::{
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
    Config, Matcher,
};

/// The paths that match, best first. Every word must be found, its letters in order but not
/// necessarily together. Without words, the first paths as they came.
pub fn find(query: &str, mut paths: Vec<String>, most: usize) -> Vec<String> {
    if !query.trim().is_empty() {
        let pattern = Pattern::new(query, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy);
        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        paths = pattern.match_list(paths, &mut matcher).into_iter().map(|(path, _)| path).collect();
    }
    paths.truncate(most);
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_match_comes_first() {
        let paths = || ["ml/01-intro.pdf", "ir/08-data_compression.pdf", "ir/05-inverted_indexes.pdf", "ml/03-optimal_decisions.pdf"].map(String::from).to_vec();
        let first = |query: &str| find(query, paths(), 9).first().cloned();
        for query in ["compression", "datacomp", "ir 08", "Data Compression", "cmprssion"] {
            assert_eq!(first(query).as_deref(), Some("ir/08-data_compression.pdf"), "{query}");
        }
        assert_eq!(first("inv ind").as_deref(), Some("ir/05-inverted_indexes.pdf"));
        assert_eq!(first("zebra"), None);
        assert_eq!(find(" ", paths(), 2), paths()[..2]);
    }
}
