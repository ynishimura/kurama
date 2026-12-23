//! Which columns of a result a chart draws, chosen without asking, and the
//! bars or the points it draws them with. The selected column decides: a
//! number is drawn along the first date column, or else as one bar per row; a
//! column that names the rows gets the first number (an id, which says nothing
//! of its own, gets it over the dates); any other column is counted, one bar
//! per value.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::cell_key::{ColumnKind, place_cell, read_column, share_of_span};
use crate::domain::types::database::DbResult;

/// Columns joined into the name of one bar, at most.
const MAX_NAMES: usize = 3;
/// Numbers that say which row it is, not how much of something.
const NAMING_NUMBERS: [&str; 7] = ["id", "year", "quarter", "month", "week", "day", "hour"];

/// The columns one chart draws. Fields are indices into the result's columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChartPlan {
    /// A number over a date.
    Line { time: usize, number: usize },
    /// One bar per row, named by the cells of `names`.
    Bars { names: Vec<usize>, number: usize },
    /// One bar per value of `name`: how many rows have it.
    Counts { name: usize },
}

#[derive(Debug, PartialEq)]
pub enum Chart {
    Line(LineChart),
    Bars(BarChart),
}

#[derive(Debug, PartialEq)]
pub struct LineChart {
    pub time: usize,
    pub number: usize,
    /// In the order of their dates.
    pub points: Vec<Point>,
    /// Whether every date appears once, so a line through the points is one
    /// series.
    pub joined: bool,
}

#[derive(Debug, PartialEq)]
pub struct Point {
    pub row: usize,
    /// From 0, the first date and the smallest number, to 1.
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, PartialEq)]
pub struct BarChart {
    pub names: Vec<usize>,
    /// `None` when the rows of each value are counted.
    pub number: Option<usize>,
    pub bars: Vec<Bar>,
    /// The ends of the axis; zero is always between them.
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, PartialEq)]
pub struct Bar {
    /// The row it draws, or the first one with its value.
    pub row: usize,
    /// `None` for a cell that is no amount: NULL, NaN, a stray text.
    pub amount: Option<f64>,
}

/// What a column can be in a chart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Time,
    Amount,
    Name,
    Unused,
}

/// The chart of each column when it is the selected one; `None` for a column
/// no chart shows.
pub fn plan_charts(result: &DbResult) -> Vec<Option<ChartPlan>> {
    let mut roles: Vec<Role> = (0..result.columns.len())
        .map(|index| match read_column(result, index).0 {
            ColumnKind::Number if names_rows(&result.columns[index].name) => Role::Name,
            ColumnKind::Number => Role::Amount,
            ColumnKind::Time => Role::Time,
            ColumnKind::Text => Role::Name,
            ColumnKind::Binary | ColumnKind::Empty => Role::Unused,
        })
        .collect();
    // Of numbers alone, the first one is what the others were grouped by.
    let amounts = roles.iter().filter(|role| **role == Role::Amount).count();
    if amounts > 1
        && !roles.contains(&Role::Name)
        && !roles.contains(&Role::Time)
        && let Some(first) = roles.iter_mut().find(|role| **role == Role::Amount)
    {
        *first = Role::Name;
    }
    let first = |wanted| roles.iter().position(|role| *role == wanted);
    let (time, amount) = (first(Role::Time), first(Role::Amount));
    let key = find_row_names(result, &roles);
    roles
        .iter()
        .enumerate()
        .map(|(index, role)| match (role, time, amount) {
            (Role::Amount, Some(time), _) => Some(ChartPlan::Line {
                time,
                number: index,
            }),
            (Role::Amount, None, _) => {
                let names = key.clone().or(first(Role::Name).map(|name| vec![name]))?;
                Some(ChartPlan::Bars {
                    names,
                    number: index,
                })
            }
            (Role::Time, _, Some(number)) => Some(ChartPlan::Line {
                time: index,
                number,
            }),
            (Role::Name, _, Some(number)) => Some(match (&key, time) {
                (Some(names), Some(time))
                    if names.contains(&index) && names_rows(&result.columns[index].name) =>
                {
                    ChartPlan::Line { time, number }
                }
                (Some(names), _) if names.contains(&index) => ChartPlan::Bars {
                    names: names.clone(),
                    number,
                },
                _ => ChartPlan::Counts { name: index },
            }),
            (Role::Time | Role::Name, _, None) => Some(ChartPlan::Counts { name: index }),
            (Role::Unused, _, _) => None,
        })
        .collect()
}

/// The nearest column after `from` (or before it) whose chart is another one
/// than `shown`.
pub fn find_next_chart(
    plans: &[Option<ChartPlan>],
    from: usize,
    shown: &ChartPlan,
    forward: bool,
) -> Option<usize> {
    let is_another = |index: &usize| matches!(plans.get(*index), Some(Some(plan)) if plan != shown);
    if forward {
        (from + 1..plans.len()).find(is_another)
    } else {
        (0..from).rev().find(is_another)
    }
}

pub fn build_chart(result: &DbResult, plan: &ChartPlan) -> Chart {
    match plan {
        ChartPlan::Line { time, number } => Chart::Line(build_line(result, *time, *number)),
        ChartPlan::Bars { names, number } => {
            let keys = read_column(result, *number).1;
            let bars = keys.iter().enumerate().map(|(row, key)| Bar {
                row,
                amount: key.as_ref().and_then(place_cell),
            });
            Chart::Bars(build_bars(names.clone(), Some(*number), bars.collect()))
        }
        ChartPlan::Counts { name } => {
            Chart::Bars(build_bars(vec![*name], None, count_values(result, *name)))
        }
    }
}

impl Chart {
    /// The row each bar or point stands for, in the order they are drawn.
    pub fn marked_rows(&self) -> Vec<usize> {
        match self {
            Self::Line(line) => line.points.iter().map(|point| point.row).collect(),
            Self::Bars(chart) => chart.bars.iter().map(|bar| bar.row).collect(),
        }
    }

    /// Which bar or point stands for a row: of a count, the one with its
    /// value; `None` for a row a line leaves out.
    pub fn find_mark(&self, result: &DbResult, row: usize) -> Option<usize> {
        match self {
            Self::Line(line) => line.points.iter().position(|point| point.row == row),
            Self::Bars(chart) if chart.number.is_some() => Some(row),
            Self::Bars(chart) => {
                let value = |row: usize| &result.rows[row][chart.names[0]];
                let mut bars = chart.bars.iter();
                bars.position(|bar| value(bar.row) == value(row))
            }
        }
    }
}

/// A number that numbers the rows or names a part of the calendar.
fn names_rows(column: &str) -> bool {
    let lower = column.to_lowercase();
    NAMING_NUMBERS.contains(&lower.as_str()) || lower.ends_with("_id") || column.ends_with("Id")
}

/// The first columns whose cells together appear once each: the key of a
/// table, or what a statement grouped by.
fn find_row_names(result: &DbResult, roles: &[Role]) -> Option<Vec<usize>> {
    let columns: Vec<usize> = (0..roles.len())
        .filter(|index| matches!(roles[*index], Role::Time | Role::Name))
        .take(MAX_NAMES)
        .collect();
    (1..=columns.len())
        .map(|count| &columns[..count])
        .find(|names| {
            let mut seen = HashSet::new();
            result.rows.iter().all(|row| {
                let name: Vec<Option<&str>> =
                    names.iter().map(|index| row[*index].as_str()).collect();
                seen.insert(name)
            })
        })
        .map(<[usize]>::to_vec)
}

/// The most frequent value first; the ones as frequent as each other stay in
/// the order of the rows.
fn count_values(result: &DbResult, name: usize) -> Vec<Bar> {
    let mut positions: HashMap<Option<&str>, usize> = HashMap::new();
    let mut counts: Vec<(usize, usize)> = Vec::new();
    for (row, cells) in result.rows.iter().enumerate() {
        let position = *positions.entry(cells[name].as_str()).or_insert_with(|| {
            counts.push((row, 0));
            counts.len() - 1
        });
        counts[position].1 += 1;
    }
    counts.sort_by_key(|(_, count)| Reverse(*count));
    let bar = |(row, count)| Bar {
        row,
        amount: Some(count as f64),
    };
    counts.into_iter().map(bar).collect()
}

fn build_bars(names: Vec<usize>, number: Option<usize>, bars: Vec<Bar>) -> BarChart {
    let amounts = || bars.iter().filter_map(|bar| bar.amount);
    let finite = || amounts().filter(|amount| amount.is_finite());
    let (low, high) = (finite().fold(0.0, f64::min), finite().fold(0.0, f64::max));
    // An infinite bar needs a side to fill when nothing else is on it, and an
    // axis is never empty.
    let size = if high > -low { high } else { -low };
    let size = if size > 0.0 { size } else { 1.0 };
    let endless = |infinity: f64| amounts().any(|amount| amount == infinity);
    let low = if low == 0.0 && endless(f64::NEG_INFINITY) {
        -size
    } else {
        low
    };
    let high = if high == 0.0 && (low == 0.0 || endless(f64::INFINITY)) {
        size
    } else {
        high
    };
    BarChart {
        names,
        number,
        bars,
        low,
        high,
    }
}

/// A row without a date or without a finite number has no point.
fn build_line(result: &DbResult, time: usize, number: usize) -> LineChart {
    let place = |index| {
        read_column(result, index)
            .1
            .iter()
            .map(|key| key.as_ref().and_then(place_cell))
            .collect::<Vec<_>>()
    };
    let mut points: Vec<Point> = place(time)
        .into_iter()
        .zip(place(number))
        .enumerate()
        .filter_map(|(row, (x, y))| {
            let (x, y) = (x?, y.filter(|y| y.is_finite())?);
            Some(Point { row, x, y })
        })
        .collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x));
    let joined = points.windows(2).all(|pair| pair[0].x < pair[1].x);
    let ends = |place: fn(&Point) -> f64| {
        let places = || points.iter().map(place);
        (
            places().fold(f64::INFINITY, f64::min),
            places().fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let ((left, right), (low, high)) = (ends(|point| point.x), ends(|point| point.y));
    for point in &mut points {
        point.x = share_of_span(point.x, left, right);
        point.y = share_of_span(point.y, low, high);
    }
    LineChart {
        time,
        number,
        points,
        joined,
    }
}

#[cfg(test)]
#[path = "result_chart_tests.rs"]
mod tests;
