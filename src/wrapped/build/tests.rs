//! Whole years. The ones in tests/wrapped are made up, with what 0.4 made of
//! them.

use serde_json::{json, Value};

use super::*;
use crate::wrapped::preview::made_up;

/// Where two pages aren't the same. An empty list can be left out.
fn differences(a: &Value, b: &Value, place: &str, found: &mut Vec<String>) {
    let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let names: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            for name in names {
                differences(&a[name], &b[name], &format!("{place}.{name}"), found);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (a, b)) in x.iter().zip(y).enumerate() {
                differences(a, b, &format!("{place}[{i}]"), found);
            }
        }
        _ if a == b || empty(a) && empty(b) => {}
        _ if a.is_number() && a.as_f64() == b.as_f64() => {}
        _ => found.push(format!("{place}: {a} instead of {b}")),
    }
}

#[test]
fn same_as_always() {
    let mut names = ["anilist-2026", "no-anilist-2026", "almost-empty-2026", "rich-2027"]
        .map(String::from)
        .to_vec();
    names.extend(std::env::var("CMP").iter().flat_map(|n| n.split(' ').map(String::from)));
    let mut bad = 0;
    for name in names {
        let (inputs, want) = made_up(&name).expect(&name);
        let (doc, images) = build(&inputs);
        let credits = shows_for_credits(&inputs);
        let aired = shows_that_aired(&inputs, &credits);
        let game: Vec<_> = opening_shows(&inputs).iter().map(|s| s.id).collect();
        let got = json!({"doc": doc, "images": images, "credits": credits, "aired": aired, "game": game});
        let mut found = Vec::new();
        for (name, value) in got.as_object().unwrap() {
            differences(value, &want[name], &format!(" {name}"), &mut found);
        }
        bad += found.len();
        for f in found.iter().take(6) {
            println!("{name}{f}");
        }
    }
    assert_eq!(bad, 0);
}
