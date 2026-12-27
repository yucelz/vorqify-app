//! The messages between the agent and vorqify-server, and their signatures.
//!
//! Apart from the rest, so that vorqify-server can use exactly the same code. Every
//! message is a POST with JSON to an address below the one of the server:
//!
//! | Address   | The computer sends                | The server answers              |
//! |-----------|-----------------------------------|---------------------------------|
//! | `report`  | a signed [`Report`](orders::Report), every 10 seconds and at each change | a signed [`Order`](orders::Order), at once |
//! | `members` | a [`ListRequest`](members::ListRequest) | a [`SignedList`](members::SignedList), when the members change, or after about 20 seconds |
//! | `question` | a signed [`Fetch`](questions::Fetch), if it holds the first part | a [`Question`](questions::Question), or `null` after about 10 seconds |
//! | `answer`  | a signed [`Update`](questions::Update) with new words | a [`Reply`](questions::Reply), at once |
//!
//! Any other status than 200 is a refusal. The computer tries again later.
//!
//! A computer must be in the list as soon as it reports the state `loading`, because
//! its router gets the list before the engine starts. It leaves the list with
//! `paused`, `problem`, `off`, or when it reports nothing for about 30 seconds.
//! `crates/network/examples/member_server.rs` is a small server that does all this.

pub mod members;
pub mod orders;
pub mod questions;
pub mod signature;

pub use iroh_base::{PublicKey, SecretKey};
