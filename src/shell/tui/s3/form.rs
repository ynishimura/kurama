//! The S3 explorer's dialogs that take text: the key and content search, and
//! the bucket or prefix to go to. Nothing is read until Enter confirms one.

use crossterm::event::{KeyCode, KeyEvent};

use super::effects::{S3Ask, S3Effect};
use super::model::{Form, Listing, LocationForm, S3Model, SearchForm, View, location_uri};
use super::update::{ask, open, reset};
use crate::domain::types::limits::S3_READ;
use crate::domain::types::s3_browse::{DEFAULT_SEARCH_OBJECTS, MAX_OBJECTS, S3Location};

pub fn on_form_key(model: &mut S3Model, key: KeyEvent) -> Vec<S3Effect> {
    match key.code {
        KeyCode::Esc => {
            model.form = None;
            return Vec::new();
        }
        KeyCode::Enter => {
            return match model.form {
                Some(Form::Location(_)) => confirm_location(model),
                _ => confirm_search(model),
            };
        }
        _ => {}
    }
    let input = match &mut model.form {
        Some(Form::Search(form)) => match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                form.field = 1 - form.field;
                return Vec::new();
            }
            _ if form.field == 0 => &mut form.text,
            _ => &mut form.max_objects,
        },
        Some(Form::Location(form)) => &mut form.uri,
        None => return Vec::new(),
    };
    input.handle_key(key);
    Vec::new()
}

/// Ask where to go, starting from where the list is: a role that may not list
/// the buckets still reads the one a person names.
pub fn open_location_form(model: &mut S3Model) {
    let uri = match &model.listing.location {
        Some(location) => location_uri(location),
        None => "s3://".to_owned(),
    };
    model.form = Some(Form::Location(LocationForm {
        uri: uri.into(),
        error: None,
    }));
}

fn confirm_location(model: &mut S3Model) -> Vec<S3Effect> {
    let Some(Form::Location(form)) = &mut model.form else {
        return Vec::new();
    };
    let typed = form.uri.as_str().trim();
    let uri = if typed.starts_with("s3://") {
        typed.to_owned()
    } else {
        format!("s3://{typed}")
    };
    let Ok(location) = S3Location::parse(&uri) else {
        form.error = Some("type a bucket, or s3://bucket/prefix/".into());
        return Vec::new();
    };
    let effects = open(model, Some(location));
    if !effects.is_empty() {
        model.form = None;
    }
    effects
}

pub fn open_search_form(model: &mut S3Model, content: bool) {
    let Some(location) = model.listing.location.clone() else {
        model.notice = Some("open a bucket first: a search reads one bucket's prefix".into());
        return;
    };
    let bound = if content {
        S3_READ.search_objects
    } else {
        DEFAULT_SEARCH_OBJECTS
    };
    model.form = Some(Form::Search(SearchForm {
        content,
        location,
        text: Default::default(),
        max_objects: bound.to_string().into(),
        field: 0,
        error: None,
    }));
}

fn confirm_search(model: &mut S3Model) -> Vec<S3Effect> {
    let Some(Form::Search(form)) = &mut model.form else {
        return Vec::new();
    };
    let text = form.text.as_str().to_owned();
    if text.is_empty() {
        form.error = Some("type the text a key or a line has to contain".into());
        return Vec::new();
    }
    let Some(max_objects) = form
        .max_objects
        .as_str()
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=MAX_OBJECTS).contains(n))
    else {
        form.error = Some(format!("max objects is a number from 1 to {MAX_OBJECTS}"));
        return Vec::new();
    };
    let location = form.location.clone();
    let (view, request) = if form.content {
        (
            View::ContentSearch(text.clone()),
            S3Ask::ContentSearch {
                location: location.clone(),
                text,
                max_objects,
            },
        )
    } else {
        (
            View::KeySearch(text.clone()),
            S3Ask::KeySearch {
                location: location.clone(),
                text,
                max_objects,
            },
        )
    };
    let effects = ask(model, request);
    if !effects.is_empty() {
        model.form = None;
        reset(model, Listing::new(view, Some(location)));
    }
    effects
}
