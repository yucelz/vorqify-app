//! The background program that shares a member's GPU.
//!
//! So far it only runs the router, for tests on one computer.

mod local_net;
mod router;

use anyhow::{Result, bail};

const USAGE: &str = "\
Usage: vorqify-agent router --group FILE --member ID [--events FILE]

Runs the router of one member. For tests on one computer only: the connections
between routers have no encryption yet.

  --group FILE    the members and their addresses, see crates/agent/src/router.rs
  --member ID     which member this is
  --events FILE   add one JSON line to this file for everything worth knowing";

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some("router") {
        bail!("{USAGE}");
    }
    let (mut group, mut member, mut events) = (None, None, None);
    while let Some(name) = arguments.next() {
        let value = arguments.next();
        match name.as_str() {
            "--group" => group = value,
            "--member" => member = value,
            "--events" => events = value,
            _ => bail!("{USAGE}"),
        }
    }
    let (Some(group), Some(member)) = (group, member) else {
        bail!("{USAGE}")
    };
    let options = router::Options {
        group: serde_json::from_slice(&std::fs::read(group)?)?,
        member: member.parse()?,
        events: events.map(Into::into),
    };
    tokio::runtime::Runtime::new()?.block_on(router::run(options))
}
