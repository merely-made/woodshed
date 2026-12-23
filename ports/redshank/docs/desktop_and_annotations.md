# Redshank Desktop Controls, Caching, and Annotations

## Listening and capturing notes

Open local audio via **Open local file** (`Ctrl+O`) or pass a local file path
or byte-range-capable HTTP(S) audio URL as the first CLI argument to
`redshank-desktop`. `REDSHANK_DATA_DIR` overrides the local storage directory
(which commits immutable numbered JSON generations via same-directory renames).

- **Transport and text notes:** outside the note editor, `Space` toggles
  playback, `Left`/`Right` skip by the configured interval, `N` starts a text
  note (supporting Pause, Continue, and Duck modes with reaction-time offset),
  and `Ctrl+Enter` saves. Changing tracks or closing waits for storage
  acknowledgment and preserves open drafts.
- **Voice notes:** hold the voice-note button while speaking or press `R` to
  start and `R` again to save mono PCM WAV blobs into content-addressed local
  storage using the default microphone. Auditioning a voice note pauses the
  episode on the shared Firewheel output and resumes afterward; clicking the
  timestamp seeks the episode to the note's anchor.
- **Transcripts and realignment:** in **Listen**, adjust speed and volume or
  follow a downloaded WebVTT transcript (overlapping notes appear inline when
  representation receipts match). If an episode's audio changes upstream,
  download the episode and use **Realign** in **Notes** to match a saved audio
  fingerprint and attach an updated position alongside the original span.

## Feeds and offline cache

Paste an HTTP(S) RSS or Atom URL into **Podcast subscriptions** and select
**Subscribe** (4 MiB feed limit, fetched off the UI thread; refresh is manual).
Remote items offer **Download for offline listening**, flushing and hashing the
full file into a content-addressed cache (default 2 GiB cap in Settings,
explicit refusal on exhaustion without automatic eviction) before switching
playback to the local object. **Remove offline download** restores the remote
enclosure URL before unlinking unreferenced blobs.

## Headed receipt and scenario drivers

- **Restart and offline cache checks:** with a fresh `REDSHANK_DATA_DIR`, run
  `REDSHANK_HEADED_RECEIPT=seed` with a local file argument, then
  `REDSHANK_HEADED_RECEIPT=verify` without arguments (or `cache-seed` with an
  HTTP URL, stop the server, then `cache-verify`).
- **Surface scenarios:** set `REDSHANK_SCENARIO`, `REDSHANK_CAPTURE_DIR`,
  `REDSHANK_WIDTH`, and `REDSHANK_HEIGHT` (see [`../scenarios/README.md`](../scenarios/README.md)).

## Annotation ontology

Desktop Notes exports use the bundled Web Annotation and Music Ontology packs
by default. Set `REDSHANK_ONTOLOGY_DIR` to a directory holding a customized
`lens.toml` (copied from [`../model/ontology/lens.toml`](../model/ontology/lens.toml))
and local vocabulary packs; an empty `[lens]` exports plain Web Annotation
records.
