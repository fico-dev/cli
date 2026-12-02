//! The tables on stderr, which comfy-table draws: a command's own table,
//! and the tables of a run comparison.

use std::collections::BTreeMap;

use clap::builder::styling::{AnsiColor, Style};
use comfy_table::{Attribute, Cell, Color, Table};
use fico_sdk::decision::{ComparisonValues, RunComparison};
use serde_json::Value;

use super::print;
use super::style::{colors, styled};

/// The rule before each table of a run comparison.
const RULE: Style = AnsiColor::Magenta.on_default();
/// The title of each table of a run comparison.
const TITLE: Style = AnsiColor::Magenta.on_default().bold();

/// A table's header cell: bold cyan, as the help's commands.
pub(crate) fn header(text: &str) -> Cell {
    Cell::new(text)
        .fg(Color::Cyan)
        .add_attribute(Attribute::Bold)
}

/// Prints `table` on stderr, unless `quiet`. comfy-table draws it,
/// and colors it when stderr gets colors, the same rule as every message.
pub(crate) fn table(quiet: bool, table: Table) {
    if quiet {
        return;
    }
    for line in table_lines(table) {
        print(&line);
    }
}

/// Prints the tables of a run comparison on stderr, unless `quiet`:
/// Information, Metadata, then Metrics and Options when the runs have any,
/// each after a rule and under its title. Each run has a column, in the
/// order of `run_ids`. The rows whose values differ are italic yellow,
/// except in Information.
pub(crate) fn comparison_tables(quiet: bool, comparison: &RunComparison) {
    if quiet {
        return;
    }
    let sections = [
        ("Information", "Field", Some(&comparison.information), false),
        ("Metadata", "Field", Some(&comparison.metadata), true),
        ("Metrics", "Metric", comparison.metrics.as_ref(), true),
        ("Options", "Option", comparison.options.as_ref(), true),
    ];
    for (title, first_column, fields, highlight) in sections {
        // Metrics and Options are left out when the runs have none.
        let Some(fields) = fields.filter(|fields| first_column == "Field" || !fields.is_empty())
        else {
            continue;
        };
        let table = comparison_table(first_column, &comparison.run_ids, fields, highlight);
        let lines = table_lines(table);
        // The table's top border has no styles, so its width is its length.
        let width = lines.first().map_or(0, |line| line.chars().count());
        print(&styled(RULE, &"─".repeat(width)));
        print(&styled(TITLE, title));
        for line in lines {
            print(&line);
        }
    }
}

/// The table of one section of a run comparison: `first_column` and a
/// column per run, a row per field, with the rows that differ italic yellow
/// when `highlight`.
fn comparison_table(
    first_column: &str,
    run_ids: &[String],
    fields: &BTreeMap<String, ComparisonValues>,
    highlight: bool,
) -> Table {
    let mut table = Table::new();
    let header = std::iter::once(first_column).chain(run_ids.iter().map(String::as_str));
    table.set_header(header.map(self::header));
    for (field, compared) in fields {
        let values = run_ids.iter().map(|run_id| {
            compared
                .values
                .get(run_id)
                .map(cell_text)
                .unwrap_or_default()
        });
        let cells = std::iter::once(field.clone()).chain(values).map(Cell::new);
        match highlight && compared.has_differences {
            true => table
                .add_row(cells.map(|cell| cell.fg(Color::Yellow).add_attribute(Attribute::Italic))),
            false => table.add_row(cells),
        };
    }
    table
}

/// A compared value as a cell's text: a string as it is, anything else as
/// compact JSON.
fn cell_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// The lines of `table`, drawn with the `UTF8_FULL_CONDENSED` box with
/// rounded corners, as Rich's panels, and colored when stderr gets colors.
fn table_lines(mut table: Table) -> Vec<String> {
    table.load_style(comfy_table::presets::UTF8_FULL_CONDENSED.with_rounded_corners());
    match colors() {
        true => table.force_no_tty().enforce_styling(),
        false => table.force_no_tty(),
    };
    table.lines().collect()
}
