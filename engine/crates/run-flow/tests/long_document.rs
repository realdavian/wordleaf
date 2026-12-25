//! A long document through the real tool. It is a test program of its own, so that no other test runs at
//! the same time and disturbs what it measures.
#![allow(clippy::unwrap_used)]

mod support;

use support::Tool;

#[test]
fn five_thousand_units_take_no_longer_each_as_they_go_and_are_not_held_in_memory() {
    // 5,000 paragraphs with results of 20 kB: 100 MB if they were all held at once.
    let tool = Tool::new(&[
        "--pages",
        "50",
        "--paragraphs",
        "100",
        "--result-bytes",
        "20000",
    ]);

    let run = tool.run_measuring_memory();

    assert_eq!(run.state(), Some("done"), "{}", run.end());
    let translated = run
        .said("saved")
        .iter()
        .filter(|u| u.starts_with("translate "))
        .count();
    assert_eq!(translated, 5000);
    let quarters: Vec<f64> = run.said("quarters")[0]
        .split(' ')
        .map(|quarter| quarter.parse().unwrap())
        .collect();
    let peak = run
        .peak_memory
        .expect("the system did not say how much memory was held");
    println!(
        "5,000 units: microseconds for 4 units in each quarter {quarters:?}, peak memory {} MB",
        peak / 1_000_000
    );
    // Work that grew with the units already done would take several times as long by the last quarter. The
    // room is for the wall clock, which other programs disturb.
    assert!(quarters[3] < quarters[0] * 3.0, "{quarters:?}");
    assert!(peak < 30_000_000, "{peak}");
}
