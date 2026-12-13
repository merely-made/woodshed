use super::*;
pub(super) fn tools(d: &Draft, compare: Vec<UiChild>, a: &Card, b: &Card) -> Vec<UiChild> {
    let mut rows: Vec<UiChild> = vec![];
    rows.push(caption(
        "Compare in selection order. With none selected, hear the draft or Direct if empty.",
    ));
    rows.push(row(compare));
    rows.push(row(vec![
        caption("Practice bounds in beats · 0 = whole Card"),
        adjust("Lead", d.lead.into(), 0, 128, |d, n| d.lead = n as u8),
        adjust("Landing", d.landing.into(), 0, 128, |d, n| {
            d.landing = n as u8
        }),
    ]));
    let mut options = vec![
        adjust("Tempo", d.tempo.into(), 1, 999, |d, n| d.tempo = n as u16),
        adjust("Passes", d.passes as i64, 1, 64, |d, n| {
            d.passes = n as usize
        }),
    ];
    if matches!(a.timing.hold, Hold::Manual) {
        options.push(adjust(
            "Manual A beats",
            d.manual[0].into(),
            1,
            128,
            |d, n| d.manual[0] = n as u8,
        ));
    }
    if matches!(b.timing.hold, Hold::Manual) {
        options.push(adjust(
            "Manual B beats",
            d.manual[1].into(),
            1,
            128,
            |d, n| d.manual[1] = n as u8,
        ));
    }
    rows.push(row(options));
    rows.push(row(vec![
        choice("Reset", !d.returning && d.rest == 0, |d| {
            d.rest = 0;
            d.returning = false
        }),
        adjust("Rest beats", d.rest.into(), 0, 128, |d, n| {
            d.rest = n as u8;
            d.returning = false
        }),
        change(
            if d.returning {
                "✓ Play return"
            } else {
                "Play return"
            },
            |d| d.returning = true,
        ),
        action("Practise pair", |u| u.run_change(true, false)),
    ]));
    rows
}
