//! routes: a task as a list of steps, each an action plus the facts that must
//! hold afterwards. pure parsing and rules; acting lives in cdp::act.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::Deserialize;

use super::fact::{Fact, fact_from_toml};

mod dialog;
pub use dialog::{Answer, DialogPlan, Popup, decide, judge};

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub role: String,
    pub name: String,
    /// pick, among same-named elements, the one closest to this text
    pub near: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Goto { url: String },
    Click,
    Type { text: String },
    Select { option: String },
    Press { key: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub action: Action,
    pub target: Option<Target>,
    pub expect: Vec<Fact>,
    /// how long to keep re-checking expect facts; None means the default
    pub wait: Option<std::time::Duration>,
    /// the popup this step's action opens, and how to answer it
    pub dialog: Option<DialogPlan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub name: String,
    pub start: String,
    pub allow_hosts: Vec<String>,
    pub steps: Vec<Step>,
    /// values of inputs marked secret, for redaction
    pub secrets: Vec<String>,
}

/// input values by where they came from; secrets may only come from the environment
#[derive(Debug, Default, Clone)]
pub struct Inputs {
    pub plain: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRoute {
    name: String,
    start: String,
    allow_hosts: Vec<String>,
    #[serde(default)]
    inputs: BTreeMap<String, RawInput>,
    #[serde(default)]
    step: Vec<RawStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInput {
    #[serde(default)]
    secret: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    #[serde(rename = "do")]
    action: String,
    target: Option<RawTarget>,
    text: Option<String>,
    option: Option<String>,
    key: Option<String>,
    url: Option<String>,
    /// seconds to keep re-checking expect facts
    wait: Option<f64>,
    /// parsed in to_step, so its errors name the step
    dialog: Option<toml::Value>,
    #[serde(default)]
    expect: Vec<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTarget {
    role: String,
    name: String,
    near: Option<String>,
}

/// longest a step may wait for its facts; beyond this a route is probably wrong
const MAX_WAIT_SECS: f64 = 600.0;

pub fn parse_route(src: &str, inputs: &Inputs) -> Result<Route> {
    let mut doc: toml::Value = toml::from_str(src).context("route file is not valid toml")?;
    let declared: RawRoute = doc
        .clone()
        .try_into()
        .context("route file has the wrong shape")?;
    let values = resolve_inputs(&declared.inputs, inputs)?;
    // fill placeholders everywhere except the [inputs] declarations themselves
    if let Some(table) = doc.as_table_mut() {
        for (key, v) in table.iter_mut().filter(|(k, _)| k.as_str() != "inputs") {
            fill(v, &values).map_err(|e| anyhow!("in {key}: {e:#}"))?;
        }
    }
    let raw: RawRoute = doc.try_into().context("route file has the wrong shape")?;

    if raw.allow_hosts.is_empty() {
        bail!("allow_hosts must list at least one host witness may act on");
    }
    if !host_allowed(&raw.start, &raw.allow_hosts) {
        bail!("start host {} is not in allow_hosts", host_of(&raw.start));
    }
    if raw.step.is_empty() {
        bail!("route has no [[step]] entries");
    }
    let steps = raw
        .step
        .into_iter()
        .enumerate()
        .map(|(i, s)| to_step(s).map_err(|e| anyhow!("step {}: {e:#}", i + 1)))
        .collect::<Result<Vec<_>>>()?;
    let secrets = declared
        .inputs
        .iter()
        .filter(|(_, spec)| spec.secret)
        .filter_map(|(name, _)| values.get(name).cloned())
        .collect();
    Ok(Route {
        name: raw.name,
        start: raw.start,
        allow_hosts: raw.allow_hosts,
        steps,
        secrets,
    })
}

/// every declared input has a value from the right source, and nothing extra was passed
fn resolve_inputs(
    declared: &BTreeMap<String, RawInput>,
    given: &Inputs,
) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (name, spec) in declared {
        if spec.secret && given.plain.contains_key(name) {
            bail!(
                "secret input {name} must come from --input-env, not --input (command lines end up in shell history)"
            );
        }
        let value = given.env.get(name).or_else(|| given.plain.get(name));
        let value = value.with_context(|| {
            format!("missing input {name}: pass --input {name}=... or --input-env {name}=VAR")
        })?;
        out.insert(name.clone(), value.clone());
    }
    for name in given.plain.keys().chain(given.env.keys()) {
        if !declared.contains_key(name) {
            bail!("input {name} is not declared in the route's [inputs]");
        }
    }
    Ok(out)
}

/// replace {name} in every string; identifiers only, so regex counts like {1,6} stay
fn fill(v: &mut toml::Value, values: &BTreeMap<String, String>) -> Result<()> {
    match v {
        toml::Value::String(s) => {
            let re = Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}").expect("valid regex");
            if let Some(unknown) = re
                .captures_iter(s)
                .map(|c| c[1].to_string())
                .find(|n| !values.contains_key(n))
            {
                bail!("unknown placeholder {{{unknown}}}; declare it under [inputs]");
            }
            *s = re
                .replace_all(s, |c: &regex::Captures| values[&c[1]].clone())
                .into_owned();
        }
        toml::Value::Array(items) => items.iter_mut().try_for_each(|i| fill(i, values))?,
        toml::Value::Table(t) => t.iter_mut().try_for_each(|(_, i)| fill(i, values))?,
        _ => {}
    }
    Ok(())
}

fn to_step(s: RawStep) -> Result<Step> {
    let target = s.target.map(|t| Target {
        role: t.role,
        name: t.name,
        near: t.near,
    });
    let need_target = |what: &str| -> Result<()> {
        if target.is_none() {
            bail!("{what} needs a target");
        }
        Ok(())
    };
    let action = match s.action.as_str() {
        "goto" => Action::Goto {
            url: s.url.context("goto needs url")?,
        },
        "click" => {
            need_target("click")?;
            Action::Click
        }
        "type" => {
            need_target("type")?;
            Action::Type {
                text: s.text.context("type needs text")?,
            }
        }
        "select" => {
            need_target("select")?;
            Action::Select {
                option: s.option.context("select needs option")?,
            }
        }
        "press" => Action::Press {
            key: s.key.context("press needs key")?,
        },
        other => bail!("unknown action {other:?}; use goto, click, type, select or press"),
    };
    let expect = s
        .expect
        .into_iter()
        .enumerate()
        .map(|(j, v)| fact_from_toml(v).map_err(|e| anyhow!("expect {}: {e:#}", j + 1)))
        .collect::<Result<Vec<_>>>()?;
    let wait = match s.wait {
        None => None,
        Some(w) if (0.0..=MAX_WAIT_SECS).contains(&w) => {
            Some(std::time::Duration::from_secs_f64(w))
        }
        Some(w) => bail!("wait must be between 0 and {MAX_WAIT_SECS} seconds, got {w}"),
    };
    let dialog = s.dialog.map(dialog::from_toml).transpose()?;
    Ok(Step {
        action,
        target,
        expect,
        wait,
        dialog,
    })
}

/// host of a url for the allow list; file:// pages count as "file"
pub fn host_of(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return String::new();
    };
    if scheme.eq_ignore_ascii_case("file") {
        return "file".into();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // drop user@ and :port
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host.to_ascii_lowercase()
}

pub fn host_allowed(url: &str, allow: &[String]) -> bool {
    let host = host_of(url);
    !host.is_empty() && allow.iter().any(|a| a.eq_ignore_ascii_case(&host))
}

/// replace every secret value with *** so it never reaches a receipt or log
pub fn redact(s: &str, secrets: &[String]) -> String {
    secrets
        .iter()
        .filter(|x| !x.is_empty())
        .fold(s.to_string(), |acc, secret| {
            acc.replace(secret.as_str(), "***")
        })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_dialog;
