use super::*;

#[test]
fn a_longer_pattern_shows_one_bar_at_a_time_and_offers_counts_it_fits() {
    let mut host = patterns_host();
    let step = |id: &str| Selector::class("t-btn").with_attr("data-action", id);
    let named = |name: &str| Selector::class("t-btn").with_attr("aria-label", name);
    assert!(host.click_on(&named("Repeat the pattern to 12 bars")));
    let PatternRequest::Pack(audio_pack_views::PackAction::Edit { revision, edit }) =
        host.state().view.pattern_requests[0].clone()
    else {
        panic!("an edit");
    };
    host.update(|h| {
        let kit = h.view.patterns.kit.take().unwrap();
        h.view.patterns.kit = Some(kit.edit(&revision, edit).unwrap());
        h.snapshot.patterns.pattern_bars = 12;
        h.snapshot.patterns.bars = Some(13);
    });
    assert_eq!(count(&host, &step("pack-step-0-15")), 1);
    assert_eq!(count(&host, &step("pack-step-0-16")), 0);
    assert!(host.click_on(&named("Show bar 12")));
    assert_eq!(host.state().view.pattern_bar, 11);
    assert_eq!(count(&host, &step("pack-step-0-15")), 0);
    assert!(host.click_on(&named("Kick bar 12 step 1 ◆")));
    assert!(matches!(
        host.state().view.pattern_requests.last(),
        Some(PatternRequest::Pack(audio_pack_views::PackAction::Edit {
            edit: audio_packs::PackEdit::CycleStep {
                track: 0,
                step: 176
            },
            ..
        }))
    ));
    let offered = |host: &H, bars: u8| {
        let name = format!("Repeat {bars} bars");
        count(
            host,
            &Selector::class("rd-btn").with_attr("aria-label", name.as_str()),
        )
    };
    assert_eq!(
        [2, 4, 8, 12, 16].map(|bars| offered(&host, bars)),
        [0, 0, 0, 1, 0]
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("then 12 bars the guitar repeats")
        ),
        1
    );
}
