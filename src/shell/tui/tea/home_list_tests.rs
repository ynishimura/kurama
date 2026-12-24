//! Tests for what the list shows and which row stays selected.

use super::*;
use crate::shell::tui::testing::fixtures;

fn loaded() -> HomeList {
    fixtures::loaded().list
}

fn names(list: &HomeList) -> Vec<&str> {
    list.shown()
        .iter()
        .map(|row| row.id.name.as_str())
        .collect()
}

fn selected(list: &HomeList) -> &str {
    &list.selected_row().unwrap().id.name
}

#[test]
fn a_tab_shows_its_kind_and_all_shows_no_login_twice() {
    let mut list = loaded();
    let mine = [
        "default",
        "dev",
        "ops-mfa",
        "sandbox-mfa",
        "github",
        "internal",
        "notes",
        "deploy",
        "app",
        "assets",
        "public",
        "./openapi.yaml",
        "./orders.csv",
    ];
    assert_eq!(names(&list)[..mine.len()], mine);
    let connect = &list.shown()[mine.len()..];
    assert!(connect.iter().all(|row| row.connects()));

    // The logins of the APIs are listed with the sources, and only there.
    list.tab = Tab::Only(Kind::Auth);
    assert_eq!(names(&list), ["deploy", "github", "notes"]);
    list.tab = Tab::Only(Kind::Data);
    assert_eq!(names(&list), ["./orders.csv"]);
    list.tab = Tab::Only(Kind::Api);
    let apis = ["github", "internal", "notes", "./openapi.yaml"];
    assert_eq!(names(&list)[..apis.len()], apis);
}

#[test]
fn the_search_finds_every_kind_in_any_case() {
    let mut list = loaded();
    list.search = "AS".into();
    assert_eq!(names(&list), ["assets"]);
    list.search = "de".into();
    // One of them is not connected yet.
    assert_eq!(
        names(&list),
        ["default", "dev", "deploy", "./orders.csv", "zendesk"]
    );
    list.tab = Tab::Only(Kind::S3);
    assert_eq!(names(&list), Vec::<&str>::new());
    assert!(list.selected_row().is_none());
}

#[test]
fn the_row_stays_selected_through_a_reload_a_tab_and_a_search() {
    let mut list = loaded();
    assert_eq!(selected(&list), "default");
    list.select(5);
    assert_eq!(selected(&list), "internal");

    // Another tab and a search that hide it select their first row, and it is
    // selected again after them.
    list.tab = Tab::Only(Kind::Api);
    assert_eq!((list.selected_index(), selected(&list)), (1, "internal"));
    list.tab = Tab::Only(Kind::Auth);
    assert_eq!(selected(&list), "deploy");
    list.tab = Tab::All;
    list.search = "app".into();
    assert_eq!(selected(&list), "app");
    list.search.clear();
    assert_eq!(selected(&list), "internal");

    // What is above it is gone after a reload, and later it is itself.
    let mut rows = list.rows.clone();
    rows.retain(|row| row.id.kind != Kind::Aws);
    list.load(rows.clone(), Vec::new());
    assert_eq!((list.selected_index(), selected(&list)), (1, "internal"));
    rows.retain(|row| row.id.name != "internal");
    list.load(rows, Vec::new());
    assert_eq!(selected(&list), "github");
}

/// The row nobody moved to is the one that is worked on all the same.
#[test]
fn a_reload_puts_no_new_row_under_the_cursor() {
    let mut list = loaded();
    let mut rows = list.rows.clone();
    rows.insert(0, fixtures::profile_row("added"));
    list.load(rows, Vec::new());
    assert_eq!((list.selected_index(), selected(&list)), (1, "default"));
}

#[test]
fn a_row_is_shown_with_as_little_given_up_as_possible() {
    let state = |list: &HomeList| {
        let query = list.search.as_str().to_owned();
        (list.tab, query, selected(list).to_owned())
    };
    let narrowed = |tab| HomeList {
        tab,
        search: "de".into(),
        ..loaded()
    };
    let only_aws = Tab::Only(Kind::Aws);
    for (kind, name, expected) in [
        (Kind::Aws, "dev", (only_aws, "de")),
        (Kind::Aws, "ops-mfa", (only_aws, "")),
        (Kind::Db, "app", (Tab::All, "")),
        // Everything there is leaves out the login of an API.
        (Kind::Auth, "github", (Tab::Only(Kind::Auth), "")),
    ] {
        let mut list = narrowed(only_aws);
        assert!(list.show(&RowId::new(kind, name)));
        let (tab, query) = expected;
        assert_eq!(state(&list), (tab, query.into(), name.into()));
    }
    let mut list = narrowed(only_aws);
    assert!(!list.show(&RowId::new(Kind::Db, "gone")));
    assert_eq!(state(&list), (only_aws, "de".into(), "default".into()));
}

#[test]
fn the_nearest_profile_is_the_selected_one_or_the_first() {
    let nearest = |list: &HomeList| list.nearest_profile().map(|row| row.id.name.clone());
    let mut list = loaded();
    list.select(2);
    assert_eq!(nearest(&list), Some("ops-mfa".into()));
    list.select(4);
    assert_eq!(nearest(&list), Some("default".into()));
    assert_eq!(nearest(&fixtures::nothing_configured().list), None);
}

#[test]
fn a_digit_or_tab_leads_to_a_tab() {
    let only = Tab::Only;
    for (from, key, to) in [
        (Tab::All, KeyCode::Char('3'), Some(only(Kind::Api))),
        (only(Kind::Api), KeyCode::Char('0'), Some(Tab::All)),
        (only(Kind::Api), KeyCode::Char('6'), Some(only(Kind::S3))),
        (only(Kind::Api), KeyCode::Char('7'), None),
        (Tab::All, KeyCode::Tab, Some(only(Kind::Aws))),
        (only(Kind::S3), KeyCode::Tab, Some(Tab::All)),
        (Tab::All, KeyCode::BackTab, Some(only(Kind::S3))),
        (Tab::All, KeyCode::Char('x'), None),
    ] {
        assert_eq!(from.for_key(key), to, "{from:?} {key:?}");
    }
}
