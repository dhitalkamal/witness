//! witness: proves what really happened on a web page.
//!
//! layers, imports pointing inward only:
//! domain (pure types and verdict rules) <- check (the use case) <- cdp (chrome)
//! and the cli in main.rs.

pub mod cdp;
pub mod check;
pub mod domain;
pub mod fresh;
pub mod mcp;
pub mod receipt;
pub mod replay;
pub mod run;
