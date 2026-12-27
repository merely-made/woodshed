//! Translate portable requests at the boundary to native dialogs and workers.
use super::{AppState, dialogs::Dialog};
use crate::identity::parse_contact_token;
use crate::project_io::{ProjectCommand as Job, ProjectReply, ProjectRequest, ProjectUpdate};
use genet_clipboard::ClipboardItem;
use hocket_app::{Command, Request, Ticket, Update};
use hocket_project::handoff::HandoffSender;
use personae::IdentityProvider;

impl AppState {
    pub(crate) fn dispatch_requests(&mut self) {
        for Request { ticket, command } in self.app.drain_requests() {
            match self.dispatch(ticket, command) {
                Ok(None) => {},
                Ok(Some(update)) => {
                    self.app.apply(ticket.reply(update));
                },
                Err(reason) => {
                    self.fail_request(ticket, reason);
                },
            }
        }
    }

    fn send(&self, ticket: Ticket, command: Job) -> Result<(), String> {
        if self
            .project_worker
            .command(ProjectRequest { ticket, command })
        {
            Ok(())
        } else {
            Err("project worker stopped".into())
        }
    }

    fn dispatch(&mut self, ticket: Ticket, command: Command) -> Result<Option<Update>, String> {
        macro_rules! choose {
            ($dialog:expr) => {
                match (self.choose)($dialog) {
                    Some(path) => path,
                    None => return Ok(Some(Update::Cancelled)),
                }
            };
        }
        let job = match command {
            Command::WriteAudio { label, wav } => {
                if let Some(clipboard) = self.clipboard.as_mut() {
                    clipboard
                        .write(
                            &ClipboardItem::new()
                                .with_custom("audio/wav", wav)
                                .with_text(label),
                        )
                        .map_err(|e| format!("copy audio: {e}"))?;
                }
                return Ok(Some(Update::AudioWritten));
            },
            Command::ReadAudio => {
                let bytes = self
                    .clipboard
                    .as_mut()
                    .and_then(|c| c.read_format("audio/wav").ok());
                return Ok(Some(Update::AudioRead(bytes)));
            },
            Command::CopyToken => {
                let token = self.contact_token().ok_or("identity unavailable")?;
                self.clipboard
                    .as_mut()
                    .ok_or("clipboard unavailable")?
                    .write(&ClipboardItem::new().with_text(token))
                    .map_err(|e| format!("copy token: {e}"))?;
                self.reshare_notice = false;
                return Ok(Some(Update::TokenCopied));
            },
            Command::PasteRecipient => {
                let text = self
                    .clipboard
                    .as_mut()
                    .ok_or("clipboard unavailable")?
                    .read_text()
                    .map_err(|e| format!("paste: {e}"))?;
                let key = parse_contact_token(&text).map_err(|e| format!("recipient: {e}"))?;
                return Ok(Some(Update::Recipient(key)));
            },
            Command::WriteHandoff {
                name,
                recipient,
                bundle,
                media,
            } => {
                let identity = self.identity.as_ref().map_err(|_| "identity unavailable")?;
                let path = choose!(Dialog::Send(name));
                let sender = HandoffSender::attest(bundle.session.id, identity)
                    .map_err(|e| format!("hand off: {e}"))?;
                self.signing = Some((ticket, path));
                Job::PrepareHandoff {
                    sender,
                    bundle,
                    media,
                    recipient,
                }
            },
            Command::ReadHandoff => {
                let recipient = self
                    .identity
                    .as_ref()
                    .map_err(|_| "identity unavailable")?
                    .master_public_key();
                Job::ReadHandoff {
                    path: choose!(Dialog::Receive),
                    recipient,
                }
            },
            Command::Separate {
                source,
                samples,
                sample_rate,
                cancel,
            } => {
                self.start_stems(ticket, source, samples, sample_rate, cancel)?;
                return Ok(None);
            },
            other => match self
                .sources
                .job(other, self.app.project_label(), &mut self.choose)?
            {
                Some(job) => job,
                None => return Ok(Some(Update::Cancelled)),
            },
        };
        self.send(ticket, job)?;
        Ok(None)
    }

    fn fail_request(&mut self, ticket: Ticket, reason: String) {
        self.signing.take_if(|(t, _)| *t == ticket);
        self.app.apply(ticket.reply(Update::Failed(reason)));
    }

    pub(crate) fn apply_project_update(&mut self, reply: ProjectReply) {
        let ProjectReply { ticket, update } = reply;
        if !self.app.awaiting(ticket) {
            return;
        }
        let result = match update {
            ProjectUpdate::Prepared(prepared) => {
                // Only the first preparation for this exact live hand-off may be signed.
                let Some((_, path)) = self.signing.take_if(|(t, _)| *t == ticket) else {
                    return;
                };
                let outcome = self
                    .identity
                    .as_ref()
                    .map_err(|_| "identity unavailable".to_string())
                    .and_then(|identity| {
                        prepared
                            .sign(identity)
                            .map_err(|e| format!("hand off: {e}"))
                    })
                    .and_then(|envelope| self.send(ticket, Job::WriteHandoff { path, envelope }));
                if let Err(e) = outcome {
                    self.fail_request(ticket, e);
                }
                return;
            },
            ProjectUpdate::HandoffWritten { path } => {
                if self.signing.is_some() {
                    return;
                }
                Update::HandoffWritten { path }
            },
            ProjectUpdate::HandoffReceived { received } => Update::HandoffReceived(received),
            ProjectUpdate::Failed { action, message } => {
                self.fail_request(ticket, format!("{action}: {message}"));
                return;
            },
            other => self.sources.update(other),
        };
        self.app.apply(ticket.reply(result));
    }
}
