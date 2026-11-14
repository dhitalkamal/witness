//! reading cdp answers strictly.
//!
//! a verifier must never turn an answer it does not understand into "no
//! match": with `not = true` that becomes a pass. every helper here errors on
//! an unexpected shape, so the fact ends up unknown instead.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::domain::State;

/// chrome masks password values with this bullet
const MASK: char = '\u{2022}';

/// every node, ignored ones included: they still link children to their parents,
/// so ancestry (is this inside main?) must be walked over all of them
pub fn ax_all(res: &Value) -> Result<Vec<Value>> {
    let nodes = res["nodes"]
        .as_array()
        .context("accessibility answer has no node list")?;
    for n in nodes {
        if n.get("ignored").is_some_and(|v| !v.is_boolean()) {
            bail!("accessibility node has an unreadable ignored flag");
        }
    }
    Ok(nodes.clone())
}

/// the states an element fact can ask about, from a node's properties.
/// checked is a tristate ("mixed" becomes None); the others are booleans.
/// a property chrome leaves out is left out here too (it reads as false)
pub fn ax_states(node: &Value) -> Result<BTreeMap<State, Option<bool>>> {
    let mut out = BTreeMap::new();
    let Some(props) = node.get("properties") else {
        return Ok(out);
    };
    let props = props.as_array().context("node properties are not a list")?;
    for p in props {
        let state = match p["name"].as_str() {
            Some("checked") => State::Checked,
            Some("selected") => State::Selected,
            Some("disabled") => State::Disabled,
            Some("expanded") => State::Expanded,
            _ => continue,
        };
        let v = &p["value"]["value"];
        let on = match (v.as_bool(), v.as_str()) {
            (Some(b), _) => Some(b),
            (None, Some("true")) => Some(true),
            (None, Some("false")) => Some(false),
            (None, Some("mixed")) => None,
            _ => bail!("unreadable {} state: {v}", p["name"]),
        };
        out.insert(state, on);
    }
    Ok(out)
}

/// non-ignored nodes from Accessibility.queryAXTree / getFullAXTree
pub fn ax_nodes(res: &Value) -> Result<Vec<Value>> {
    let nodes = res["nodes"]
        .as_array()
        .context("accessibility answer has no node list")?;
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        let ignored = match n.get("ignored") {
            None => false,
            Some(v) => v
                .as_bool()
                .context("accessibility node has an unreadable ignored flag")?,
        };
        if !ignored {
            out.push(n.clone());
        }
    }
    Ok(out)
}

/// the returned value of Runtime.callFunctionOn with returnByValue
pub fn call_value(res: &Value) -> Result<Value> {
    if let Some(ex) = res.get("exceptionDetails") {
        bail!(
            "page script failed: {}",
            ex["text"].as_str().unwrap_or("no message")
        );
    }
    // an explicit null is an answer; a missing value means chrome could not return it
    res["result"]
        .get("value")
        .cloned()
        .context("page script returned no value")
}

/// a lookup that answers with a string or null
pub fn text_or_null(v: &Value) -> Result<Option<String>> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        other => bail!("expected text or null, got {other}"),
    }
}

/// a lookup that must answer with a bool
pub fn boolean(v: &Value) -> Result<bool> {
    v.as_bool()
        .with_context(|| format!("expected true or false, got {v}"))
}

/// the current value of a form field's accessibility node
pub fn field_value(node: &Value) -> Result<String> {
    // chrome leaves the value out entirely for an empty field
    let Some(value) = node.get("value") else {
        return Ok(String::new());
    };
    match (value["type"].as_str(), &value["value"]) {
        (Some("string"), Value::String(s)) if !s.is_empty() && s.chars().all(|c| c == MASK) => {
            bail!("the field's value is hidden (password field), it cannot be checked")
        }
        (Some("string"), Value::String(s)) => Ok(s.clone()),
        (Some("number"), Value::Number(n)) => Ok(n.to_string()),
        _ => bail!("unreadable field value {value}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ax_nodes_requires_a_node_list() {
        assert!(ax_nodes(&json!({})).is_err());
        assert!(ax_nodes(&json!({ "nodes": "oops" })).is_err());
        assert!(ax_nodes(&json!({ "nodes": [] })).unwrap().is_empty());
    }

    #[test]
    fn ax_nodes_drops_ignored_and_refuses_odd_ignored_flags() {
        let res = json!({ "nodes": [{ "nodeId": "1" }, { "nodeId": "2", "ignored": true }, { "nodeId": "3", "ignored": false }] });
        let ids: Vec<_> = ax_nodes(&res)
            .unwrap()
            .iter()
            .map(|n| n["nodeId"].clone())
            .collect();
        assert_eq!(ids, vec![json!("1"), json!("3")]);
        assert!(ax_nodes(&json!({ "nodes": [{ "ignored": "yes" }] })).is_err());
    }

    #[test]
    fn call_value_needs_an_explicit_value() {
        assert_eq!(
            call_value(&json!({ "result": { "type": "string", "value": "x" } })).unwrap(),
            json!("x")
        );
        // an explicit null is an answer; a missing value is not
        assert_eq!(
            call_value(
                &json!({ "result": { "type": "object", "subtype": "null", "value": null } })
            )
            .unwrap(),
            Value::Null
        );
        assert!(call_value(&json!({ "result": { "type": "object" } })).is_err());
        assert!(call_value(&json!({})).is_err());
        let thrown = json!({ "result": {}, "exceptionDetails": { "text": "Uncaught" } });
        assert!(
            call_value(&thrown)
                .unwrap_err()
                .to_string()
                .contains("Uncaught")
        );
    }

    #[test]
    fn text_or_null_accepts_only_string_or_null() {
        assert_eq!(text_or_null(&json!("hi")).unwrap(), Some("hi".into()));
        assert_eq!(text_or_null(&Value::Null).unwrap(), None);
        assert!(text_or_null(&json!(5)).is_err());
        assert!(text_or_null(&json!({})).is_err());
    }

    #[test]
    fn boolean_accepts_only_bools() {
        assert!(boolean(&json!(true)).unwrap());
        assert!(boolean(&json!("true")).is_err());
        assert!(boolean(&Value::Null).is_err());
    }

    #[test]
    fn field_value_shapes_seen_from_chrome() {
        // shapes recorded from chrome-headless-shell, 2026-11-07
        assert_eq!(
            field_value(&json!({ "role": { "value": "textbox" } })).unwrap(),
            ""
        );
        let typed = json!({ "value": { "type": "string", "value": "hi" } });
        assert_eq!(field_value(&typed).unwrap(), "hi");
        let number = json!({ "value": { "type": "number", "value": 5 } });
        assert_eq!(field_value(&number).unwrap(), "5");
        let decimal = json!({ "value": { "type": "number", "value": 2.5 } });
        assert_eq!(field_value(&decimal).unwrap(), "2.5");
    }

    #[test]
    fn masked_password_values_are_unreadable_not_compared() {
        let masked = json!({ "value": { "type": "string", "value": "\u{2022}\u{2022}\u{2022}" } });
        assert!(
            field_value(&masked)
                .unwrap_err()
                .to_string()
                .contains("hidden")
        );
    }

    #[test]
    fn unknown_value_shapes_are_errors() {
        assert!(
            field_value(&json!({ "value": { "type": "tristate", "value": "mixed" } })).is_err()
        );
        assert!(field_value(&json!({ "value": "raw" })).is_err());
    }
}
