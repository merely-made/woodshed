//! Opt-in JSONL control of the running desktop owner. No second MIDI session.
use super::{Outcome, Report, pedal::PedalHandle};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case", deny_unknown_fields)]
enum Command {
    Status {
        id: String,
    },
    Trigger {
        id: String,
        /// An action id. `effect-next` and `effect-previous` keep the
        /// spelling they had before actions were data.
        action: String,
        output_revision: u64,
        /// Required JSON key; null for an OS port, integer for BLE.
        generation: serde_json::Value,
    },
}
pub(crate) fn start(handle: PedalHandle) {
    std::thread::spawn(move || {
        run(
            &handle,
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
        )
    });
}

/// The production stream loop is also exercised with bounded in-memory streams.
fn run(handle: &PedalHandle, input: &mut impl BufRead, output: &mut impl Write) {
    let mut used = HashSet::new();
    loop {
        let line = match read_line(input) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(error) => {
                let terminal = error.kind() != std::io::ErrorKind::InvalidData;
                if writeln!(output, "{}", json!({"id":null,"error":error.to_string()}))
                    .and_then(|_| output.flush())
                    .is_err()
                {
                    return;
                }
                if terminal {
                    return;
                }
                continue;
            },
        };
        let response = match serde_json::from_slice::<Command>(&line) {
            Err(error) => json!({"id":null,"error":error.to_string()}),
            Ok(command) => {
                let id = match &command {
                    Command::Status { id } | Command::Trigger { id, .. } => id.clone(),
                };
                if id.is_empty() || id.len() > 128 {
                    json!({"id":id,"error":"id must be 1–128 UTF-8 bytes"})
                } else if used.contains(&id) {
                    json!({"id":id,"error":"Duplicate id refused; no action replayed"})
                } else if used.len() >= 4096 {
                    json!({"id":id,"error":"4096-command session limit reached; no action sent"})
                } else if let Some(unknown) = unknown_action(handle, &command) {
                    json!({"id":id,"error":format!("Unknown action `{unknown}`; nothing sent")})
                } else {
                    used.insert(id.clone());
                    match command {
                        Command::Status { .. } => {
                            let mut status = handle.status();
                            status["id"] = json!(id);
                            status
                        },
                        Command::Trigger {
                            action,
                            output_revision,
                            generation,
                            ..
                        } => {
                            let generation = if generation.is_null() {
                                None
                            } else if let Some(generation) = generation.as_u64() {
                                Some(generation)
                            } else {
                                let response = json!({"id":id,"error":"generation must be null or an unsigned integer"});
                                if writeln!(output, "{response}")
                                    .and_then(|_| output.flush())
                                    .is_err()
                                {
                                    return;
                                }
                                continue;
                            };
                            let action = find(handle, &action).expect("checked above");
                            let (queued, reply) = handle
                                .dispatcher
                                .submit_expected(&action, Some((output_revision, generation)));
                            let report = match reply {
                                None => queued,
                                Some(reply) => reply
                                    .recv_timeout(Duration::from_secs(3))
                                    .unwrap_or_else(|_| Report {
                                        outcome: Outcome::Uncertain,
                                        detail:
                                            "Completion not received; do not retry automatically"
                                                .into(),
                                        ..queued
                                    }),
                            };
                            json!({"id":id,"pedal":report})
                        },
                    }
                }
            },
        };
        if writeln!(output, "{response}")
            .and_then(|_| output.flush())
            .is_err()
        {
            return;
        }
    }
}

fn find(handle: &PedalHandle, id: &str) -> Option<ringdown_model::ActionDef> {
    handle
        .dispatcher
        .actions
        .lock()
        .unwrap()
        .iter()
        .find(|action| action.id.as_str() == id)
        .cloned()
}
/// A trigger naming no current action is refused by name and consumes no id.
fn unknown_action(handle: &PedalHandle, command: &Command) -> Option<String> {
    match command {
        Command::Trigger { action, .. } if find(handle, action).is_none() => Some(action.clone()),
        _ => None,
    }
}

/// Bound each line before allocation; drain an oversized line so it cannot
/// become several commands. EOF closes the input lane, not the desktop app.
fn read_line(input: &mut impl BufRead) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut oversized = false;
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return if oversized {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "JSON line exceeds 4096 bytes",
                ))
            } else if line.is_empty() {
                Ok(None)
            } else {
                Ok(Some(line))
            };
        }
        let end = buf.iter().position(|b| *b == b'\n');
        let count = end.map_or(buf.len(), |i| i + 1);
        if line.len() + count > 4096 {
            oversized = true;
        }
        if !oversized {
            line.extend_from_slice(&buf[..count]);
        }
        input.consume(count);
        if end.is_some() {
            return if oversized {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "JSON line exceeds 4096 bytes",
                ))
            } else {
                Ok(Some(line))
            };
        }
    }
}

#[cfg(test)]
mod tests;
