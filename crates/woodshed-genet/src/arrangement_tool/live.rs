use super::*;
use crate::storage::{CUSTODY_APP, app_declaration};
use authoring_host::{Outcome, Owner as _};
use domain_store::{
    Resident,
    live::{Command, Decision, Edits, Material, Owner, Request as Incoming},
};

pub(super) struct Handoff {
    owner: Owner,
    exchange: Exchange,
    pending: Option<Incoming>,
}

struct Exchange {
    offer: Offer,
    origin: Option<(String, String)>,
    read: bool,
    review: Option<Proposal>,
    approved: bool,
    checked: bool,
}

fn rejected(why: Rejection<String>) -> Decision {
    match why {
        Rejection::Refused(reason) => Decision::Refused(reason),
        Rejection::Stale => Decision::Stale,
    }
}

impl Exchange {
    fn new(offer: Offer) -> Self {
        Self {
            offer,
            origin: None,
            read: false,
            review: None,
            approved: false,
            checked: false,
        }
    }

    fn material(&self) -> Material {
        Material::Arrangement {
            ticks: self.offer.target.ticks(),
            spans: self
                .offer
                .operations
                .iter()
                .map(|i| (i.start, i.end))
                .collect(),
        }
    }

    fn accept(
        &mut self,
        ui: &mut UiState,
        caller: &str,
        tool: &str,
        command: &Command,
    ) -> Result<(), Decision> {
        if !ui.current_shared_timing(&self.offer.target) {
            return Err(Decision::Stale);
        }
        if matches!(command, Command::Read) && self.origin.is_none() {
            let name = format!("{caller:?} · {tool:?}");
            if !ui
                .arrangement_editor
                .timing
                .bind_tool(&self.offer.target, &name)
            {
                return Err(Decision::Stale);
            }
            self.origin = Some((caller.to_owned(), tool.to_owned()));
            self.offer.author = name.clone();
            ui.arrangement_editor.timing.live_prompt(
                format!(
                    "Let {name} read the selected timing within {} ticks?",
                    self.offer.target.ticks()
                ),
                Some("Allow reading"),
            );
            return Ok(());
        }
        if !self.read
            || !self
                .origin
                .as_ref()
                .is_some_and(|(c, t)| c == caller && t == tool)
        {
            return Err(Decision::Refused("This tool was not admitted".into()));
        }
        match command {
            Command::Review(Edits::Arrangement(edits)) if self.review.is_none() => {
                let r = &self.offer;
                let proposal = Proposal {
                    request_id: r.request_id.clone(),
                    schema: r.schema.clone(),
                    owner: r.owner.clone(),
                    expected: r.expected,
                    target: r.target.clone(),
                    author: r.author.clone(),
                    operations: edits
                        .iter()
                        .map(|&(slot, start, end)| PlacementEdit {
                            slot,
                            interval: Interval { start, end },
                        })
                        .collect(),
                };
                ui.review_timing(proposal.clone()).map_err(rejected)?;
                self.review = Some(proposal);
                ui.arrangement_editor.timing.live_prompt("Allow this exact change when all participating tools are ready? Save stays separate.".into(),Some("Approve draft edit"));
                Ok(())
            },
            Command::Check | Command::Apply if self.approved => {
                ui.check(self.review.as_ref().ok_or(Decision::Stale)?)
                    .map_err(rejected)?;
                if matches!(command, Command::Check) {
                    self.checked = true;
                } else if !self.checked {
                    return Err(Decision::Refused(
                        "Check the reviewed timing before applying".into(),
                    ));
                }
                Ok(())
            },
            _ => Err(Decision::Refused(
                "Unexpected command for this timing offer".into(),
            )),
        }
    }

    fn confirm(&mut self, ui: &mut UiState) -> Decision {
        if !ui.current_shared_timing(&self.offer.target) {
            return Decision::Stale;
        }
        if let Some(review) = &self.review {
            if let Err(why) = ui.check(review) {
                return rejected(why);
            }
            self.approved = true;
            ui.arrangement_editor
                .timing
                .live_prompt("Approved. Waiting for the other owners.".into(), None);
        } else {
            self.read = true;
            ui.arrangement_editor
                .timing
                .live_prompt("Waiting for a timing proposal.".into(), None);
        }
        Decision::Yes
    }

    fn apply(&mut self, ui: &mut UiState) -> Decision {
        if !self.approved
            || !std::mem::take(&mut self.checked)
            || !ui.current_shared_timing(&self.offer.target)
        {
            return Decision::Stale;
        }
        let Some(proposal) = self.review.take() else {
            return Decision::Stale;
        };
        match ui.submit(&proposal) {
            Outcome::Applied(_) => Decision::Applied,
            Outcome::Refused(reason) => Decision::Refused(reason),
            _ => Decision::Stale,
        }
    }
}

impl Handoff {
    fn run(&mut self, ui: &mut UiState) -> Result<bool, String> {
        if !ui.current_shared_timing(&self.exchange.offer.target) {
            if let Some(request) = self.pending.take() {
                request.reply(Decision::Stale);
            }
            return Err("The shared timing changed. Offer the current selection again.".into());
        }
        if self.pending.is_some() && ui.arrangement_editor.timing.take_consent() {
            let request = self.pending.take().unwrap();
            let decision = if request.is_live() {
                self.exchange.confirm(ui)
            } else {
                Decision::Stale
            };
            let stale = decision != Decision::Yes;
            request.reply(decision);
            if stale {
                return Err("The timing request expired.".into());
            }
        }
        while self.pending.is_none() {
            let Some(request) = self.owner.poll() else {
                break;
            };
            if let Command::Closed(reason) = request.command {
                return Err(reason);
            }
            if let Err(decision) =
                self.exchange
                    .accept(ui, &request.caller, &request.tool, &request.command)
            {
                let reason = format!("Timing not applied: {decision:?}");
                request.reply(decision);
                return Err(reason);
            }
            match request.command {
                Command::Check => request.reply(Decision::Yes),
                Command::Apply => {
                    let result = if request.is_live() {
                        self.exchange.apply(ui)
                    } else {
                        Decision::Stale
                    };
                    let changed = result == Decision::Applied;
                    request.reply(result);
                    return if changed {
                        Ok(true)
                    } else {
                        Err("Timing request expired before applying.".into())
                    };
                },
                _ => self.pending = Some(request),
            }
        }
        Ok(false)
    }
}

impl ToolHost {
    fn handoff(&mut self, ui: &mut UiState, unlocked: bool) -> Result<bool, String> {
        if !unlocked {
            return Err("Unlock the active music Mere to share timing.".into());
        }
        if let Some(offer) = ui.arrangement_editor.timing.take_share() {
            let exchange = Exchange::new(offer);
            let owner = Owner::share(
                Resident::configured().endpoint,
                CUSTODY_APP,
                app_declaration(),
                "Selected Card or rest timing".into(),
                exchange.material(),
                self.wake.clone().ok_or("The editor is not running")?,
            )?;
            self.live = Some(Handoff {
                owner,
                exchange,
                pending: None,
            });
        }
        self.live
            .as_mut()
            .ok_or("The timing offer ended".to_string())?
            .run(ui)
    }
}

pub(super) fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let timing = &ctx.runner.state().arrangement_editor.timing;
    if !timing.sharing() {
        if let Some(mut old) = shared.arrangement_tool.live.take() {
            if let Some(request) = old.pending.take() {
                request.reply(Decision::Refused("Selection withdrawn".into()));
            }
        }
        return;
    }
    let unlocked = shared
        .store_binding
        .as_ref()
        .is_some_and(|binding| binding.is_unlocked() && matches!(binding.workspace(), Ok(Some(_))));
    ctx.runner.update(|ui| {
        let host = &mut shared.arrangement_tool;
        let message = match host.handoff(ui, unlocked) {
            Ok(false) => return,
            Ok(true) => "Timing applied to the draft. Save arrangement to keep it.".into(),
            Err(reason) => reason,
        };
        host.live = None;
        ui.arrangement_editor.timing.revoke();
        ui.arrangement_editor.notice = Some(message);
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::{fixture, second_start};
    use super::*;

    pub(crate) fn over_resident(endpoint: &str) {
        use std::time::{Duration, Instant};
        let mut ui = fixture();
        ui.places.enabled = true;
        ui.share_timing("card-2").unwrap();
        let exchange = Exchange::new(ui.arrangement_editor.timing.take_share().unwrap());
        let owner = Owner::share(
            endpoint.to_owned(),
            CUSTODY_APP,
            app_declaration(),
            "Selected timing".into(),
            exchange.material(),
            Arc::new(|| {}),
        )
        .unwrap();
        let mut live = Handoff {
            owner,
            exchange,
            pending: None,
        };
        let endpoint = endpoint.to_owned();
        let caller = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
                let mut session=domain_store::live::Session::connect(&endpoint,CUSTODY_APP,app_declaration(),"timing:1".into()).await.unwrap();
                let until=Instant::now()+Duration::from_secs(15);
                let id=loop {
                    if let Some(offer)=session.offers().await.unwrap().first(){break offer.id;}
                    assert!(Instant::now()<until);
                    std::thread::sleep(Duration::from_millis(30));
                };
                assert!(matches!(session.read(id).await.unwrap(),Material::Arrangement{spans,..} if spans.len()==1));
                assert_eq!(session.ask(id,edit(0)).await.unwrap(),Decision::Yes);
                assert_eq!(session.ask(id,Command::Check).await.unwrap(),Decision::Yes);
                assert_eq!(session.ask(id,Command::Apply).await.unwrap(),Decision::Applied);
            });
        });
        let until = Instant::now() + Duration::from_secs(30);
        let mut prompts = Vec::new();
        while !live.run(&mut ui).unwrap() {
            assert!(Instant::now() < until && !caller.is_finished());
            if let Some(request) = &live.pending {
                assert_eq!(second_start(&ui), "16");
                let label = match request.command {
                    Command::Read => "Allow reading",
                    Command::Review(_) => "Approve draft edit",
                    _ => panic!("Unexpected prompt"),
                };
                ui.arrangement_editor
                    .timing
                    .answer_live(&live.exchange.offer.target, label);
                prompts.push(label);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(live);
        caller.join().unwrap();
        assert_eq!(prompts, ["Allow reading", "Approve draft edit"]);
        assert_eq!(second_start(&ui), "17");
        ui.undo_arrangement_edit();
        assert_eq!(second_start(&ui), "16");
    }

    fn prepared() -> (UiState, Exchange) {
        let mut ui = fixture();
        assert!(ui.share_timing("card-2").is_err());
        ui.places.enabled = true;
        ui.share_timing("card-2").unwrap();
        let mut exchange = Exchange::new(ui.arrangement_editor.timing.take_share().unwrap());
        match exchange.material() {
            Material::Arrangement { ticks, spans } => {
                assert_eq!(spans.len(), 1);
                assert_eq!(spans[0].0, 16);
                assert!(spans[0].1 <= ticks);
            },
            _ => panic!("wrong domain"),
        }
        exchange
            .accept(&mut ui, "sender", "tool:1", &Command::Read)
            .unwrap();
        assert!(
            exchange
                .accept(&mut ui, "sender", "tool:1", &edit(0))
                .is_err()
        );
        assert_eq!(exchange.confirm(&mut ui), Decision::Yes);
        (ui, exchange)
    }

    fn edit(slot: u32) -> Command {
        Command::Review(Edits::Arrangement(vec![(slot, 17, 23)]))
    }

    #[test]
    fn handoff_checks_the_approved_selection_then_changes_only_the_draft_once() {
        let (mut ui, mut exchange) = prepared();
        let original = ui.set.progression_arrangement.clone();
        let accepted =
            |e: &mut Exchange, ui: &mut UiState, c: &Command| e.accept(ui, "sender", "tool:1", c);
        accepted(&mut exchange, &mut ui, &edit(0)).unwrap();
        assert!(accepted(&mut exchange, &mut ui, &Command::Check).is_err());
        assert_eq!(second_start(&ui), "16");
        assert_eq!(exchange.confirm(&mut ui), Decision::Yes);
        assert!(accepted(&mut exchange, &mut ui, &Command::Apply).is_err());
        accepted(&mut exchange, &mut ui, &Command::Check).unwrap();
        assert!(
            exchange
                .accept(&mut ui, "sender", "tool:2", &Command::Apply)
                .is_err()
        );
        accepted(&mut exchange, &mut ui, &Command::Apply).unwrap();
        assert_eq!(exchange.apply(&mut ui), Decision::Applied);
        assert_eq!(exchange.apply(&mut ui), Decision::Stale);
        assert_eq!(second_start(&ui), "17");
        assert_eq!(ui.set.progression_arrangement, original);
        ui.undo_arrangement_edit();
        assert_eq!(second_start(&ui), "16");
    }

    #[test]
    fn handoff_refuses_identity_changes_out_of_scope_edits_and_a_moved_selection() {
        let (mut ui, mut exchange) = prepared();
        assert!(
            exchange
                .accept(&mut ui, "other", "tool:1", &edit(0))
                .is_err()
        );
        assert!(
            exchange
                .accept(&mut ui, "sender", "tool:1", &edit(1))
                .is_err()
        );
        assert_eq!(second_start(&ui), "16");
        let (mut ui, mut exchange) = prepared();
        exchange
            .accept(&mut ui, "sender", "tool:1", &edit(0))
            .unwrap();
        assert_eq!(exchange.confirm(&mut ui), Decision::Yes);
        exchange
            .accept(&mut ui, "sender", "tool:1", &Command::Check)
            .unwrap();
        ui.arrangement_select(cambium::BackdropSceneEvent::Select("card-1".into()));
        assert_eq!(exchange.apply(&mut ui), Decision::Stale);
        assert_eq!(second_start(&ui), "16");
    }
}
