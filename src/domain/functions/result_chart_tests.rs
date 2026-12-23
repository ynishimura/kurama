use super::*;
use crate::domain::types::database::{DbColumn, DbEncoding};
use serde_json::{Value, json};

/// A result of undeclared columns, as an expression of SQLite has.
fn table(columns: &[&str], rows: &[&[Option<&str>]]) -> DbResult {
    DbResult::new(
        columns
            .iter()
            .map(|name| DbColumn {
                name: (*name).into(),
                data_type: None,
                encoding: DbEncoding::Text,
                storage: None,
            })
            .collect(),
        rows.iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.map_or(Value::Null, |text| json!(text)))
                    .collect()
            })
            .collect(),
        None,
        0,
    )
}

fn filled(columns: &[&str], rows: &[&[&str]]) -> DbResult {
    let rows: Vec<Vec<Option<&str>>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| Some(*cell)).collect())
        .collect();
    let rows: Vec<&[Option<&str>]> = rows.iter().map(Vec::as_slice).collect();
    table(columns, &rows)
}

fn bars(names: &[usize], number: usize) -> Option<ChartPlan> {
    Some(ChartPlan::Bars {
        names: names.to_vec(),
        number,
    })
}

fn counts(name: usize) -> Option<ChartPlan> {
    Some(ChartPlan::Counts { name })
}

fn line(time: usize, number: usize) -> Option<ChartPlan> {
    Some(ChartPlan::Line { time, number })
}

#[test]
fn plan_charts_draws_a_grouped_result_from_whichever_column_is_selected() {
    let one_key = filled(&["status", "count(*)"], &[&["open", "2"], &["paid", "1"]]);
    assert_eq!(plan_charts(&one_key), [bars(&[0], 1), bars(&[0], 1)]);
    // Neither key names a row alone, so a bar has both names.
    let two_keys = filled(
        &["region", "status", "n"],
        &[
            &["eu", "open", "2"],
            &["eu", "paid", "1"],
            &["us", "open", "1"],
        ],
    );
    let both = bars(&[0, 1], 2);
    assert_eq!(plan_charts(&two_keys), [both.clone(), both.clone(), both]);
    // Numbers alone: the first is the group.
    let numbers = filled(&["http_status", "n"], &[&["200", "9"], &["500", "9"]]);
    assert_eq!(plan_charts(&numbers), [bars(&[0], 1), bars(&[0], 1)]);
}

#[test]
fn plan_charts_counts_a_column_of_a_table_that_repeats() {
    let orders = filled(
        &["id", "customer_id", "status", "amount"],
        &[
            &["1", "7", "open", "42"],
            &["2", "7", "open", "1.5"],
            &["3", "8", "paid", "9"],
        ],
    );
    assert_eq!(
        plan_charts(&orders),
        [bars(&[0], 3), counts(1), counts(2), bars(&[0], 3)]
    );
    // Nothing names a row of a log: a number still has its first text.
    let log = filled(
        &["level", "ms"],
        &[&["info", "3"], &["info", "3"], &["warn", "9"]],
    );
    assert_eq!(plan_charts(&log), [counts(0), bars(&[0], 1)]);
    let names = filled(&["status"], &[&["open"], &["open"]]);
    assert_eq!(plan_charts(&names), [counts(0)]);
}

#[test]
fn plan_charts_draws_every_number_over_the_first_date() {
    let daily = filled(
        &["day", "orders", "total"],
        &[&["2024-03-01", "4", "10.5"], &["2024-03-02", "5", "9"]],
    );
    assert_eq!(plan_charts(&daily), [line(0, 1), line(0, 1), line(0, 2)]);
    // An id says nothing of its own, so it opens the line; a name has its bar.
    let sales = filled(
        &["id", "name", "sold_at", "total"],
        &[
            &["1", "a", "2024-03-01", "4"],
            &["2", "b", "2024-03-01", "5"],
        ],
    );
    assert_eq!(
        plan_charts(&sales),
        [line(2, 3), counts(1), line(2, 3), line(2, 3)]
    );
    let scores = filled(
        &["name", "born", "score"],
        &[&["a", "2001-03-01", "4"], &["b", "2002-03-01", "5"]],
    );
    assert_eq!(
        plan_charts(&scores),
        [bars(&[0], 2), line(1, 2), line(1, 2)]
    );
    let dates = filled(&["day"], &[&["2024-03-01"], &["2024-03-01"]]);
    assert_eq!(plan_charts(&dates), [counts(0)]);
}

#[test]
fn plan_charts_has_none_for_one_number_binary_cells_and_nulls() {
    assert_eq!(plan_charts(&filled(&["n"], &[&["1"], &["2"]])), [None]);
    let mut binary = table(&["payload", "nothing"], &[&[Some("AAEC"), None]]);
    binary.columns[0].encoding = DbEncoding::Base64;
    assert_eq!(plan_charts(&binary), [None, None]);
}

#[test]
fn find_next_chart_skips_the_columns_that_draw_the_same() {
    // Two columns name the rows of the number in the last one.
    let grouped = bars(&[0, 1], 4);
    let plans = [grouped.clone(), grouped.clone(), counts(2), None, grouped];
    let next = |from: usize, forward| find_next_chart(&plans, from, plans[from].as_ref(), forward);
    assert_eq!(next(0, true), Some(2));
    assert_eq!((next(2, false), next(2, true)), (Some(1), Some(4)));
    assert_eq!((next(4, false), next(4, true)), (Some(2), None));
    assert_eq!(find_next_chart(&plans, 0, None, true), Some(1));
}

fn bar_chart(result: &DbResult, plan: Option<ChartPlan>) -> BarChart {
    match build_chart(result, &plan.unwrap()).unwrap() {
        Chart::Bars(chart) => chart,
        Chart::Line(_) => panic!("a line"),
    }
}

fn amounts(chart: &BarChart) -> Vec<(usize, Option<f64>)> {
    chart.bars.iter().map(|bar| (bar.row, bar.amount)).collect()
}

/// The bars keep the order of the rows, and what is no amount keeps its row.
#[test]
fn build_chart_draws_a_bar_per_row_with_zero_on_the_axis() {
    let result = table(
        &["name", "n"],
        &[
            &[Some("b"), Some("-4")],
            &[Some("a"), Some("12")],
            &[Some("c"), None],
            &[Some("d"), Some("NaN")],
        ],
    );
    let chart = bar_chart(&result, bars(&[0], 1));
    assert_eq!(
        amounts(&chart),
        [(0, Some(-4.0)), (1, Some(12.0)), (2, None), (3, None)]
    );
    assert_eq!((chart.low, chart.high), (-4.0, 12.0));
    let chart = Chart::Bars(chart);
    assert_eq!(chart.marked_rows(), [0, 1, 2, 3]);
    assert_eq!(chart.find_mark(&result, 2), Some(2));
    let positive = filled(&["name", "n"], &[&["a", "5"], &["b", "7"]]);
    let chart = bar_chart(&positive, bars(&[0], 1));
    assert_eq!((chart.low, chart.high), (0.0, 7.0));
}

#[test]
fn an_infinite_bar_has_a_side_of_the_axis_to_fill() {
    let result = filled(&["x", "n"], &[&["a", "-inf"], &["b", "4"]]);
    let chart = bar_chart(&result, bars(&[0], 1));
    assert_eq!(chart.bars[0].amount, Some(f64::NEG_INFINITY));
    assert_eq!((chart.low, chart.high), (-4.0, 4.0));
    let result = filled(&["x", "n"], &[&["a", "inf"], &["b", "-2"]]);
    let chart = bar_chart(&result, bars(&[0], 1));
    assert_eq!((chart.low, chart.high), (-2.0, 2.0));
    let zeros = filled(&["x", "n"], &[&["a", "0"], &["b", "0"]]);
    let chart = bar_chart(&zeros, bars(&[0], 1));
    assert_eq!((chart.low, chart.high), (0.0, 1.0));
}

#[test]
fn build_chart_counts_each_value_and_null_with_the_most_frequent_first() {
    let result = table(
        &["status"],
        &[
            &[Some("open")],
            &[None],
            &[Some("paid")],
            &[Some("")],
            &[None],
            &[Some("paid")],
            &[Some("paid")],
        ],
    );
    let chart = bar_chart(&result, counts(0));
    assert_eq!(
        amounts(&chart),
        [
            (2, Some(3.0)),
            (1, Some(2.0)),
            (0, Some(1.0)),
            (3, Some(1.0))
        ]
    );
    assert_eq!(chart.number, None);
    let chart = Chart::Bars(chart);
    let marks: Vec<_> = (0..7).map(|row| chart.find_mark(&result, row)).collect();
    assert_eq!(marks, [2, 1, 0, 3, 1, 0, 0].map(Some));
    assert_eq!(chart.marked_rows(), [2, 1, 0, 3]);
}

fn line_chart(result: &DbResult) -> LineChart {
    match build_chart(result, &line(0, 1).unwrap()).unwrap() {
        Chart::Line(chart) => chart,
        Chart::Bars(_) => panic!("bars"),
    }
}

/// The points run by date whatever the order of the rows, and a row without
/// a date or a finite number is none.
#[test]
fn build_chart_joins_the_points_in_the_order_of_their_dates() {
    let result = table(
        &["day", "n"],
        &[
            &[Some("2024-03-05"), Some("30")],
            &[Some("2024-03-01"), Some("10")],
            &[Some("2024-03-02"), None],
            &[None, Some("5")],
            &[Some("2024-03-02"), Some("15")],
            &[Some("2024-03-04"), Some("Infinity")],
        ],
    );
    let chart = line_chart(&result);
    let points: Vec<_> = chart.points.iter().map(|p| (p.row, p.x, p.y)).collect();
    assert_eq!(points, [(1, 0.0, 0.0), (4, 0.25, 0.25), (0, 1.0, 1.0)]);
    assert!(chart.joined);
    let chart = Chart::Line(chart);
    assert_eq!(chart.marked_rows(), [1, 4, 0]);
    assert_eq!(chart.find_mark(&result, 4), Some(1));
    assert_eq!(chart.find_mark(&result, 2), None, "it has no number");
}

#[test]
fn dates_that_repeat_are_points_and_not_one_line() {
    let result = filled(
        &["day", "n"],
        &[
            &["2024-03-01", "1"],
            &["2024-03-01", "2"],
            &["2024-03-02", "3"],
        ],
    );
    assert!(!line_chart(&result).joined);
    let one = filled(&["day", "n"], &[&["2024-03-01", "7"]]);
    let chart = line_chart(&one);
    assert_eq!((chart.points[0].x, chart.points[0].y), (0.5, 0.5));
}

/// Equal as floats, and one of them is the largest all the same.
#[test]
fn the_ends_of_a_line_are_found_by_every_digit() {
    let numbers = ["12345678901234567890.9", "5", "12345678901234567890.1"];
    let days = ["2024-03-01", "2024-03-02", "2024-03-03"];
    let rows = [0, 1, 2].map(|row| [days[row], numbers[row]]);
    let chart = line_chart(&filled(&["day", "n"], &[&rows[0], &rows[1], &rows[2]]));
    assert_eq!((chart.lowest, chart.highest), (1, 0));
}

#[test]
fn a_line_without_a_point_is_no_chart() {
    let rows: [&[Option<&str>]; 2] = [&[Some("2024-03-01"), None], &[None, Some("5")]];
    assert_eq!(
        build_chart(&table(&["day", "n"], &rows), &line(0, 1).unwrap()),
        None
    );
}
