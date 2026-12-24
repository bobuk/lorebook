//! `lb view`: this memory in the browser of this computer, read only. It listens on 127.0.0.1
//! until Ctrl+C; every read of the memory needs the key of the session.

mod server;

use std::io::Write as _;
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::{Context as _, Result};
use serde_json::json;
use signal_hook::{consts::SIGINT, flag::register_conditional_default};

use crate::ctx::{open, reader};
use crate::out::Out;

/// The program that opens an address in the person's browser.
const OPENER: &str = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };

pub fn run(o: &Out, dir: Option<&Path>) -> Result<()> {
    // Who starts lb may ignore Ctrl+C, as a shell does for what it runs with `&`. lb inherits that
    // and would stay behind for ever, so Ctrl+C gets its usual effect back.
    register_conditional_default(SIGINT, Arc::new(AtomicBool::new(true))).context("no way to end on Ctrl+C")?;
    let c = open(dir)?;
    let name = c.repo.file_name().map(|n| n.to_string_lossy().into_owned());
    let (reader, missing) = reader(c)?;
    let (key, ticket) = (secret()?, secret()?);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("no port on 127.0.0.1")?;
    // The key is in the fragment: a browser sends that part to nobody.
    let page = format!("http://127.0.0.1:{}/#", listener.local_addr()?.port());
    let url = format!("{page}key={key}");
    o.print(
        &json!({ "ready": true, "url": url }),
        &format!("{url}\nThis memory is open for reading at the address above. Ctrl+C ends it."),
    );
    std::io::stdout().flush()?;
    if !o.json {
        // Everybody on this computer can read the arguments of a program, so the browser gets a
        // ticket that is good for one exchange and not the key.
        launch(format!("{page}ticket={ticket}"));
    }
    server::serve(listener, reader, name.unwrap_or_default(), missing, key, ticket)
}

/// 256 random bits as text.
fn secret() -> Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).context("no random key for the session")?;
    Ok(hex::encode(b))
}

/// Opens the browser. When that fails, the address stays good: the person opens it.
fn launch(url: String) {
    std::thread::spawn(move || {
        // In a process group of its own, so Ctrl+C here does not close a browser it started.
        let status = Command::new(OPENER)
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .status();
        let why = match status {
            Ok(s) if s.success() => return,
            Ok(s) => format!("{OPENER}: {s}"),
            Err(e) => format!("{OPENER}: {e}"),
        };
        eprintln!("lb: note: the browser did not open ({why}): open the address yourself");
    });
}
