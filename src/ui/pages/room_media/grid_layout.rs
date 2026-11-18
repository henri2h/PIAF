//! Positions of the grid's rows and the dates in them (pure).

use super::media_grid::{GridRow, row_height};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Top of each row, in pixels from the start of the grid.
fn tops(rows: &[GridRow], cell: f32) -> Vec<f32> {
    let mut y = 0.;
    rows.iter()
        .map(|r| {
            let top = y;
            y += row_height(r, cell);
            top
        })
        .collect()
}

pub(super) fn total_height(rows: &[GridRow], cell: f32) -> f32 {
    rows.iter().map(|r| row_height(r, cell)).sum()
}

/// Index of the row drawn at `y`.
fn row_at(tops: &[f32], y: f32) -> usize {
    tops.partition_point(|&t| t <= y).saturating_sub(1)
}

fn row_date(row: &GridRow) -> Option<&str> {
    match row {
        GridRow::DateHeader(d) => Some(d),
        GridRow::Images(cells) => cells.first().map(|e| e.date_key.as_str()),
    }
}

/// Date of the row at `y`.
pub(super) fn date_at(rows: &[GridRow], cell: f32, y: f32) -> Option<String> {
    let tops = tops(rows, cell);
    row_date(rows.get(row_at(&tops, y))?).map(str::to_string)
}

/// Key of the first image at or below `y`: what stays in view when the
/// column count changes.
pub(super) fn anchor_key(rows: &[GridRow], cell: f32, y: f32) -> Option<String> {
    let tops = tops(rows, cell);
    rows.iter().skip(row_at(&tops, y)).find_map(|r| match r {
        GridRow::Images(cells) => cells.first().map(|e| e.key.clone()),
        GridRow::DateHeader(_) => None,
    })
}

/// Top of the row holding image `key`, or of its day's header when it is
/// that day's first row.
pub(super) fn offset_of_key(rows: &[GridRow], cell: f32, key: &str) -> Option<f32> {
    let tops = tops(rows, cell);
    let i = rows.iter().position(|r| match r {
        GridRow::Images(cells) => cells.iter().any(|e| e.key == key),
        GridRow::DateHeader(_) => false,
    })?;
    let at = if i > 0 && matches!(rows[i - 1], GridRow::DateHeader(_)) {
        i - 1
    } else {
        i
    };
    Some(tops[at])
}

/// Top of the header of the newest day starting with `prefix` (a day or a month key).
pub(super) fn offset_of_date(rows: &[GridRow], cell: f32, prefix: &str) -> Option<f32> {
    let tops = tops(rows, cell);
    let i = rows
        .iter()
        .position(|r| matches!(r, GridRow::DateHeader(d) if d.starts_with(prefix)))?;
    Some(tops[i])
}

pub(super) struct Day {
    pub key: String,
    pub label: String,
    pub count: usize,
}

pub(super) struct Month {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub days: Vec<Day>,
}

/// Months and days present in the rows, newest first.
pub(super) fn months(rows: &[GridRow]) -> Vec<Month> {
    let mut out: Vec<Month> = Vec::new();
    for row in rows {
        match row {
            GridRow::DateHeader(date) => {
                let month = date.get(..7).unwrap_or(date).to_string();
                if out.last().is_none_or(|m| m.key != month) {
                    out.push(Month {
                        label: month_label(&month),
                        key: month,
                        count: 0,
                        days: Vec::new(),
                    });
                }
                if let Some(m) = out.last_mut() {
                    m.days.push(Day {
                        key: date.clone(),
                        label: short_date_label(date),
                        count: 0,
                    });
                }
            }
            GridRow::Images(cells) => {
                if let Some(m) = out.last_mut() {
                    m.count += cells.len();
                    if let Some(d) = m.days.last_mut() {
                        d.count += cells.len();
                    }
                }
            }
        }
    }
    out
}

/// "2024-03" -> "March 2024"; anything else echoed back.
pub(super) fn month_label(month: &str) -> String {
    let parsed = month.split_once('-').and_then(|(y, m)| {
        let m: usize = m.parse().ok()?;
        Some(format!("{} {y}", MONTHS.get(m.checked_sub(1)?)?))
    });
    parsed.unwrap_or_else(|| month.to_string())
}

/// "2024-03-05" -> "Mar 5, 2024"; anything else echoed back.
pub(super) fn short_date_label(date_key: &str) -> String {
    let mut parts = date_key.split('-');
    let parsed = (|| {
        let year = parts.next()?;
        let month: usize = parts.next()?.parse().ok()?;
        let day: u32 = parts.next()?.parse().ok()?;
        let name = MONTHS.get(month.checked_sub(1)?)?;
        Some(format!("{} {day}, {year}", &name[..3]))
    })();
    parsed.unwrap_or_else(|| date_key.to_string())
}
