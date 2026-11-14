//! unit tests for route parsing, placeholders, the host guard and redaction

use super::*;
use crate::domain::Check;

const ROUTE: &str = r#"
name = "buy backpack"
start = "https://shop.test/"
allow_hosts = ["shop.test"]

[inputs]
user = {}
password = { secret = true }

[[step]]
do = "type"
target = { role = "textbox", name = "Username" }
text = "{user}"

[[step]]
do = "type"
target = { role = "textbox", name = "Password" }
text = "{password}"

[[step]]
do = "click"
target = { role = "button", name = "Add to cart", near = "Sauce Labs Backpack" }
expect = [
  { element = { role = "button", name = "Cart, 1 items" } },
  { text = "Hello {user}" },
]

[[step]]
do = "select"
target = { role = "combobox", name = "Sort products" }
option = "Price (low to high)"

[[step]]
do = "press"
key = "Enter"

[[step]]
do = "goto"
url = "https://shop.test/cart.html"
"#;

fn inputs() -> Inputs {
    let mut i = Inputs::default();
    i.plain.insert("user".into(), "kamal".into());
    i.env.insert("password".into(), "s3cret".into());
    i
}

#[test]
fn parses_steps_and_fills_placeholders() {
    let r = parse_route(ROUTE, &inputs()).unwrap();
    assert_eq!(r.name, "buy backpack");
    assert_eq!(r.allow_hosts, vec!["shop.test".to_string()]);
    assert_eq!(r.steps.len(), 6);
    assert_eq!(
        r.steps[0].action,
        Action::Type {
            text: "kamal".into()
        }
    );
    assert_eq!(
        r.steps[1].action,
        Action::Type {
            text: "s3cret".into()
        }
    );
    let t = r.steps[2].target.clone().unwrap();
    assert_eq!(t.near.as_deref(), Some("Sauce Labs Backpack"));
    assert_eq!(
        r.steps[2].expect[1].check,
        Check::Text {
            text: "Hello kamal".into()
        }
    );
    assert_eq!(
        r.steps[3].action,
        Action::Select {
            option: "Price (low to high)".into()
        }
    );
    assert_eq!(
        r.steps[4].action,
        Action::Press {
            key: "Enter".into()
        }
    );
    assert!(r.steps[4].target.is_none());
    assert_eq!(
        r.steps[5].action,
        Action::Goto {
            url: "https://shop.test/cart.html".into()
        }
    );
    assert_eq!(r.secrets, vec!["s3cret".to_string()]);
}

#[test]
fn secrets_must_come_from_the_environment() {
    let mut i = inputs();
    let pw = i.env.remove("password").unwrap();
    i.plain.insert("password".into(), pw);
    let err = parse_route(ROUTE, &i).unwrap_err().to_string();
    assert!(err.contains("--input-env"), "{err}");
}

#[test]
fn missing_undeclared_and_unknown_inputs_are_errors() {
    let mut i = inputs();
    i.plain.remove("user");
    assert!(
        parse_route(ROUTE, &i)
            .unwrap_err()
            .to_string()
            .contains("user")
    );

    let mut i = inputs();
    i.plain.insert("extra".into(), "x".into());
    assert!(
        parse_route(ROUTE, &i)
            .unwrap_err()
            .to_string()
            .contains("extra")
    );

    let src = ROUTE.replace(
        "{user}\"\n\n[[step]]\ndo = \"type\"",
        "{usr}\"\n\n[[step]]\ndo = \"type\"",
    );
    assert!(
        parse_route(&src, &inputs())
            .unwrap_err()
            .to_string()
            .contains("usr")
    );
}

#[test]
fn regex_braces_are_not_placeholders() {
    let src = r#"
name = "r"
start = "https://shop.test/"
allow_hosts = ["shop.test"]
[[step]]
do = "goto"
url = "https://shop.test/orders/1"
expect = [ { url = "/orders/\\d{1,6}$" } ]
"#;
    let r = parse_route(src, &Inputs::default()).unwrap();
    assert_eq!(
        r.steps[0].expect[0].check,
        Check::Url {
            pattern: r"/orders/\d{1,6}$".into()
        }
    );
}

#[test]
fn shape_errors_name_the_step() {
    let base = "name = \"r\"\nstart = \"https://shop.test/\"\nallow_hosts = [\"shop.test\"]\n";
    for (step, needle) in [
        ("do = \"click\"\n", "target"),
        (
            "do = \"type\"\ntarget = { role = \"textbox\", name = \"A\" }\n",
            "text",
        ),
        (
            "do = \"select\"\ntarget = { role = \"combobox\", name = \"A\" }\n",
            "option",
        ),
        ("do = \"press\"\n", "key"),
        ("do = \"goto\"\n", "url"),
        (
            "do = \"hover\"\ntarget = { role = \"button\", name = \"A\" }\n",
            "hover",
        ),
    ] {
        let err = parse_route(&format!("{base}[[step]]\n{step}"), &Inputs::default()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("step 1") && msg.contains(needle),
            "{step}: {msg}"
        );
    }
}

#[test]
fn allow_hosts_is_required_and_must_cover_the_start() {
    let no_hosts = "name = \"r\"\nstart = \"https://shop.test/\"\nallow_hosts = []\n[[step]]\ndo = \"press\"\nkey = \"Enter\"\n";
    assert!(
        parse_route(no_hosts, &Inputs::default())
            .unwrap_err()
            .to_string()
            .contains("allow_hosts")
    );
    let other = no_hosts.replace("allow_hosts = []", "allow_hosts = [\"other.test\"]");
    assert!(
        parse_route(&other, &Inputs::default())
            .unwrap_err()
            .to_string()
            .contains("shop.test")
    );
}

#[test]
fn host_guard_matches_hosts_exactly() {
    let allow = vec!["www.saucedemo.com".to_string(), "file".to_string()];
    assert!(host_allowed(
        "https://www.saucedemo.com/cart.html?x=1",
        &allow
    ));
    assert!(host_allowed("file:///Users/x/shop.html", &allow));
    assert!(!host_allowed("https://saucedemo.com/", &allow));
    assert!(!host_allowed(
        "https://www.saucedemo.com.evil.test/",
        &allow
    ));
    assert!(!host_allowed(
        "https://evil.test/?u=www.saucedemo.com",
        &allow
    ));
    assert_eq!(host_of("https://User@Shop.Test:8443/a"), "shop.test");
}

#[test]
fn redaction_hides_every_secret_occurrence() {
    let secrets = vec!["s3cret".to_string()];
    assert_eq!(
        redact("typed s3cret twice: s3cret", &secrets),
        "typed *** twice: ***"
    );
    assert_eq!(redact("nothing here", &secrets), "nothing here");
    // an empty secret must not turn every gap into ***
    assert_eq!(redact("abc", &["".to_string()]), "abc");
}

#[test]
fn wait_is_parsed_in_seconds_and_bounded() {
    let base = "name = \"r\"\nstart = \"https://shop.test/\"\nallow_hosts = [\"shop.test\"]\n[[step]]\ndo = \"press\"\nkey = \"Enter\"\n";
    let r = parse_route(base, &Inputs::default()).unwrap();
    assert_eq!(r.steps[0].wait, None);
    let r = parse_route(&format!("{base}wait = 2.5\n"), &Inputs::default()).unwrap();
    assert_eq!(
        r.steps[0].wait,
        Some(std::time::Duration::from_millis(2500))
    );
    for bad in ["wait = -1\n", "wait = 601\n"] {
        let err = parse_route(&format!("{base}{bad}"), &Inputs::default()).unwrap_err();
        assert!(format!("{err:#}").contains("wait"), "{bad}: {err:#}");
    }
}
