//! pure domain: what a fact is, how verdicts combine. no io here.

pub mod fact;
pub mod route;
pub mod suggest;
pub mod verdict;

pub use fact::{Check, Fact, State, parse_facts};
pub use verdict::{Verdict, exit_code, overall, snippet};
