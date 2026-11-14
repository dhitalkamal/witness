//! how a step answers a native popup (alert, confirm, prompt, leave-page warning).
//! a popup the step did not declare is dismissed and fails the step, so a site
//! that started asking something new never passes unnoticed.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Accept,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogPlan {
    pub answer: Answer,
    /// exact popup message the step expects; None accepts any message
    pub message: Option<String>,
    /// what to type into a prompt() before accepting
    pub text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDialog {
    answer: String,
    message: Option<String>,
    text: Option<String>,
}

pub(super) fn from_toml(v: toml::Value) -> Result<DialogPlan> {
    let raw: RawDialog = v.try_into().context("dialog has the wrong shape")?;
    let answer = match raw.answer.as_str() {
        "accept" => Answer::Accept,
        "dismiss" => Answer::Dismiss,
        other => bail!("dialog answer must be accept or dismiss, not {other:?}"),
    };
    if raw.text.is_some() && answer != Answer::Accept {
        bail!("dialog text is typed into a prompt, so it goes only with accept");
    }
    Ok(DialogPlan {
        answer,
        message: raw.message,
        text: raw.text,
    })
}

/// a popup that opened during a step, and what witness answered
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Popup {
    /// alert, confirm, prompt or beforeunload, as chrome reports it
    pub kind: String,
    pub message: String,
    pub answer: Answer,
    /// true when the step declared this popup and it got the planned answer
    pub matched: bool,
}

/// how to answer a popup that just opened. the plan is used at most once, and
/// only for a popup with the declared message; anything else is dismissed, the
/// answer that never confirms something the route did not ask for.
/// returns the record plus the text to type into a prompt, if any.
pub fn decide(plan: &mut Option<DialogPlan>, kind: &str, message: &str) -> (Popup, Option<String>) {
    let fits = plan
        .as_ref()
        .is_some_and(|p| p.message.as_deref().is_none_or(|m| m == message));
    let used = if fits { plan.take() } else { None };
    let popup = Popup {
        kind: kind.to_string(),
        message: message.to_string(),
        answer: used.as_ref().map_or(Answer::Dismiss, |p| p.answer),
        matched: used.is_some(),
    };
    (popup, used.and_then(|p| p.text))
}

/// why the popups seen during a step fail it, or None when they went as declared
pub fn judge(declared: Option<&DialogPlan>, seen: &[Popup]) -> Option<String> {
    let any_matched = seen.iter().any(|p| p.matched);
    if let Some(u) = seen.iter().find(|p| !p.matched) {
        let want = declared.and_then(|d| d.message.as_deref());
        return Some(match want {
            Some(want) if !any_matched => format!(
                "the {} said {:?}, but the route expects {want:?}; witness dismissed it",
                u.kind, u.message
            ),
            _ => format!(
                "an unexpected {} said {:?}; witness dismissed it",
                u.kind, u.message
            ),
        });
    }
    if declared.is_some() && !any_matched {
        return Some("the step expects a popup, but none appeared".into());
    }
    None
}
