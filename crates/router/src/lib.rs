//! The vorqify router: which computers answer a question, and what happens
//! when one of them leaves.
//!
//! This crate does no input or output. [`path`] is plain arithmetic, and
//! [`Node`] turns events ("this link closed") into actions ("open a link to that
//! member"). The caller owns the sockets and the clock, so the same code runs in
//! the real program and in a simulation with thousands of lost computers.
//!
//! The rules are explained in `docs/ARCHITECTURE.md`, section 5.

mod data;
mod message;
mod node;
pub mod path;
mod peers;

pub use data::{Data, Stored};
pub use message::{Close, Control, Frame, LinkMessage, MemberId, Open, QuestionId, Refusal};
pub use node::{Action, Config, Event, Lane, LinkId, Member, Node, Note, QuestionState, RunId};
