use super::*;
use crate::domain::types::limits::S3_READ;
use crate::domain::types::s3_browse::{DEFAULT_SEARCH_OBJECTS, S3Source, S3StopReason};
use crate::shell::tui::s3::model::{End, Form, S3Model};
use crate::shell::tui::s3::testing::{answer, asked, fixtures, key, send};

#[test]
fn s3_enter_walks_from_a_bucket_to_a_prefix_to_an_object() {
    let mut model = fixtures::buckets();
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: S3Location {
                bucket: "example-assets".into(),
                prefix: String::new(),
            },
            start: S3Position::default(),
        })
    );
    assert_eq!(model.listing.view, View::Level);
    let mut model = fixtures::loaded();
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: fixtures::at("reports/2024/"),
            start: S3Position::default(),
        })
    );
    let mut model = fixtures::selected();
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Preview {
            bucket: "example-assets".into(),
            key: "reports/orders.csv".into(),
            offset: 0,
            if_match: None,
        })
    );
}

#[test]
fn s3_left_goes_up_a_level_then_to_the_bucket_list() {
    let mut model = fixtures::loaded();
    let effects = send(&mut model, key(KeyCode::Left));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: fixtures::at(""),
            start: S3Position::default(),
        })
    );
    answer(
        &mut model,
        Ok(Answered::Level {
            prefixes: vec![],
            objects: vec![],
            scanned: 0,
            next: None,
        }),
    );
    let effects = send(&mut model, key(KeyCode::Backspace));
    assert_eq!(asked(&effects), Some(S3Ask::Buckets));
    assert_eq!(model.listing.view, View::Buckets);
}

/// No other key asks for the first rows again.
#[test]
fn s3_enter_lists_what_was_not_listed() {
    let level = S3Ask::Level {
        location: fixtures::at("reports/"),
        start: S3Position::default(),
    };
    let mut stopped = fixtures::loading();
    answer(&mut stopped, Err(fixtures::stopped_failure()));
    let mut failed = fixtures::error();
    send(&mut failed, key(KeyCode::Esc));
    for (mut model, ask) in [
        (fixtures::buckets_stopped(), S3Ask::Buckets),
        (stopped, level.clone()),
        (failed, level),
    ] {
        let effects = send(&mut model, key(KeyCode::Enter));
        assert_eq!(asked(&effects), Some(ask));
        assert_eq!(model.listing.end, None);
    }
}

#[test]
fn s3_the_next_page_is_asked_for_at_the_last_row_only() {
    let mut model = fixtures::loaded();
    for _ in 0..3 {
        assert!(asked(&send(&mut model, key(KeyCode::Down))).is_none());
    }
    let effects = send(&mut model, key(KeyCode::Down));
    assert!(matches!(
        asked(&effects),
        Some(S3Ask::Level { start, .. }) if start.token.as_deref() == Some("t")
    ));
    // The filter reads only what is here, so it fetches nothing.
    let mut model = fixtures::filtering();
    assert!(asked(&send(&mut model, key(KeyCode::End))).is_none());
    assert_eq!(model.filtered.len(), 1);
}

#[test]
fn s3_a_search_starts_only_from_a_confirmed_form() {
    let mut model = fixtures::loaded();
    assert!(send(&mut model, key(KeyCode::Char('g'))).is_empty());
    for c in "id".chars() {
        assert!(send(&mut model, key(KeyCode::Char(c))).is_empty());
    }
    // Esc drops the form and reads nothing.
    assert!(send(&mut model, key(KeyCode::Esc)).is_empty());
    assert!(model.form.is_none() && model.running.is_none());
    // An empty text or a bound out of range is refused in the form.
    send(&mut model, key(KeyCode::Char('g')));
    assert!(send(&mut model, key(KeyCode::Enter)).is_empty());
    assert!(model.form.as_ref().unwrap().error().is_some());
    let model = fixtures::form();
    assert!(model.running.is_none());
    let error = model.form.as_ref().unwrap().error().unwrap();
    assert!(error.contains("1 to 100000"), "{error}");
    let mut model = fixtures::loaded();
    send(&mut model, key(KeyCode::Char('g')));
    for c in "id".chars() {
        send(&mut model, key(KeyCode::Char(c)));
    }
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::ContentSearch {
            location: fixtures::at("reports/"),
            text: "id".into(),
            max_objects: S3_READ.search_objects,
        })
    );
    assert_eq!(model.listing.view, View::ContentSearch("id".into()));
    let mut model = fixtures::loaded();
    send(&mut model, key(KeyCode::Char('s')));
    send(&mut model, key(KeyCode::Char('x')));
    assert!(matches!(
        asked(&send(&mut model, key(KeyCode::Enter))),
        Some(S3Ask::KeySearch { max_objects, .. }) if max_objects == DEFAULT_SEARCH_OBJECTS
    ));
}

#[test]
fn s3_esc_stops_the_search_keeps_what_arrived_and_moving_still_works() {
    let mut model = fixtures::key_search_running();
    // Moving while it runs asks for nothing.
    assert!(asked(&send(&mut model, key(KeyCode::Down))).is_none());
    assert_eq!(model.selected, 1);
    // Enter while it runs starts nothing either.
    assert!(send(&mut model, key(KeyCode::Enter)).is_empty());
    assert_eq!(model.notice.as_deref(), Some(BUSY));
    let effects = send(&mut model, key(KeyCode::Esc));
    assert!(matches!(effects.as_slice(), [S3Effect::Stop]));
    // A second Esc sends no second stop.
    assert!(send(&mut model, key(KeyCode::Esc)).is_empty());
    answer(
        &mut model,
        Err(Failure {
            message: "stopped".into(),
            stopped: true,
        }),
    );
    assert_eq!(model.listing.end, Some(End::Stopped));
    assert_eq!(model.listing.rows.len(), 2);
    assert!(model.modal.is_none() && model.running.is_none());
}

/// What is open reads the keys before the request that runs.
#[test]
fn s3_esc_closes_a_form_or_a_filter_before_it_stops_the_request() {
    for open in [KeyCode::Char('b'), KeyCode::Char('g'), KeyCode::Char('/')] {
        let mut model = fixtures::key_search_running();
        send(&mut model, key(open));
        assert!(model.form.is_some() || model.filtering);
        assert!(send(&mut model, key(KeyCode::Esc)).is_empty(), "{open}");
        assert!(model.form.is_none() && !model.filtering, "{open}");
        let effects = send(&mut model, key(KeyCode::Esc));
        assert!(matches!(effects.as_slice(), [S3Effect::Stop]), "{open}");
    }
}

/// What is typed in a form is asked for at once; what the request it replaces
/// still sends belongs to rows that are gone.
#[test]
fn s3_a_new_list_replaces_the_request_that_runs() {
    let mut model = fixtures::key_search_running();
    send(&mut model, key(KeyCode::Char('s')));
    send(&mut model, key(KeyCode::Char('x')));
    let effects = send(&mut model, key(KeyCode::Enter));
    assert!(matches!(effects.as_slice(), [S3Effect::Stop]));
    assert!(model.form.is_none() && model.notice.is_none());
    assert_eq!(model.listing.view, View::KeySearch("x".into()));

    // The last thing that was typed is what is asked for.
    send(&mut model, key(KeyCode::Char('b')));
    send(&mut model, key(KeyCode::Char('b')));
    assert!(send(&mut model, key(KeyCode::Enter)).is_empty());
    let found = Found {
        objects: Vec::new(),
        matches: Vec::new(),
        scanned: 9,
        read: 0,
    };
    send(&mut model, S3Message::Found(found));
    assert_eq!(model.listing.scanned, 0);
    let effects = answer(
        &mut model,
        Err(Failure {
            message: "stopped".into(),
            stopped: true,
        }),
    );
    let bucket = S3Location {
        bucket: "b".into(),
        prefix: String::new(),
    };
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: bucket,
            start: S3Position::default(),
        })
    );
    assert_eq!((model.listing.view, model.listing.end), (View::Level, None));
}

/// A filter and a form keep the keys and stay in sight.
#[test]
fn s3_a_preview_leaves_what_is_typed_alone() {
    for open in [KeyCode::Char('/'), KeyCode::Char('b')] {
        let mut model = fixtures::selected();
        send(&mut model, key(KeyCode::Enter));
        send(&mut model, key(open));
        let result = fixtures::preview().preview.unwrap().result;
        answer(&mut model, Ok(Answered::Preview(Box::new(result))));
        assert_eq!(model.focus, Focus::List, "{open}");
        assert!(model.preview.is_some() && model.notice.is_some());
        send(&mut model, key(KeyCode::Char('q')));
        assert!(!model.should_exit);
        send(&mut model, key(KeyCode::Esc));
        send(&mut model, key(KeyCode::Tab));
        assert_eq!(model.focus, Focus::Preview, "{open}");
    }
}

#[test]
fn s3_the_filter_takes_the_editing_keys() {
    let mut model = fixtures::filtering();
    let rows = model.listing.rows.len();
    assert!(model.filtered.len() < rows);
    send(
        &mut model,
        S3Message::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)),
    );
    assert_eq!((model.filter.as_str(), model.filtered.len()), ("", rows));
}

#[test]
fn s3_a_search_that_hits_its_bound_says_so() {
    let model = fixtures::content_search();
    assert_eq!(
        model.listing.end,
        Some(End::Bound(S3StopReason::MaxMatches))
    );
    assert_eq!((model.listing.read, model.listing.skipped), (2, 1));
    assert!(matches!(model.listing.rows[0], Row::Match(_)));
}

fn type_text(model: &mut S3Model, text: &str) {
    for c in text.chars() {
        assert!(send(model, key(KeyCode::Char(c))).is_empty());
    }
}

/// `b` names a bucket or a prefix, from the place the list is at.
#[test]
fn s3_b_goes_to_a_named_bucket_or_prefix() {
    let mut model = fixtures::loaded();
    send(&mut model, key(KeyCode::Char('b')));
    type_text(&mut model, "s3://example-assets/reports/2024/");
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: fixtures::at("reports/2024/"),
            start: S3Position::default(),
        })
    );
    assert!(model.form.is_none());
    let model = fixtures::location_form();
    assert!(model.running.is_none());
    assert!(model.form.as_ref().unwrap().error().is_some());
}

/// A role that may not list the buckets is asked for one under the error.
#[test]
fn s3_denied_buckets_ask_for_the_name_of_one() {
    let mut model = fixtures::buckets_denied();
    assert!(matches!(model.modal, Some(S3Modal::Error(_))));
    send(&mut model, key(KeyCode::Esc));
    assert!(matches!(model.form, Some(Form::Location(_))));
    type_text(&mut model, "example-assets");
    let effects = send(&mut model, key(KeyCode::Enter));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Level {
            location: fixtures::at(""),
            start: S3Position::default(),
        })
    );
    // One being typed when the refusal arrives stays.
    let summary = fixtures::buckets().summary;
    let mut model = S3Model::new(summary, None);
    start(&mut model);
    send(&mut model, key(KeyCode::Char('b')));
    type_text(&mut model, "example-assets/log");
    answer(
        &mut model,
        Err(Failure {
            message: "S3_REJECTED: AccessDenied\n\nhint: check the role".into(),
            stopped: false,
        }),
    );
    type_text(&mut model, "s/q");
    assert!(model.modal.is_none());
    assert!(matches!(
        &model.form,
        Some(Form::Location(form)) if form.uri.as_str() == "example-assets/logs/q"
            && form.error.as_deref() == Some("S3_REJECTED: AccessDenied")
    ));
    // A level refused is no missing name.
    assert!(fixtures::error().form.is_none());
}

#[test]
fn s3_open_as_data_names_the_request_and_runs_nothing() {
    let mut model = fixtures::preview();
    let effects = send(&mut model, key(KeyCode::Char('d')));
    assert!(effects.is_empty());
    let Some(S3Modal::Handoff(action)) = &model.modal else {
        panic!("no handoff modal");
    };
    assert_eq!(action.args.from, ["s3://example-assets/reports/orders.csv"]);
    assert_eq!(action.args.source, S3Source::Section("assets".into()));
    // The size HEAD answered, not the listing's.
    assert_eq!(action.provenance.size, 120_000);
    let effects = send(&mut model, key(KeyCode::Char('y')));
    assert!(matches!(
        effects.as_slice(),
        [S3Effect::CopyToClipboard { text }]
            if text == "kurama data --from s3://example-assets/reports/orders.csv --s3-source assets --describe"
    ));
    // From the list, the listed object; a format data does not read is
    // refused in words.
    let mut model = fixtures::selected();
    send(&mut model, key(KeyCode::Char('d')));
    assert!(matches!(&model.modal, Some(S3Modal::Handoff(a)) if a.provenance.size == 20));
    let mut model = fixtures::selected();
    send(&mut model, key(KeyCode::Down));
    send(&mut model, key(KeyCode::Char('d')));
    assert!(model.modal.is_none());
    assert!(model.notice.as_deref().unwrap().contains("summary.json"));
}

/// `kurama data` signs for the region it is given, so a run that was given one
/// hands on where the bucket was read, not where the first request went.
#[test]
fn s3_open_as_data_names_the_region_the_bucket_was_read_in() {
    let mut model = fixtures::selected();
    model.summary.region_given = true;
    model.bucket_region = Some("us-west-2".into());
    send(&mut model, key(KeyCode::Char('d')));
    let Some(S3Modal::Handoff(action)) = &model.modal else {
        panic!("no handoff modal");
    };
    assert_eq!(action.args.region.as_deref(), Some("us-west-2"));
    // Without one `data` reads in the section's own, or follows the bucket.
    for (section, handed) in [
        (Some("ap-northeast-1"), Some("us-west-2")),
        (Some("us-west-2"), None),
        (None, None),
    ] {
        let mut model = fixtures::selected();
        model.summary.source_region = section.map(str::to_owned);
        model.bucket_region = Some("us-west-2".into());
        send(&mut model, key(KeyCode::Char('d')));
        let Some(S3Modal::Handoff(action)) = &model.modal else {
            panic!("no handoff modal");
        };
        assert_eq!(action.args.region.as_deref(), handed, "{section:?}");
    }
    // Another bucket is somewhere else until it answers.
    send(&mut model, key(KeyCode::Esc));
    send(&mut model, key(KeyCode::Char('b')));
    type_text(&mut model, "example-logs");
    send(&mut model, key(KeyCode::Enter));
    assert_eq!(model.region(), model.summary.region);
}

#[test]
fn s3_n_reads_the_next_range_of_the_same_version() {
    let mut model = fixtures::preview();
    let effects = send(&mut model, key(KeyCode::Char('n')));
    assert_eq!(
        asked(&effects),
        Some(S3Ask::Preview {
            bucket: "example-assets".into(),
            key: "reports/orders.csv".into(),
            offset: 65_536,
            if_match: Some("\"9b2cf535f27731c974343645a3985328\"".into()),
        })
    );
}

#[test]
fn s3_preview_lines_are_terminal_safe() {
    let model = fixtures::preview();
    let lines = &model.preview.as_ref().unwrap().lines;
    assert_eq!(lines[2], "2,20,tab\\there");
}
