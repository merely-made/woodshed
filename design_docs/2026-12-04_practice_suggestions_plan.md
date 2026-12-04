# Typed practice suggestions

**Date:** 2026-12-04
**Status:** ready for implementation; no open decisions.
**Parent:** Woodshed audit, December 2026 (Distillery and ESP integration, second slice after stems).
**Implementer:** handed to Codex. Claude reviews the result against this plan.

## Goal

Woodshed offers the player a next thing to practice as a typed value: a card picked from a ranked menu, or a chord progression composed from scale-degree roles. Every suggestion passes the same checks as hand-staged material before the player sees an Accept button. Accepting stages ordinary Cards. A record says where each accepted suggestion came from.

Two sources produce suggestions behind one trait:

- **Rules**: a deterministic ranker over practice history and the catalog graph. Always available.
- **Model**: Distillery's `decision` capability, behind an optional feature. It picks from the same menu or composes a progression, under a JSON Schema built from `woodshedding` types.

## What the code says today

These facts shaped the design. Each was read from source on 2026-12-04.

1. `distillery::decision` is one synchronous call over an esp provider (`distillery/crates/distillery/src/decision.rs`). It is not a mesh job and has no lane. The caller owns the thread. Generation is greedy (temperature 0), so the same context and schema always give the same decision.
2. The schema subset is narrow (`distillery/crates/esp/src/infer/schema.rs`): objects need `additionalProperties: false` and every property required; strings need `maxLength`; integers need `minimum` and `maximum`; arrays need `maxItems`; a choice has at most 64 alternatives; compiled depth is at most 24. A variable-length array costs about two levels of depth per optional item. `schemars` output would not compile. The schema is built by hand from the types' `ALL` constants and the catalogs.
3. `discrete_gpu_inference_device` refuses any adapter that is not a discrete GPU (`distillery/crates/distillery/src/inference/gpu.rs`). The real-model receipts are from the RTX 4060 laptop. On the Mac the model source cannot load in process.
4. `music-domain` checks identity and ownership of a whole snapshot (`validate_checkpoint`, `validate_candidate`). It does not check that a chord name exists or that a degree fits its scale. Musical validity is `woodshedding`'s (`progression::apply_roles_in_key`, catalog lookups). Admission needs both.
5. `Material::Riff { name }` carries no exercise parameters. Staged riff cards generate with `ExerciseParams::default()` (`crates/woodshed-core/src/stage_cards.rs`). An "exercise variation" suggestion has nowhere to live on a Card, so it is out of this plan (see "Not here").
6. `Recipe` stamps where a Card came from. `woodshed-graph` already has a provenance vocabulary for generated claims (`GeneratedMethod`, `GeneratedEvidenceRef`). Suggestion records follow the same split: method plus evidence.
7. Athanor already shows the pattern for an optional model: trait in the consumer with no esp dependency, a scripted driver for tests, the `ModelDecider` glue behind a feature (`distillery/crates/athanor/src/decision.rs`, `decision_model.rs`).

## Decisions

- **S1. Rules first, model optional (Mark, 2026-12-04):** chosen over model only and over rules only for now.
- **S2. Inside Woodshed, on a worker thread (Mark, 2026-12-04):** chosen over another device through a new Distillery decision endpoint, and over the stack agent driving suggestion actions on a Woodshed Graphshell route. The model sits behind the source trait, so either alternative can replace it later.

Made here, cheap to reverse, stated so the reviewer can object:

- **S3. The model picks from a menu and composes progressions. It does not name catalog material freely.** The menu is ranked by rules, so every pick is already admitted.
- **S4. Replay records are a setting, default on, accepted suggestions only.** A record holds the rendered prompt, which includes a practice summary. It stays in the persona-sealed store and never rides an exported Set.
- **S5. Progressions are 2 to 8 roles in this slice.** Sixteen roles exceeds the grammar depth bound as a variable-length array.

## Rules to keep

- No model code on the audio thread, and none in `woodshed-audio`, `audio-runtime` or `woodshedding`.
- `woodshedding` stays pure. The schema builder needs `serde_json`, so it sits behind a feature, as `blocks` does.
- Only one crate names `distillery`. It is optional and off by default. A default build resolves no Burn, esp or mesh crate.
- A suggestion never changes the Set until the player accepts it. A refused suggestion is shown with its reason. Nothing is repaired silently.
- Reason text from a model is shown as the model's words, with the source badge beside it. It is never treated as a fact about the material.
- The theory model supports any string count and tuning. Nothing here assumes six strings.

## Types: `crates/woodshedding/src/suggestion.rs` (new, pure)

```rust
/// What a source proposes. Wire form is the JSON the schema admits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    /// Choose entry `choice` of the offered menu.
    Pick { choice: u8 },
    /// Compose a progression from scale-degree roles.
    Progression {
        key: PitchClass,          // wire: integer 0..=11
        scale: String,            // a heptatonic scale catalog name
        roles: Vec<ChordRole>,    // MIN_ROLES..=MAX_ROLES
        hold_bars: u8,            // 1..=8
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    pub proposal: Proposal,
    /// Why. At most REASON_MAX_BYTES bytes.
    pub reason: String,
}

pub const MIN_ROLES: usize = 2;
pub const MAX_ROLES: usize = 8;
pub const REASON_MAX_BYTES: usize = 160;
pub const MAX_MENU: usize = 24;

identity!(SuggestionId); // in identity.rs, beside CardId
```

`Proposal` and `Suggestion` are flattened on the wire into one object per kind so every property is required and sorted. Write explicit wire structs (`PickWire { choice, kind, reason }`, `ProgressionWire { hold_bars, key, kind, reason, roles, scale }`) with `From`/`TryFrom` to the domain types if serde's tagged enum does not produce exactly that shape.

Add to `rehearsal::Recipe`:

```rust
/// Staged from an accepted suggestion. `source` is a display label
/// ("Rules" or the model id) so the tray reads without the record.
Suggestion { id: SuggestionId, source: String },
```

Schema builder, behind a new feature `suggestion-schema = ["dep:serde_json"]`:

```rust
/// The JSON Schema for one ask: `anyOf` of the pick object (present when
/// `menu_len > 0`) and the progression object (present when `compose`).
pub fn schema(menu_len: usize, compose: bool) -> serde_json::Value;
```

Build it from `RoleQuality::ALL`, `DegreeAlteration::ALL`, the heptatonic names in `scale::catalog()`, and the constants above. `choice` is `integer` with `minimum 0`, `maximum menu_len - 1`. `roles` is an array with `minItems MIN_ROLES`, `maxItems MAX_ROLES`. `reason` is a string with `maxLength REASON_MAX_BYTES`. Enum string values must equal what serde writes for each Rust variant.

Tests in `crates/woodshedding/src/suggestion/tests.rs`:

- Every `RoleQuality` and `DegreeAlteration` variant serializes to a string present in the schema's enum, and the reverse.
- A hand-written document for each kind deserializes; one with an extra key, a degree of 0 or 8, or nine roles is refused by serde or by `Suggestion::check_bounds()`.
- `schema(0, false)` returns an error value or panics by contract; pick one and test it.

## Admission: `crates/woodshed-core/src/suggestions/` (new module)

```rust
pub struct Candidate { pub card: Card, pub why: RuleReason, pub catalog_id: String }

pub enum RuleReason {
    Stale { days: u32 },                       // practiced before, not lately
    RelatedTo { id: String, kind: RelationKind },
    NotYetPracticed,
    CatalogProgression { name: String },       // not in the Set, current key
}

pub struct Admitted { pub cards: Vec<Card>, pub label: String }

pub enum Refusal {
    Bounds(String), UnknownChoice(u8), UnknownScale(String),
    Progression(ProgressionError), Snapshot(String),
}

pub fn admit(
    suggestion: &Suggestion,
    menu: &[Candidate],
    session: &PersistedSession,   // or the narrowest borrow that builds a WoodshedCandidate
    tuning: &Tuning,
) -> Result<Admitted, Refusal>;
```

Steps inside `admit`, in order:

1. `check_bounds` (role count, reason length, hold range).
2. `Pick`: the menu entry's card. `Progression`: look up the scale by name, require seven degrees, run `apply_roles_in_key`, then stamp one `Material::Chord` Card per role the way `card_from_lens` does for `Lens::Progressions`, with `Timing.hold = Hold::Bars(hold_bars)`.
3. Clone the active Set, push the cards, and run `music_domain::validate_checkpoint` on a `WoodshedCandidate` whose `active` is the trial Set. Map an error to `Refusal::Snapshot`.

`admit` is pure. It returns cards with `CardId::UNASSIGNED`; ids are minted on accept by `Set::push`.

## Sources

```rust
// crates/woodshed-core/src/suggestions/source.rs
pub struct Ask<'a> {
    pub context: &'a PracticeContext,   // bounded, see below
    pub menu: &'a [Candidate],
    pub compose: bool,
    pub cancelled: &'a dyn Fn() -> bool,
}
pub struct Sourced { pub suggestion: Suggestion, pub origin: Origin }
pub enum Origin {
    Rules { version: &'static str },
    Model { provider: String, session_id: String, template_hash: String,
            schema_blake3: String, context_blake3: String, tokens: u64,
            replay: Option<Vec<u8>> },   // serialized schema + checkpoint
}
pub enum SourceError { Unavailable(String), Failed(String), Cancelled }
pub trait SuggestionSource: Send {
    fn suggest(&self, ask: &Ask<'_>) -> Result<Sourced, SourceError>;
}
```

`PracticeContext` is built by `suggestions::context(history, set, stage, limits)`: the focused card, the Set's card labels, and up to `context_subjects` history rows (catalog id, name, engagement count, practiced minutes, days since last seen), plus the labels of suggestions declined this session. It has a `render() -> String` with one line per fact and a fixed order, so equal input gives equal text.

**Menu and rules source** (`suggestions/rules.rs`). `menu(history, set, stage, limit) -> Vec<Candidate>` gathers: neighbors of the focused card from `woodshed_graph::related_neighbors` that are not in the Set; subjects with `engagement_count > 0` ordered by oldest `last_seen_ms`; catalog progressions in the current key not already stamped in the Set. Rank by a fixed order of reason, then staleness, then catalog id. Undated history (`has_times() == false`) produces no `Stale` entries. `RulesSource` returns `Pick { choice: n }` for the next unshown entry, with a reason sentence written from `RuleReason`.

**Model source** (`crates/woodshed-suggest-model/`, new crate, the only one that names Distillery):

```toml
[dependencies]
woodshed-core.workspace = true
woodshedding = { workspace = true, features = ["suggestion-schema"] }
distillery = { git = "https://github.com/merely-made/distillery.git", branch = "main", default-features = false, features = ["decision"] }
blake3.workspace = true
serde_json.workspace = true

[features]
gpu = ["distillery/inference-gpu"]
```

- `ModelSource::new(decider: distillery::decision::ModelDecider)` implements `SuggestionSource`: build `schema(menu.len(), compose)`, append the numbered menu to `context.render()`, call `decider.decide_until(text, &schema, max_tokens, cancelled)`, deserialize `decision.value` into `Suggestion`, fill `Origin::Model` from `decision.provider`, `decision.checkpoint.session`, `decision.tokens`, and BLAKE3 of the canonical schema and context bytes. `replay` is `serde_json::to_vec(&(schema, &decision.checkpoint))` when the setting is on.
- `ModelSource::verify(&self, replay: &[u8]) -> Result<Suggestion, String>` calls `ModelDecider::replay(&schema, &checkpoint)`.
- With `gpu`: `open(dir, model_id, placement) -> Result<ModelSource, String>` reads `tokenizer_config.json`, builds `chat_prompt` with the system and ask strings below, and calls `distillery::decision_checkpoint::load_checkpoint`. A machine with no discrete GPU gets `Unavailable` with Distillery's own message.
- System string: "You help a guitarist choose what to practice next. Choose one of the offered operations." Ask string: "Choose one operation and give a one-sentence reason." Keep both as constants; they are part of the session identity through the template hash.

Tests use a stub `InferenceProvider` that emits a fixed document, as Distillery's `Typist` does. They need no weights and no GPU. One ignored test runs a real turn when `WOODSHED_SUGGEST_MODEL_DIR` is set.

Add the schema-compiles test here, since esp owns the bounds: `esp::infer::schema::grammar_from_schema(&schema(MAX_MENU, true))` succeeds, and so does `schema(1, false)`.

## Records: `crates/woodshed-core/src/suggestions/ledger.rs`

```rust
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionLedger { pub accepted: Vec<SuggestionRecord> }

pub struct SuggestionRecord {
    pub id: SuggestionId,
    pub suggestion: Suggestion,
    pub origin: RecordedOrigin,     // Origin without the replay bytes
    pub evidence: Vec<String>,      // catalog ids the context named
    pub card_ids: Vec<CardId>,
    pub accepted_at_ms: Option<u64>,
    pub replay: Option<ReplayRef>,  // { blake3, bytes }
}
```

Add `suggestions: SuggestionLedger` to `PersistedSession` with `#[serde(default, skip_serializing_if = ...)]`. Replay bytes are stored as a companion blob keyed by BLAKE3, through the same sealed backend the loop-capture PCM uses. A missing blob leaves the record readable and reports "replay record missing" on verify. The Woodshed mere migration (`2026-11-05_woodshed_mere_plan.md`) moves this field with the rest of the session.

`accept(session, admitted, sourced, now_ms) -> SuggestionId` pushes the cards with `from: Some(Recipe::Suggestion { id, source })`, appends the record, and records a `Staged` engagement per card through the existing history path. Declined suggestions are kept in memory for the session only and feed `PracticeContext`.

## Settings: `crates/woodshed-core/src/settings.rs`

Add `SuggestionSettings`, flattened into `AppSettings`, all with serde defaults:

| Field | Default | Meaning |
|---|---|---|
| `suggestions_enabled` | `true` | Show the Suggest control. |
| `suggestion_source` | `Rules` | `Rules` or `Model`. `Model` falls back to `Rules` with a visible notice when unavailable. |
| `suggestion_menu_size` | `12` | 1..=`MAX_MENU`. |
| `suggestion_compose` | `true` | Offer the progression operation to the model. |
| `suggestion_context_subjects` | `16` | History rows in the context. |
| `suggestion_model_dir` | `None` | Folder holding `config.json`, `tokenizer.json`, `tokenizer_config.json` and weights. Woodshed downloads nothing. |
| `suggestion_model_placement` | `ResidentQ8` | Maps to Distillery's `Placement`. |
| `suggestion_max_tokens` | `256` | Cap for one decision. |
| `suggestion_keep_replay` | `true` | Store replay records for accepted model suggestions. |

Add a "Suggestions" settings page entry beside the existing pages in `woodshed-views/src/stage/settings/`.

## Host and view

- `crates/woodshed-genet/src/suggest.rs` (new): a one-job worker in the shape of `pack_io.rs` (`std::thread::Builder` named `woodshed-suggest`, an `mpsc` result channel, the host wake callback, `poll` on the event loop). A second ask sets the cancel flag of the first. The job builds the menu and context on the event loop, moves owned copies to the worker, and the worker calls the source and then `admit`. With feature `model-suggestions = ["dep:woodshed-suggest-model", "woodshed-suggest-model/gpu"]` the worker opens the model on first use and keeps it until the setting changes or the app closes. Without the feature, `Model` reports unavailable.
- `crates/woodshed-views/src/stage/set_tray.rs`: a "Suggest" button in the tray header and one suggestion row at a time under it: label, reason, source badge, Accept, Decline, Next. A refused suggestion shows "Refused: <reason>" with Next only. `source_label` gains the `Recipe::Suggestion` arm ("suggested by <source>"). Same arm in `stage/rehearsal.rs`. Every control gets an accessible name.
- Focusing a suggestion row previews its first card through the existing card preview path. It does not move the Set cursor.

## Steps and done-conditions

Each step is one commit to `main`. Run the listed commands; a step is done when they pass and the stated behavior holds.

1. **Types and schema.** `suggestion.rs`, `SuggestionId`, `Recipe::Suggestion`, feature `suggestion-schema`. Done when `cargo test -p woodshedding --features suggestion-schema` passes, `cargo test -p woodshedding` passes without the feature, and an old session JSON still deserializes (existing round-trip tests).
2. **Menu, rules source, admission, ledger.** Done when `cargo test -p woodshed-core suggestions` passes with tests for: a deterministic menu from a fixed history; no `Stale` entries from undated history; `admit` accepting a pick and a ii-V-I progression; `admit` refusing an out-of-range choice, an unknown scale, a degree outside the scale, and a nine-role progression; `accept` stamping `Recipe::Suggestion` and writing one record; a session round trip keeping the ledger.
3. **Settings, worker, view with the rules source.** Done when `cargo test -p woodshed-views -p woodshed-genet` passes, the default build's `cargo tree -p woodshed-genet` shows no `distillery`, `esp` or `burn` crate, and a scenario under `scenarios/` drives Suggest, Accept and Decline and checks the Set and ledger.
4. **Model source.** New crate, the stub-provider tests, the schema-compiles test, the worker's model arm, replay storage and verify. Done when `cargo test -p woodshed-suggest-model` passes with no GPU; `cargo check -p woodshed-genet --features model-suggestions` passes; with the feature on and no discrete GPU the UI shows the fallback notice and rules still answer. A real-model receipt on the RTX machine (`WOODSHED_SUGGEST_MODEL_DIR` set, Qwen3 as in Distillery's decision-driver plan) is recorded under `validation/` when observed. Do not claim it before then.
5. **Docs.** Update this plan's `DOC_README.md` entry, add `woodshed-suggest-model` to the CLAUDE.md workspace layout, and set this plan's status.

## Not here

- **Exercise variations.** Needs `Material::Riff` to carry its parameters first (starting fret, direction, repeats). That is a Card format change with its own plan. Once it lands, add a third `Proposal` kind.
- **Sampling several different model suggestions for one context.** `decide` is greedy. "Next" changes the context by adding the declined label, which changes the answer deterministically.
- **Sharing one wgpu device with the renderer.** Distillery opens its own device for the decoder. The model competes with the UI for the GPU while a decision runs.
- **Model download, model browsing, mesh placement, or a Distillery decision endpoint.** The alternatives S2 passed over would add these.
- **Stems and docked-surface audio.** Planned in a separate thread. If that work adds a workspace dependency on the Distillery repository first, reuse its declaration instead of adding a second one.
