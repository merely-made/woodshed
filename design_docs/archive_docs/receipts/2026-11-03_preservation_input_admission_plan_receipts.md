# Preservation and admission receipts

Plan: [Preservation and admission](../../2026-11-03_preservation_input_admission_plan.md).

## 2026-11-04: custody client receiving qualification

The unchanged native Woodshed baseline check passed before editing. Final
locked/offline all-target checks pass for Woodshed, Hocket and the repaired
recipe fixture. The repository's full all-target Clippy gate and Hocket's
native all-target Clippy gate pass with existing warnings; the full-tree
line-ceiling and diff whitespace checks pass.

- App declaration tests: six pass against the real Ostiary authority checks;
  with empty declarations, the earlier negative run failed all six as expected.
- Native Woodshed: 19 storage tests pass and 49 tests selected by `persona`
  pass. These selections overlap. Each leaves one explicit custody receipt
  test ignored. Two earlier 600-second compile/link attempts expired before
  tests; a third bounded run passed with the warmed cache.
- Hocket's actual identity module, included in an isolated consumer: ten tests
  pass. Two parent tests explicitly execute its otherwise ignored receipt test
  in child processes, for absent and synthetic locked residents. They check
  nonzero child execution, public roster access, declarations on all three
  connections, pending identity and unchanged bytes. This is not live-custodian
  qualification.
- Recipe fixture: eight tests pass, covering current owner-generated disclosure,
  relationship validation, isolated filesystem round-trip, existing-destination
  refusal and path resolution. Separate CLI seed and reopen processes also pass,
  retaining edits, selection, musical evidence and the source Set. Native
  storage tests run in the real application;
  the fixture deliberately skips its included `host_storage` test copies.
- Both production declarations compile for `wasm32-unknown-unknown` with only
  portable Ostiary enabled. This does not qualify a browser custody client.
- Native normal/build dependency traversal rooted at Ostiary/Castellan-client
  has 124 package names in Woodshed and 126 in Hocket (124 in the recipe).
  These cones exclude Djinn, Graphshell, Chirograph/scenes, Hest, Pandect/kernel
  and Castellan. The GUI applications retain their own rendering dependencies.

All heavy gates use one Cargo job and test thread, a machine-wide lock,
3 GiB memory, zero swap, 150% CPU, 256 tasks and a 600-second timeout. Failed
and superseded logs remain with the final receipts. The lock-edge audit also
restored an incidental tempfile/getrandom rewrite in Hocket and the recipe;
no unrelated dependency selection is accepted. Headed, physical audio,
Windows and live-user custody behavior remain unqualified by this cut.

## 2027-01-01 Independent filesystem check

T-PC, Rust 1.101.0, local paired dependencies on Woodshed 1986e1ad
with the family floor changes. The refreshed independent build exposed
eight errors in the host imports. After sharing the filesystem alone,
the owner disclosure and reopen checks failed on fresh card identifiers
(four passes, two failures). With the three fixture identities restored,
all six tests passed. Separate seed and reopen processes restored the
saved reading, source Set, edits and selection. The native application
storage filter passed 34, ignored two: the embedded child runs through
the parent; the isolated absent or locked keeper was not exercised.
The Retinue/Woodshed check resolved and built all 18 roots including
the independent proof. See local ox06/integration ws42a, ws42b and
ws42host logs on T-PC. These results cover the local source pair,
not a fresh resolution from the published suppliers.

## 2027-01-02 Published dependencies

T-PC, Rust 1.101.0, Woodshed 150bdea7 with the family changes.
fwood126b checked nine roots. fwood127a refreshed the six affected
by Graphshell 91eaea9f. gw126b removed an absent record and gw127a
expected a device-only store to lack media. gw127b confirmed the
initial session was empty. gw128c selected the practice by its active
record, removed that record and verified both invalidity and resident
refusal. The storage suite passed 35 with two ignored. The parent ran
the child. The separate isolated keeper check remains untested.
The music and listening release components had distinct hashes.
hhost128c passed 24 including refusal when only a graph is offered.

recipe127a passed six tests and the separate seed and reopen commands.
twood127a passed 754 core and view, 351 Redshank and 108 Hocket tests.
Eight Redshank and three Hocket cases were ignored. ALSA reported a
qualified port name. ring127b passed all 194 after selecting the unique
virtual output by its reported name and checking all six MIDI messages.
This covers a virtual receiver. Physical instruments remain untested.
