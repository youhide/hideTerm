//! Commands other programs ask hideTerm to run, handed to the hideTerm that
//! is already open.
//!
//! `hideterm -e <program>` connects to the running app, sends one
//! [`OpenRequest`] as a line of JSON, and waits for a one-byte answer. The
//! socket sits next to the session server's, where only the user can reach
//! it.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{Listener, ListenerOptions, Name, Stream};
use serde::{Deserialize, Serialize};

/// The longest request read: more than any system lets a command line be.
const MAX_REQUEST: u64 = 16 * 1024 * 1024;
/// How long after another hideTerm quit its place is taken.
const RETRY: Duration = Duration::from_millis(200);
const TAKEN: u8 = b'+';

/// A command to run, once, in a new tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequest {
    /// The program and its arguments, run as they are.
    pub command: Vec<String>,
    /// Where it starts; the profile's directory if `None`.
    pub directory: Option<PathBuf>,
}

/// Hands `request` to the hideTerm listening at `name`; false if there is
/// none, or it did not take it, and the request is still to be run.
pub fn hand_over(name: Name<'static>, request: &OpenRequest) -> bool {
    let Ok(stream) = Stream::connect(name) else {
        return false;
    };
    let send = || -> Result<bool> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        (&stream).write_all(&line)?;
        let mut answer = [0];
        (&stream).read_exact(&mut answer)?;
        Ok(answer[0] == TAKEN)
    };
    send().unwrap_or_else(|error| {
        log::warn!("the running hideTerm did not take the command: {error:#}");
        false
    })
}

/// Listens at `name`, on threads of its own, for what [`hand_over`] sends.
/// `take` says whether it takes a request. While another hideTerm listens
/// there, waits for it to quit: after an update, the new version starts
/// before the old one is gone.
pub fn listen<F>(name: Name<'static>, take: F) -> Result<()>
where
    F: Fn(OpenRequest) -> bool + Clone + Send + 'static,
{
    let mut other = Stream::connect(name.borrow()).ok();
    let mut listener = match other {
        Some(_) => None,
        None => Some(bind(&name)?),
    };
    thread::Builder::new()
        .name("handoff".into())
        .spawn(move || {
            let listener = loop {
                if let Some(listener) = listener.take() {
                    break listener;
                }
                if let Some(stream) = other.take() {
                    // Nothing comes: this ends when the other one does.
                    let _ = (&stream).read(&mut [0]);
                }
                thread::sleep(RETRY);
                other = Stream::connect(name.borrow()).ok();
                if other.is_none() {
                    listener = bind(&name)
                        .inspect_err(|error| log::debug!("{error:#}"))
                        .ok();
                }
            };
            serve(&listener, &take);
        })?;
    Ok(())
}

fn bind(name: &Name<'static>) -> Result<Listener> {
    ListenerOptions::new()
        .name(name.clone())
        .try_overwrite(true)
        .create_sync()
        .context("failed to listen for commands")
}

fn serve<F>(listener: &Listener, take: &F)
where
    F: Fn(OpenRequest) -> bool + Clone + Send + 'static,
{
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                log::warn!("a command could not be handed over: {error}");
                continue;
            }
        };
        let take = take.clone();
        // A thread each: one that says nothing holds up no other.
        let answering = thread::Builder::new()
            .name("handoff-request".into())
            .spawn(move || answer(&stream, take));
        if let Err(error) = answering {
            log::warn!("a command could not be handed over: {error}");
        }
    }
}

fn answer(stream: &Stream, take: impl Fn(OpenRequest) -> bool) {
    let mut line = Vec::new();
    match BufReader::new(stream.take(MAX_REQUEST)).read_until(b'\n', &mut line) {
        // Another hideTerm, which waited for its turn and is gone.
        Ok(0) => return,
        // Cut short: the sender is gone, and half a command must not run.
        Ok(_) if line.last() != Some(&b'\n') => return,
        Ok(_) => {}
        Err(error) => {
            log::warn!("a command could not be read: {error}");
            return;
        }
    }
    match serde_json::from_slice(&line) {
        Ok(request) => {
            if take(request) {
                let mut stream = stream;
                let _ = stream.write_all(&[TAKEN]);
            }
        }
        Err(error) => log::warn!("a command could not be understood: {error}"),
    }
}
