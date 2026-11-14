//! judging an element fact against the elements a page reports.
//! pure: the page lists what it has, this decides yes or no and says why.

use std::collections::BTreeMap;

use crate::domain::{Check, State, Verdict};

/// one element as the page shows it to assistive tech
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    /// Some(true or false), or None for a mixed checkbox. a state the element
    /// does not report at all counts as false
    pub states: BTreeMap<State, Option<bool>>,
}

impl Found {
    fn state(&self, s: State) -> Option<bool> {
        self.states.get(&s).copied().unwrap_or(Some(false))
    }

    fn has(&self, wanted: &BTreeMap<State, bool>) -> bool {
        wanted.iter().all(|(s, on)| self.state(*s) == Some(*on))
    }
}

/// verdict, evidence, detail for an element check; other kinds are not ours
pub fn judge(check: &Check, page: &[Found]) -> (Verdict, Option<String>, Option<String>) {
    let Check::Element {
        role,
        name,
        states,
        count,
    } = check
    else {
        return (Verdict::Unknown, None, Some("not an element fact".into()));
    };
    let what = match name {
        Some(n) => format!("{role} named {n:?}"),
        None => role.clone(),
    };
    let hits: Vec<&Found> = page.iter().filter(|f| f.has(states)).collect();
    if let Some(want) = count {
        let n = hits.len() as u32;
        let detail = (n != *want).then(|| format!("found {n} matching {what}, expected {want}"));
        let verdict = if n == *want {
            Verdict::Yes
        } else {
            Verdict::No
        };
        return (verdict, Some(format!("{n} matching")), detail);
    }
    match (hits.as_slice(), page.first()) {
        ([one], _) => (Verdict::Yes, Some(format!("{role} {:?}", one.name)), None),
        ([_, ..], _) => (Verdict::Yes, Some(format!("{} matches", hits.len())), None),
        ([], None) => (Verdict::No, None, Some(format!("no {what}"))),
        // the element is there but in the wrong state: say which
        ([], Some(first)) => {
            let wrong: Vec<String> = states
                .iter()
                .filter(|(s, on)| first.state(**s) != Some(**on))
                .map(|(s, _)| describe(*s, first.state(*s)))
                .collect();
            let detail = format!("{role} {:?} is {}", first.name, wrong.join(", "));
            (Verdict::No, None, Some(detail))
        }
    }
}

fn describe(s: State, actual: Option<bool>) -> String {
    let word = match s {
        State::Checked => "checked",
        State::Selected => "selected",
        State::Disabled => "disabled",
        State::Expanded => "expanded",
    };
    match actual {
        Some(true) => word.to_string(),
        Some(false) => format!("not {word}"),
        None => format!("mixed (partly {word})"),
    }
}
