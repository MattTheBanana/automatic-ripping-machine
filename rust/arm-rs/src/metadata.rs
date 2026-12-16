use std::sync::OnceLock;

use regex::Regex;

/// A conservative, local-only parse of common season/disc/episode label fragments.
/// Full parity with arm/media_metadata.py (including title tokenization and providers)
/// remains future work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscMetadata {
    pub season: Option<u32>,
    pub disc: Option<u32>,
    pub episode_start: Option<u32>,
    pub episode_end: Option<u32>,
}

fn season_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\bS(?:eason)?\s*0*(\d{1,2})(?:E|\b)").expect("valid season regex")
    })
}

fn disc_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\b(?:disc|disk|D)\s*#?\s*0*(\d{1,2})\b").expect("valid disc regex")
    })
}

fn range_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)\bS\d{1,2}\s*E0*(\d{1,3})\s*(?:-|–|—|to|through|&)\s*(?:S\d{1,2}\s*)?E?0*(\d{1,3})\b")
            .expect("valid episode range regex")
    })
}

/// Parse conservative season/disc/episode markers from a disc label.
///
/// Underscores are common separators in volume labels (for example
/// SHOW_S02E03-E05_DISC02), but are word characters to regular expressions.
/// Normalize them before applying word-boundary-aware expressions.
pub fn parse_disc_label(label: &str) -> DiscMetadata {
    let normalized = label.replace('_', " ");
    let mut metadata = DiscMetadata::default();

    metadata.season = season_regex()
        .captures(&normalized)
        .and_then(|captures| captures.get(1))
        .and_then(|value| value.as_str().parse().ok())
        .filter(|value| *value > 0 && *value <= 99);

    metadata.disc = disc_regex()
        .captures(&normalized)
        .and_then(|captures| captures.get(1))
        .and_then(|value| value.as_str().parse().ok())
        .filter(|value| *value > 0 && *value <= 99);

    if let Some(captures) = range_regex().captures(&normalized) {
        metadata.episode_start = captures.get(1).and_then(|m| m.as_str().parse().ok());
        metadata.episode_end = captures.get(2).and_then(|m| m.as_str().parse().ok());
        if metadata
            .episode_start
            .zip(metadata.episode_end)
            .is_some_and(|(start, end)| end < start)
        {
            metadata.episode_start = None;
            metadata.episode_end = None;
        }
    }

    metadata
}

/// Make a single safe path component without invoking a shell or accepting separators.
pub fn sanitize_component(input: &str) -> String {
    let normalized = input.replace('_', " ");
    let mut output = normalized
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();

    output = output.split_whitespace().collect::<Vec<_>>().join(" ");
    output = output.trim_matches([' ', '.']).to_string();
    if output.is_empty() || output == "." || output == ".." {
        "Unidentified Disc".into()
    } else {
        output.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_disc_and_episode_range_without_guessing_title() {
        let parsed = parse_disc_label("SHOW_S02E03-E05_DISC02");
        assert_eq!(parsed.season, Some(2));
        assert_eq!(parsed.disc, Some(2));
        assert_eq!(parsed.episode_start, Some(3));
        assert_eq!(parsed.episode_end, Some(5));
    }

    #[test]
    fn parses_space_separated_single_disc_marker() {
        let parsed = parse_disc_label("Some Show Season 1 Disc 2");
        assert_eq!(parsed.season, Some(1));
        assert_eq!(parsed.disc, Some(2));
    }

    #[test]
    fn sanitizes_path_separators_and_traversal() {
        assert_eq!(sanitize_component("../../bad/name"), "bad name");
        assert_eq!(sanitize_component(" "), "Unidentified Disc");
    }
}
