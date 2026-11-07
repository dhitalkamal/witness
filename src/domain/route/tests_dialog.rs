//! parsing the dialog answer a step gives to a native popup (alert, confirm, prompt)

use super::*;

fn one_step(step: &str) -> Result<Route> {
    let src = format!(
        "name = \"r\"\nstart = \"https://a.test/\"\nallow_hosts = [\"a.test\"]\n\
         [inputs]\nnew_name = {{ secret = true }}\n\
         [[step]]\ndo = \"click\"\ntarget = {{ role = \"button\", name = \"Go\" }}\n{step}"
    );
    let mut inputs = Inputs::default();
    inputs.env.insert("new_name".into(), "Q3 plan".into());
    parse_route(&src, &inputs)
}

#[test]
fn a_step_without_dialog_expects_no_popup() {
    let r = one_step("").unwrap();
    assert_eq!(r.steps[0].dialog, None);
}

#[test]
fn dialog_answer_message_and_prompt_text_are_parsed() {
    let r = one_step(
        "dialog = { answer = \"accept\", message = \"New name\", text = \"{new_name}\" }\n",
    )
    .unwrap();
    assert_eq!(
        r.steps[0].dialog,
        Some(DialogPlan {
            answer: Answer::Accept,
            message: Some("New name".into()),
            text: Some("Q3 plan".into()),
        })
    );
    let r = one_step("dialog = { answer = \"dismiss\" }\n").unwrap();
    assert_eq!(
        r.steps[0].dialog,
        Some(DialogPlan {
            answer: Answer::Dismiss,
            message: None,
            text: None,
        })
    );
}

#[test]
fn bad_dialogs_are_errors_that_name_the_step() {
    for (bad, why) in [
        ("dialog = { message = \"x\" }\n", "answer"),
        ("dialog = { answer = \"ok\" }\n", "accept or dismiss"),
        (
            "dialog = { answer = \"dismiss\", text = \"x\" }\n",
            "only with accept",
        ),
        (
            "dialog = { answer = \"accept\", button = \"x\" }\n",
            "button",
        ),
    ] {
        let e = format!("{:#}", one_step(bad).unwrap_err());
        assert!(e.contains("step 1"), "{bad}: {e}");
        assert!(e.contains(why), "{bad}: {e}");
    }
}

fn plan(answer: Answer, message: Option<&str>) -> Option<DialogPlan> {
    Some(DialogPlan {
        answer,
        message: message.map(String::from),
        text: Some("Q3 plan".into()),
    })
}

#[test]
fn a_declared_popup_gets_the_planned_answer_once() {
    let mut p = plan(Answer::Accept, Some("New name"));
    let (seen, prompt) = decide(&mut p, "prompt", "New name");
    assert!(seen.matched);
    assert_eq!(seen.answer, Answer::Accept);
    assert_eq!(prompt.as_deref(), Some("Q3 plan"));
    assert!(p.is_none(), "the plan is used up");
    // a second popup in the same step was not declared
    let (again, prompt) = decide(&mut p, "alert", "Done");
    assert!(!again.matched);
    assert_eq!(again.answer, Answer::Dismiss);
    assert_eq!(prompt, None);
}

#[test]
fn a_popup_with_another_message_is_dismissed_not_accepted() {
    // accepting a confirm the route did not expect could delete the wrong thing
    let mut p = plan(Answer::Accept, Some("Delete Report.pdf?"));
    let (seen, prompt) = decide(&mut p, "confirm", "Delete ALL files?");
    assert!(!seen.matched);
    assert_eq!(seen.answer, Answer::Dismiss);
    assert_eq!(prompt, None);
    assert!(p.is_some(), "the plan is still waiting for its popup");
}

#[test]
fn without_a_plan_every_popup_is_dismissed() {
    let mut p = None;
    let (seen, _) = decide(&mut p, "confirm", "Leave site?");
    assert!(!seen.matched);
    assert_eq!(seen.answer, Answer::Dismiss);
}

#[test]
fn judge_names_what_went_wrong_with_popups() {
    let declared = plan(Answer::Accept, Some("Delete Report.pdf?"));
    let mut p = declared.clone();
    let ok = vec![decide(&mut p, "confirm", "Delete Report.pdf?").0];
    assert_eq!(judge(declared.as_ref(), &ok), None);
    assert_eq!(judge(None, &[]), None);

    let missing = judge(declared.as_ref(), &[]).unwrap();
    assert!(missing.contains("none appeared"), "{missing}");

    let mut p = declared.clone();
    let wrong = vec![decide(&mut p, "confirm", "Delete ALL files?").0];
    let why = judge(declared.as_ref(), &wrong).unwrap();
    assert!(
        why.contains("Delete ALL files?") && why.contains("Delete Report.pdf?"),
        "{why}"
    );
    assert!(why.contains("dismissed"), "{why}");

    let surprise = vec![decide(&mut None, "alert", "Session expired").0];
    let why = judge(None, &surprise).unwrap();
    assert!(
        why.contains("unexpected") && why.contains("Session expired"),
        "{why}"
    );
}
