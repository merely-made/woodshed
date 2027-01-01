use super::*;

#[test]
fn same_project_and_request_number_do_not_authorize_a_different_mount() {
    let mut a = HocketApp::new(RecorderMount::new(11), Services::files());
    let mut b = HocketApp::from_recorder(
        RecorderMount::new(12),
        Services::files(),
        Recorder::new(
            a.recorder.session.clone(),
            a.recorder.history.clone(),
            a.recorder.store.clone(),
            a.recorder.missing_media.clone(),
        ),
    );
    a.choose_project_to_save();
    b.choose_project_to_save();
    let left = a.drain_requests().next().unwrap();
    let right = b.drain_requests().next().unwrap();
    assert_eq!(left.ticket.scope, right.ticket.scope);
    assert_eq!(left.ticket.request, right.ticket.request);
    let update = || Update::Saved {
        path: "left.hock".into(),
        saved_head: a.recorder.history.head,
        incomplete: false,
    };
    b.apply(left.ticket.reply(update()));
    assert!(b.is_project_io_active());
    assert_eq!(b.project_label(), "untitled");
    a.apply(left.ticket.reply(update()));
    assert_eq!(a.project_label(), "left");
    assert!(b.is_project_io_active());
}

fn app(services: Services) -> HocketApp {
    HocketApp::new(RecorderMount::new(1), services)
}

fn request(app: &mut HocketApp) -> Request {
    let mut requests = app.drain_requests();
    let request = requests.next().expect("a request");
    assert!(requests.next().is_none());
    request
}

fn edit(app: &mut HocketApp) {
    let id = app.recorder.session.tracks[0].id;
    app.recorder
        .append_imported_audio(id, &[0.125; 128], 48_000, 1)
        .unwrap();
}

fn blank() -> LoadedProject {
    LoadedProject {
        bundle: Recorder::default().project_bundle(),
        media: InMemoryStore::new(),
        missing_media: BTreeSet::new(),
        unreadable_media: BTreeSet::new(),
    }
}

#[test]
fn reopening_the_same_mount_cannot_reuse_an_old_ticket() {
    let mut first = app(Services::files());
    first.choose_project_to_open();
    let old = request(&mut first).ticket;
    let mut next = HocketApp::from_recorder(first.mount(), Services::files(), first.recorder);
    next.choose_project_to_open();
    let live = request(&mut next).ticket;
    assert_eq!(old.request, live.request);
    assert_eq!(old.scope, live.scope);
    assert!(!next.apply(old.reply(Update::Cancelled)));
    assert!(next.apply(live.reply(Update::Cancelled)));
}

#[test]
fn save_before_close_tracks_the_admitted_revision_and_rechecks_after_approval() {
    let mut a = app(Services::files());
    edit(&mut a);
    assert!(!a.request_close());
    a.choose_project_to_save();
    let Request {
        ticket,
        command:
            Command::Save {
                saved_head,
                path: None,
                ..
            },
    } = request(&mut a)
    else {
        panic!()
    };
    let mut wrong = ticket;
    wrong.scope.generation += 1;
    assert!(!a.apply(wrong.reply(Update::Cancelled)));
    assert!(!a.apply(ticket.reply(Update::Exported { path: "bad".into() })));
    a.discard_for_preservation();
    assert!(!a.may_close());
    edit(&mut a);
    assert!(a.apply(ticket.reply(Update::Saved {
        path: "one.hock".into(),
        saved_head,
        incomplete: false
    })));
    assert!(a.is_dirty());
    assert!(a.preservation_pending());
    assert!(!a.may_close());
    a.choose_project_to_save();
    let Request {
        ticket,
        command:
            Command::Save {
                saved_head,
                path: Some(path),
                ..
            },
    } = request(&mut a)
    else {
        panic!()
    };
    assert_eq!(path, PathBuf::from("one.hock"));
    assert!(a.apply(ticket.reply(Update::Saved {
        path,
        saved_head,
        incomplete: false
    })));
    assert!(a.may_close());
    assert!(!a.apply(ticket.reply(Update::Cancelled)));
    edit(&mut a);
    assert!(!a.may_close());
}

#[test]
fn failed_save_and_cancel_keep_both_projects_until_explicit_discard() {
    let mut a = app(Services::files());
    let original = a.project_scope();
    a.choose_project_to_open();
    let open = request(&mut a).ticket;
    edit(&mut a);
    let loaded = blank();
    let target = loaded.bundle.session.id;
    assert!(a.apply(open.reply(Update::Opened {
        path: "other.hock".into(),
        loaded
    })));
    assert!(a.preservation_pending());
    a.choose_project_to_save();
    let save = request(&mut a).ticket;
    assert_ne!(save, open);
    assert!(a.apply(save.reply(Update::Failed("disk full".into()))));
    assert!(a.preservation_message().contains("disk full"));
    a.cancel_preservation();
    assert_eq!(a.project_scope(), original);
    assert!(a.has_loaded_project());
    a.retry_loaded_project();
    a.discard_for_preservation();
    assert_eq!(
        a.project_scope(),
        ProjectScope {
            session: target,
            generation: 1
        }
    );
    assert!(!a.apply(open.reply(Update::Cancelled)));
    assert!(!a.is_dirty());
}

#[test]
fn library_keeps_renames_and_only_accepts_notices_from_its_active_source() {
    use hocket_project::media::{MediaBuffer, hash_buffer};
    let mut a = app(Services {
        library: true,
        ..Services::files()
    });
    let start = request(&mut a).ticket;
    assert!(a.apply(start.reply(Update::Library(LibraryUpdate::Listed(vec![])))));
    let mut loaded = blank();
    let source = LibrarySource {
        id: loaded.bundle.session.id,
        revision: 1,
    };
    let samples = vec![0.5; 100];
    loaded.missing_media.insert(hash_buffer(&samples, 48_000));
    a.open_kept_project(source.id);
    let fetch = request(&mut a).ticket;
    assert!(a.apply(fetch.reply(Update::Library(LibraryUpdate::Fetched {
        source,
        title: Title::default(),
        loaded
    }))));
    let changed = || Update::Notice {
        source,
        notice: Notice::Changed,
    };
    assert!(!a.apply(start.reply(changed())));
    assert!(a.apply(fetch.reply(changed())));
    assert!(a.other_device_changed());
    assert!(a.apply(fetch.reply(Update::Notice {
        source,
        notice: Notice::Audio(vec![
            MediaBuffer {
                samples: vec![0.2; 100],
                sample_rate: 48_000
            },
            MediaBuffer {
                samples,
                sample_rate: 48_000
            }
        ])
    })));
    assert!(a.recorder.missing_media.is_empty());
    assert_eq!(a.recorder.store.len(), 1);
    assert!(!a.is_dirty());
    a.shared.name = cambium::TextInput::new("take one");
    a.show_other_device(None);
    assert!(a.drain_requests().next().is_none());
    a.choose_project_to_save();
    let Request {
        ticket,
        command:
            Command::Library(LibraryCommand::Keep {
                title,
                source: Some(base),
                ..
            }),
    } = request(&mut a)
    else {
        panic!()
    };
    assert_eq!(source, base);
    a.shared.name = cambium::TextInput::new("take two");
    let new_source = LibrarySource {
        revision: 2,
        ..source
    };
    assert!(a.apply(ticket.reply(Update::Library(LibraryUpdate::Kept {
        source: new_source,
        title,
        behind: false
    }))));
    assert_eq!(a.project_label(), "take two");
    assert!(a.is_dirty());
    assert!(!a.apply(fetch.reply(changed())));
    assert!(!a.apply(ticket.reply(changed())));
    assert!(!a.other_device_changed());
    a.choose_project_copy();
    let copy = request(&mut a).ticket;
    assert!(a.apply(copy.reply(Update::Saved {
        path: "copy.hock".into(),
        saved_head: a.recorder.history.head,
        incomplete: false
    })));
    assert!(a.is_dirty());
    assert!(!a.request_close());
    a.discard_for_preservation();
    assert!(a.may_close());
    a.shared.name = cambium::TextInput::new("take three");
    assert!(!a.may_close());
}

#[test]
fn recorder_only_has_no_host_requests_and_prompts_only_for_available_choices() {
    let mut a = app(Services::default());
    edit(&mut a);
    a.choose_mix_export();
    a.choose_project_to_open();
    a.choose_project_to_save();
    a.paste_recipient();
    a.copy_audio();
    a.separate_stems();
    a.pack_action(audio_pack_views::PackAction::Bundled);
    assert!(a.drain_requests().next().is_none());
    assert!(!a.request_close());
    assert!(!a.preservation_message().contains("Save"));
    a.discard_for_preservation();
    assert!(a.may_close());
}

use hocket_recorder::{AudioAvailability, AudioObservation, CaptureMode, CaptureToken, LayerKey};
struct Output(u32);

impl RecorderAudio for Output {
    fn availability(&self) -> AudioAvailability {
        AudioAvailability {
            sample_rate: self.0,
            ..AudioAvailability::default()
        }
    }
    fn poll(&mut self) -> AudioObservation {
        AudioObservation::default()
    }
    fn set_clock(&mut self, _: f32, _: u8, _: u8, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn set_click(&mut self, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn begin_capture(&mut self, _: CaptureToken, _: CaptureMode) -> Result<(), String> {
        panic!("output only")
    }
    fn stop_free_capture(&mut self, _: CaptureToken) -> Result<(), String> {
        panic!("output only")
    }
    fn play_layer(
        &mut self,
        _: LayerKey,
        _: Vec<f32>,
        _: u32,
        _: f32,
        _: bool,
    ) -> Result<(), String> {
        Ok(())
    }
    fn stop_layer(&mut self, _: LayerKey) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn pending_microphone_permission_blocks_open_and_close_even_after_discard() {
    let mut a = app(Services::files());
    let mut audio = Output(48_000);
    a.recorder.set_input_on_demand(true);
    a.recorder.arm(0);
    a.recorder.toggle_record();
    a.tick(&mut audio, 500, 0.01);
    let token = a.recorder.input_request().unwrap();
    a.choose_project_to_open();
    assert!(a.drain_requests().next().is_none());
    assert!(!a.request_close());
    a.discard_for_preservation();
    assert!(!a.may_close());
    a.recorder
        .resolve_input(token, &mut audio, Err("declined".into()));
    a.discard_for_preservation();
    assert!(a.may_close());
}

#[test]
fn stems_cancel_or_commit_on_the_audio_tick_only() {
    let mut a = app(Services {
        stems: true,
        ..Services::default()
    });
    a.recorder.session.tracks[0].armed = true;
    edit(&mut a);
    a.separate_stems();
    let Request {
        ticket,
        command: Command::Separate { cancel, .. },
    } = request(&mut a)
    else {
        panic!()
    };
    assert!(a.apply(ticket.reply(Update::StemProgress(0.7))));
    assert_eq!(a.stems_fraction(), Some(0.7));
    a.cancel_stems();
    assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
    let stems = || Update::Separated(vec![("bass".into(), vec![0.25; 128], 48_000)]);
    assert!(!a.apply(ticket.reply(stems())));
    let before = a.recorder.session.tracks.len();
    a.separate_stems();
    let job = request(&mut a).ticket;
    assert!(a.apply(job.reply(stems())));
    assert!(!a.apply(job.reply(stems())));
    assert_eq!(a.recorder.session.tracks.len(), before);
    a.tick(&mut Output(0), 1000, 0.1);
    assert_eq!(
        a.recorder.session.tracks.len(),
        before + 1,
        "{}",
        a.project_status_label()
    );
}

#[test]
fn clipboard_wav_remains_local_and_paste_requires_the_original_target() {
    let mut a = app(Services {
        clipboard: true,
        mix_export: true,
        ..Services::default()
    });
    a.recorder.session.tracks[0].armed = true;
    edit(&mut a);
    a.export_session_bars();
    a.adjust_export_bars(-127);
    a.choose_mix_export();
    let Request {
        ticket,
        command:
            Command::ExportMix {
                length: ExportLength::Bars(1),
                ..
            },
    } = request(&mut a)
    else {
        panic!()
    };
    a.apply(ticket.reply(Update::Cancelled));
    a.copy_audio();
    let Request {
        ticket,
        command: Command::WriteAudio { wav, .. },
    } = request(&mut a)
    else {
        panic!("{}", a.project_status_label())
    };
    assert!(wav.starts_with(b"RIFF"));
    a.apply(ticket.reply(Update::AudioWritten));
    a.paste_audio();
    let read = request(&mut a).ticket;
    a.recorder.session.tracks[0].armed = false;
    a.apply(read.reply(Update::AudioRead(Some(wav))));
    assert_eq!(a.recorder.session.tracks[0].layers.len(), 1);
    a.recorder.session.tracks[0].armed = true;
    a.paste_audio();
    let read = request(&mut a).ticket;
    a.apply(read.reply(Update::AudioRead(None)));
    assert_eq!(a.recorder.session.tracks[0].layers.len(), 2);
}

#[test]
fn rendered_kit_requires_the_original_clock_and_handoff_leaves_the_kit_local() {
    use audio_pack_views::PackAction;
    let mut a = app(Services {
        packs: true,
        handoff: true,
        ..Services::default()
    });
    a.recorder.session.tracks[0].armed = true;
    a.pack_action(PackAction::Bundled);
    let kit = audio_packs::bundled_drum_kit().unwrap();
    let id = kit.definition().patterns.keys().next().unwrap().clone();
    let selection = audio_packs::PackSelection::new(kit, &id).unwrap();
    let load = request(&mut a).ticket;
    assert!(a.apply(load.reply(Update::PackLoaded(selection.clone()))));
    let edit = audio_packs::PackEdit::ExtendTo(3);
    let revision = selection.revision();
    a.pack_action(PackAction::Edit { revision, edit });
    a.pack_action(PackAction::AddLoop);
    assert!(a.pack_notice.contains("3 bars long"), "{}", a.pack_notice);
    a.recorder.audio_pack = Some(selection);
    a.pack_action(PackAction::AddLoop);
    let render = request(&mut a).ticket;
    a.recorder.session.bpm += 1.0;
    assert!(a.apply(render.reply(Update::PackRendered(vec![0.1; 128]))));
    assert!(a.recorder.session.tracks[0].layers.is_empty());
    let sender = Ed25519PublicKey::from_bytes(&[1; 32]).unwrap();
    a.paste_recipient();
    let paste = request(&mut a).ticket;
    assert!(a.apply(paste.reply(Update::Recipient(sender))));
    a.hand_off();
    let Request {
        ticket,
        command: Command::WriteHandoff { bundle, .. },
    } = request(&mut a)
    else {
        panic!()
    };
    assert!(bundle.audio_pack.is_none());
    assert!(a.recorder.audio_pack.is_some());
    assert!(a.apply(ticket.reply(Update::Cancelled)));
    a.choose_handoff_to_open();
    let receive = request(&mut a).ticket;
    let incoming = blank();
    let target = incoming.bundle.session.id;
    assert!(
        a.apply(receive.reply(Update::HandoffReceived(ReceivedHandoff {
            sender,
            bundle: incoming.bundle,
            media: incoming.media
        })))
    );
    a.accept_incoming();
    assert!(a.preservation_pending());
    assert_ne!(a.project_scope().session, target);
    a.discard_for_preservation();
    assert_eq!(a.project_scope().session, target);
    assert!(a.is_dirty());
}

#[test]
fn shared_styles_only_address_hocket_classes() {
    let css = theme::sheet();
    for rule in css.split('}') {
        let Some((selector, _)) = rule.split_once('{') else {
            continue;
        };
        for item in selector.split(',') {
            assert!(item.trim().starts_with(".hocket-"), "{item}");
            for name in item.split('.').skip(1) {
                assert!(name.starts_with("hocket-"), "{name}");
            }
        }
    }
}

#[test]
fn save_preserves_the_loaded_set_of_missing_and_unreadable_audio() {
    use hocket_project::media::hash_buffer;
    let mut a = app(Services::files());
    let mut loaded = blank();
    let absent = hash_buffer(&[0.25; 64], 48_000);
    let corrupt = hash_buffer(&[0.5; 64], 48_000);
    loaded.missing_media.insert(absent);
    loaded.unreadable_media.insert(corrupt);
    a.choose_project_to_open();
    let open = request(&mut a).ticket;
    let path = PathBuf::from("incomplete.hock");
    assert!(a.apply(open.reply(Update::Opened {
        path: path.clone(),
        loaded
    })));
    edit(&mut a);
    assert!(!a.request_close());
    a.choose_project_to_save();
    let Request {
        ticket,
        command:
            Command::Save {
                saved_head,
                allowed_missing,
                media,
                ..
            },
    } = request(&mut a)
    else {
        panic!()
    };
    assert_eq!(allowed_missing, BTreeSet::from([absent, corrupt]));
    assert_eq!(media.len(), 1);
    assert!(a.apply(ticket.reply(Update::Saved {
        path: "unrelated.hock".into(),
        saved_head,
        incomplete: true
    })));
    assert!(a.is_dirty());
    assert!(!a.may_close());
    assert!(a.preservation_pending());
    a.choose_project_to_save();
    let retry = request(&mut a).ticket;
    assert!(a.apply(retry.reply(Update::Saved {
        path,
        saved_head,
        incomplete: true
    })));
    assert!(a.may_close());
}

#[test]
fn a_failed_library_open_can_retry_without_accepting_an_earlier_listing() {
    let mut a = app(Services {
        library: true,
        ..Services::default()
    });
    let first = request(&mut a).ticket;
    assert!(a.apply(first.reply(Update::Failed("offline".into()))));
    assert!(!a.can_save());
    a.open_library();
    let retry = request(&mut a).ticket;
    assert!(!a.apply(first.reply(Update::Library(LibraryUpdate::Listed(vec![])))));
    assert!(a.apply(retry.reply(Update::Library(LibraryUpdate::Listed(vec![])))));
    assert!(a.can_save());
}

#[test]
fn unavailable_library_names_the_file_fallback_without_masking_save_errors() {
    let mut a = app(Services {
        library: true,
        ..Services::files()
    });
    let open = request(&mut a).ticket;
    assert!(a.apply(open.reply(Update::Failed("offline".into()))));
    assert_eq!(a.project_status_label(), "using .hock files");
    edit(&mut a);
    assert!(a.project_status_label().contains("unsaved changes"));
    a.choose_project_to_save();
    let save = request(&mut a);
    assert!(matches!(save.command, Command::Save { path: None, .. }));
    assert!(a.apply(save.ticket.reply(Update::Failed("disk full".into()))));
    assert!(a.project_status_label().contains("disk full"));
}
