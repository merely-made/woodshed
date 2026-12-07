use super::*;
use distillery::decision::chat_prompt;
use eidetic::ManifestId;
use esp::infer::{
    GenerationRequest, InferError, InferenceProvider, ModelCapability,
    provider::GenerationCheckpoint, schema::grammar_from_schema,
};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use woodshed_core::{
    StageState,
    suggestions::{Candidate, PracticeContext, RuleReason},
};
use woodshedding::suggestion::Proposal;

const PICK: &str = r#"{"choice":0,"kind":"pick","reason":"Practice the rhythm."}"#;

struct Typist {
    document: &'static str,
    capability: ModelCapability,
}

impl InferenceProvider for Typist {
    fn capability(&self) -> &ModelCapability {
        &self.capability
    }

    fn generate_streaming(
        &self,
        _: &GenerationRequest,
        _: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<String, InferError> {
        Err(InferError::ModelNotLoaded)
    }

    fn generate_checkpointed(
        &self,
        request: &GenerationRequest,
        resume: Option<&GenerationCheckpoint>,
        commit: &mut dyn FnMut(&GenerationCheckpoint) -> Result<(), InferError>,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<GenerationCheckpoint, InferError> {
        let ids: Vec<_> = self.document.bytes().map(u32::from).collect();
        if let Some(saved) = resume {
            if &saved.request != request || saved.token_ids != ids || saved.text != self.document {
                return Err(InferError::InvalidRequest("inconsistent replay".into()));
            }
            return Ok(saved.clone());
        }
        let count = ids
            .iter()
            .take(request.max_tokens)
            .take_while(|_| !stop())
            .count();
        let checkpoint = GenerationCheckpoint {
            placements: vec![],
            session: None,
            request: request.clone(),
            prompt_ids: vec![0],
            token_ids: ids[..count].to_vec(),
            draws: 0,
            acceptance: Default::default(),
            step_start: None,
            text: self.document[..count].into(),
            complete: count == ids.len(),
        };
        commit(&checkpoint)?;
        Ok(checkpoint)
    }
}

fn source(model: &[u8], document: &'static str) -> ModelSource {
    const MODEL_ID: &str = "typist";
    let provider = Typist {
        document,
        capability: ModelCapability {
            model_id: MODEL_ID.into(),
            loader: "test".into(),
            context_window: 8192,
            quantization: None,
            streaming: false,
        },
    };
    let config = br#"{"chat_template":"{{ messages[0].content }}\n{{ messages[1].content }}"}"#;
    let prompt = chat_prompt(config, SYSTEM.into(), ASK.into(), json!({})).unwrap();
    let decider = ModelDecider::bind(
        provider,
        ManifestId::of_blob(model),
        ManifestId::of_blob(b"tokenizer"),
        prompt,
    )
    .unwrap();
    ModelSource::new(decider, MODEL_ID)
}

fn menu() -> Vec<Candidate> {
    let card = StageState::new().card_from_lens().unwrap();
    vec![Candidate {
        card,
        why: RuleReason::CatalogProgression {
            name: "Major".into(),
        },
        catalog_id: "scales:major".into(),
    }]
}

#[test]
fn esp_compiles_both_operations_at_maximum_bounds_and_pick_only() {
    grammar_from_schema(&schema(MAX_MENU, true)).unwrap();
    grammar_from_schema(&schema(1, false)).unwrap();
    grammar_from_schema(&schema(0, true)).unwrap();
}

#[test]
fn stub_turn_binds_the_menu_and_replays_only_in_the_recorded_session() {
    let src = source(b"model", PICK);
    let menu = menu();
    let context = PracticeContext::default();
    let ask = Ask {
        menu: &menu,
        context: &context,
        compose: true,
        cancelled: &|| false,
    };
    let sourced = src.suggest(&ask).unwrap();
    assert_eq!(sourced.suggestion.proposal, Proposal::Pick { choice: 0 });
    assert_eq!(sourced.origin.label(), "typist");
    let Origin::Model {
        tokens,
        provider,
        replay: Some(bytes),
        context_blake3,
        schema_blake3,
        ..
    } = sourced.origin
    else {
        panic!("expected model with replay");
    };
    assert_eq!(tokens, PICK.len() as u64);
    assert_eq!(provider, "typist via test");
    let ctx = format!(
        "\nChoice 0: {}",
        serde_json::to_string(&menu[0].card.label).unwrap()
    );
    assert_eq!(
        context_blake3,
        blake3::hash(ctx.as_bytes()).to_hex().to_string()
    );
    let (schema, checkpoint): (Value, GenerationCheckpoint) =
        serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        schema_blake3,
        blake3::hash(&serde_json::to_vec(&schema).unwrap())
            .to_hex()
            .to_string()
    );
    assert!(checkpoint.request.prompt.contains(&ctx));
    assert!(checkpoint.request.prompt.contains(SYSTEM));
    assert_eq!(src.verify(&bytes).unwrap(), sourced.suggestion);
    assert!(source(b"another model", PICK).verify(&bytes).is_err());
    let mut cut = checkpoint;
    cut.token_ids.pop();
    assert!(
        src.verify(&serde_json::to_vec(&(schema, cut)).unwrap())
            .is_err()
    );
}

#[test]
fn stub_composes_from_heptatonic_roles_without_a_menu() {
    const PROGRESSION: &str = concat!(
        r#"{"hold_bars":1,"key":0,"kind":"progression","reason":"Hear the cadence.","roles":["#,
        r#"{"alteration":"Natural","degree":5,"quality":"Dominant7"},"#,
        r#"{"alteration":"Natural","degree":1,"quality":"Major"}],"scale":"Major"}"#,
    );
    let model = source(b"model", PROGRESSION);
    let context = PracticeContext::default();
    let ask = Ask {
        menu: &[],
        context: &context,
        compose: true,
        cancelled: &|| false,
    };
    let sourced = model.suggest(&ask).unwrap();
    assert!(
        matches!(&sourced.suggestion.proposal, Proposal::Progression {roles, ..}
        if roles.iter().map(|r| r.degree).collect::<Vec<_>>() == [5, 1])
    );
    assert_eq!(
        model.verify(sourced.origin.replay().unwrap()).unwrap(),
        sourced.suggestion
    );
    assert!(source(b"model", PICK).suggest(&ask).is_err());
}

#[test]
fn disabling_replay_and_cancelling_have_independent_outcomes() {
    let mut src = source(b"model", PICK);
    src.configure(256, false);
    let menu = menu();
    let context = PracticeContext::default();
    let ask = Ask {
        menu: &menu,
        context: &context,
        compose: false,
        cancelled: &|| false,
    };
    assert!(matches!(
        src.suggest(&ask).unwrap().origin,
        Origin::Model { replay: None, .. }
    ));
    let polls = std::cell::Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        polls.get() >= 5
    };
    assert!(matches!(
        src.suggest(&Ask {
            cancelled: &cancel,
            ..ask
        }),
        Err(SourceError::Cancelled)
    ));
    src.configure(1, false);
    assert!(matches!(src.suggest(&ask), Err(SourceError::Failed(_))));
}

#[test]
fn accepted_model_record_reopens_and_verifies_without_exporting_its_private_prompt() {
    use woodshed_core::{
        sealed_backend::SealedBackend,
        storage::{PersistedSession, SessionStore, decode_session},
        suggestions::{accept, admit, context, menu},
    };
    let backend = muniment::MemoryBackend::default();
    let open = || SessionStore::new(SealedBackend::new(backend.clone(), [3; 32]));
    let stage = StageState::new();
    let mut session = PersistedSession::default();
    let menu = menu(&session, &stage, 1, Some(0), 7);
    let facts = context(
        &session.practice_history,
        &session.set,
        &stage,
        4,
        &[],
        Some(0),
    );
    let model = source(b"model", PICK);
    let sourced = model
        .suggest(&Ask {
            context: &facts,
            menu: &menu,
            compose: false,
            cancelled: &|| false,
        })
        .unwrap();
    let admitted = admit(&sourced.suggestion, &menu, &session, &stage.tuning()).unwrap();
    let store = open();
    let reference = store
        .try_write_suggestion_replay(sourced.origin.replay().unwrap())
        .unwrap();
    let id = accept(&mut session, &admitted, &sourced, &facts, Some(0)).unwrap();
    store
        .try_save(&session.into_local_checkpoint().unwrap())
        .unwrap();
    drop(store);
    let reopened = open();
    let session = decode_session(&reopened.try_load().unwrap().unwrap())
        .unwrap()
        .session;
    let record = session
        .suggestions
        .accepted
        .iter()
        .find(|record| record.id == id)
        .unwrap();
    assert_eq!(record.replay.as_ref(), Some(&reference));
    let bytes = reopened.try_read_suggestion_replay(&reference).unwrap();
    assert_eq!(model.verify(&bytes).unwrap(), record.suggestion);
    let exported = serde_json::to_string(&session.set).unwrap();
    assert!(!exported.contains(&reference.blake3));
    assert!(!exported.contains(SYSTEM));
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires WOODSHED_SUGGEST_MODEL_DIR and a discrete GPU"]
fn local_qwen3_practice_turn_replays() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("WOODSHED_SUGGEST_MODEL_DIR").expect("WOODSHED_SUGGEST_MODEL_DIR"),
    );
    let model = ModelSource::open(
        &dir,
        "Qwen/Qwen3-0.6B",
        Placement::ResidentQ8,
        crate::GpuClasses::DiscreteOrIntegrated,
    )
    .unwrap();
    let menu = menu();
    let context = PracticeContext::default();
    let sourced = model
        .suggest(&Ask {
            menu: &menu,
            context: &context,
            compose: false,
            cancelled: &|| false,
        })
        .unwrap();
    let Origin::Model {
        replay: Some(bytes),
        provider,
        tokens,
        session_id,
        ..
    } = sourced.origin
    else {
        panic!("missing model provenance");
    };
    assert_eq!(sourced.suggestion.proposal, Proposal::Pick { choice: 0 });
    assert_eq!(model.verify(&bytes).unwrap(), sourced.suggestion);
    println!(
        "provider={provider}, session={session_id}, tokens={tokens}, replay_blake3={}",
        blake3::hash(&bytes)
    );
}
