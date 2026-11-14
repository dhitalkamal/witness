//! verdicts and how they combine into one answer and an exit code.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Yes,
    No,
    Unknown,
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // pad() so width specs like {:<7} line up in the cli output
        f.pad(match self {
            Verdict::Yes => "yes",
            Verdict::No => "no",
            Verdict::Unknown => "unknown",
        })
    }
}

impl Verdict {
    /// apply a fact's `not` flag. unknown stays unknown: not knowing is not a pass.
    pub fn negated(self, negate: bool) -> Verdict {
        match (self, negate) {
            (Verdict::Yes, true) => Verdict::No,
            (Verdict::No, true) => Verdict::Yes,
            (v, _) => v,
        }
    }
}

/// one no fails the run; otherwise any unknown makes it unknown.
/// an empty list checked nothing, which is not a pass either.
pub fn overall(verdicts: &[Verdict]) -> Verdict {
    if verdicts.contains(&Verdict::No) {
        Verdict::No
    } else if verdicts.is_empty() || verdicts.contains(&Verdict::Unknown) {
        Verdict::Unknown
    } else {
        Verdict::Yes
    }
}

pub fn exit_code(v: Verdict) -> i32 {
    match v {
        Verdict::Yes => 0,
        Verdict::No => 1,
        Verdict::Unknown => 2,
    }
}

const SNIPPET_MAX: usize = 200;

/// evidence text for receipts, capped so receipts never hold whole pages.
pub fn snippet(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= SNIPPET_MAX {
        return s.to_string();
    }
    let cut: String = s.chars().take(SNIPPET_MAX).collect();
    format!("{cut}...")
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    #[test]
    fn negation_flips_yes_and_no_only() {
        assert_eq!(Yes.negated(true), No);
        assert_eq!(No.negated(true), Yes);
        assert_eq!(Unknown.negated(true), Unknown);
        assert_eq!(Yes.negated(false), Yes);
    }

    #[test]
    fn any_no_wins_then_unknown() {
        assert_eq!(overall(&[Yes, Unknown, No]), No);
        assert_eq!(overall(&[Yes, Unknown]), Unknown);
        assert_eq!(overall(&[Yes, Yes]), Yes);
    }

    #[test]
    fn nothing_checked_is_not_a_pass() {
        assert_eq!(overall(&[]), Unknown);
    }

    #[test]
    fn displays_lowercase_and_respects_width() {
        assert_eq!(format!("{}", Unknown), "unknown");
        assert_eq!(format!("{:<5}|", No), "no   |");
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_code(Yes), 0);
        assert_eq!(exit_code(No), 1);
        assert_eq!(exit_code(Unknown), 2);
    }

    #[test]
    fn snippet_caps_at_200_chars_on_char_boundary() {
        assert_eq!(snippet("  short  "), "short");
        let long = "e\u{301}".repeat(300); // multi-byte chars
        let s = snippet(&long);
        assert!(s.ends_with("..."));
        assert_eq!(s.chars().count(), 203);
    }
}
