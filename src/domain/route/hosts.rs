//! the host allow list and secret redaction for routes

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
