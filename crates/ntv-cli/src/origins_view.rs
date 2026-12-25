//! `ntv read FILE --saves`: each line with the save it came from.
use crate::output::{Output, escaped, shown_line};
use ntv_core::Context;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

/// Room for a save's description beside the text.
const WIDTH: usize = 28;

fn short(intent: &str) -> String {
    let text = escaped(intent);
    if text.chars().count() <= WIDTH {
        return format!("{text:<WIDTH$}");
    }
    text.chars().take(WIDTH - 1).chain(['…']).collect()
}

pub fn run(c: &Context, path: &Path, at: Option<&str>) -> ntv_core::Result<Output> {
    let found = c.line_origins(path, at)?;
    let mut names = BTreeMap::new();
    for s in &found.saves {
        let time = crate::status_view::local_time(&s.time)?;
        let day = time.split(' ').next().unwrap_or_default().to_owned();
        names.insert(s.number, format!("{day}  {}", short(&s.intent)));
    }
    let number = |n: Option<u64>| n.map_or("archived".into(), |n| format!("#{n}"));
    let numbers = found.lines.iter().map(|l| number(l.save).len());
    let width = numbers.max().unwrap_or(0);
    let count = found.lines.len().to_string().len();
    let blank = " ".repeat("2026-01-01  ".len() + WIDTH);
    let lines = found.lines.iter().enumerate().map(|(i, l)| {
        let name = l.save.and_then(|n| names.get(&n)).unwrap_or(&blank);
        format!(
            "{:<width$}  {name}  {:>count$}  {}",
            number(l.save),
            i + 1,
            shown_line(&l.text)
        )
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    Ok(Output::done(
        json!({"lines":found.lines,"saves":found.saves}),
        text,
    ))
}
