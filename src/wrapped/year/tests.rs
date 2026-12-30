//! Many made-up events (tests/wrapped/events.json), with what 0.4 counted.

use std::path::Path;
use std::{env, fs};

use super::*;
use crate::wrapped::dates::Dates;

#[derive(Deserialize)]
struct Counted {
    events: Vec<Event>,
    year: Year,
}

/// The words and numbers of a year. Adding up in another order can change the
/// last digits.
fn words(year: &Year) -> Vec<String> {
    let text = format!("{year:?}");
    let words = text.split([' ', '(', ')', ',', '[', ']']).filter(|w| !w.is_empty());
    let number = |w: &str| Some(format!("{:.6}", w.parse::<f64>().ok().filter(|n| n.is_finite())?));
    words.map(|w| number(w).unwrap_or(w.into())).collect()
}

#[test]
fn same_as_always() {
    let mut names = vec!["events".to_string()];
    names.extend(env::var("CMP_EVENTS").iter().flat_map(|n| n.split(' ').map(String::from)));
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/wrapped");
    let mut bad = 0;
    for name in names {
        let text = fs::read(folder.join(format!("{name}.json"))).unwrap();
        let counted: Counted = serde_json::from_slice(&text).unwrap();
        let (got, want) = (count(&counted.events, Dates::of(2026).window()), counted.year);
        let (got, want) = (words(&got), words(&want));
        if let Some(n) = got.iter().zip(&want).position(|(a, b)| a != b) {
            bad += 1;
            let around = n.saturating_sub(12)..;
            let part = |w: &[String]| w[around.clone()].iter().take(20).cloned().collect::<Vec<_>>().join(" ");
            println!("{name}: {}\n   not {}", part(&got), part(&want));
        }
    }
    assert_eq!(bad, 0);
}
