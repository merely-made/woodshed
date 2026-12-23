# Comparing Music and Writing a Change

On **Practice**, choose a scale, chord, or arpeggio. The neck keeps the catalog
selection when you select a Card so you can compare it with the Card or point
to a suggestion. A square outline marks a Card contact and a round outline
marks a candidate. Select a suggestion to hold the comparison, then use
**Hear** or **Add candidate**. Candidates carry their own root (for example, C
major pentatonic over A minor pentatonic), and search accepts a root followed
by a space (`Bb Minor 7`).

- **Alignment (`Align: note` vs degree):** `note` places matching pitch classes
  in the same columns; switching to `degree` aligns harmonic functions relative
  to each item's root. Click any cell to highlight that note on the neck.
- **Position width (`Width`):** constrains the fret span of offered positions
  for playable scale traversals (**Whole neck** clears the constraint). Adding
  a position saves its contacts on the Card; browsing other positions afterward
  leaves the saved voicing intact.
- **Transition workbench (`1 -> 2 · Direct`):** select the transition marker
  between two adjacent Cards in the Set rail and choose **Inspect**. The mini
  neck displays outgoing (`A`), incoming (`B`), and shared contacts, while the
  tab grid runs from string 1 at the top (`x` unused, `.` empty/unknown, `...`
  multiple contacts). Choose **Write** or click a tab cell: **Fit** replaces
  cells at the tail of Card A and head of Card B, while **Insert** adds cells
  between them (at two cells per beat, four cells equal two beats).
- **Authoring voices:** name the version, pick the target string or `+ Voice`
  event/tone lane, and select what to preserve (fret contact, MIDI pitch,
  **Degree A**, **Degree B**, or **Key**). Pick attack and duration, then enter
  a fret in the tab row, use **Write on neck**, or enter a value (**Rest**
  reserves silence; **Erase** deletes an event; whole replacement displaces all
  voices across the window).
- **Preview and save:** **Hear draft** auditions the edit; **New version**
  mints a separate variation. Choose **Save** to keep it, **Save & use** to
  activate it in the Set, or **Use Direct** to bypass saved transition music.
  Moving another Card between the pair parks the transition until adjacency is
  restored or the passage is explicitly moved and saved.
- **Practise pair:** select versions to compare in order alongside pass count,
  tempo, lead/landing length (`0` plays the full Card), silent rest beats, and
  independent **Manual A beats** / **Manual B beats** (**Reverse** authors the
  return direction). In normal Rehearsal, **Next** cues the Manual tail and
  **Skip** jumps straight to the next Card. Practice counts reflect playback
  passes rather than grading your playing.

Transition edits never alter recorded audio in Looper takes or rewrite score
placements; if an inserted span disagrees with a captured loop's length, the
recorded clock and audio stay unchanged.
