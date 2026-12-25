//! `kurama api --pages N`: up to N requests, each through `ApiRuntime::call`,
//! then one list of what they answered on stdout, and why paging stopped as
//! the last line on stderr.
//!
//! The list goes through `write_output` as the body of a single request does,
//! so `--include`, `--jq`, `--shape` and `--sample` see all of it. The stop
//! report is `# pages: ...` text, or with `--json` / `--jq` one JSON document
//! `{"schema_version": 1, "pages": {"fetched", "limit", "list_of", "stopped",
//! "next", "detail"}}`. A page that fails ends the run with the error of a
//! single request, its message starting `page N:`, in place of the report; the
//! pages before it are printed, and with `--include` the answer that failed.

use anyhow::{Context, Result};
use serde_json::json;

use super::api::{fitted, send_request, write_output};
use super::api_command::{ApiOutputOptions, ApiPages};
use super::api_target::TargetRequest;
use crate::adapters::config::ApiProfile;
use crate::console::progress;
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::api_pages::{
    ListOf, NextPage, PageStyle, StopReason, check_page, join_pages, next_page,
};
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::limits;
use crate::ports::HttpResponse;
use crate::shell::agent_policy::check_api_request;
use crate::shell::api_error::{ApiError, Unprinted};
use crate::shell::api_runtime::ApiRuntime;

/// The version of the stop report's shape.
const SCHEMA_VERSION: u32 = 1;

pub(super) async fn fetch_pages(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    options: &ApiOutputOptions,
    pages: &ApiPages,
    policy: Option<&AgentPolicy>,
    call: TargetRequest,
) -> Result<()> {
    let mut answers = Answers::default();
    let stopped = follow_pages(runtime, api, options, pages, policy, call, &mut answers).await;
    let Answers { fetched, refused } = answers;
    let (body, list_of) = join_pages(&fetched);
    let count = fetched.len();
    let printed = fetched.into_iter().last().map_or(Ok(()), |last| {
        write_output(&fitted(&HttpResponse { body, ..last }, options), options)
    });
    if let Some(answer) = refused.filter(|_| prints_failed_page(options, count)) {
        // The error is about this answer, whatever a filter makes of it.
        let _ = write_output(&fitted(&answer, options), options);
    }
    // Why the list is not whole, also where a filter fits none of it.
    let (stopped, detail) = stopped?;
    printed?;
    let report = StopReport {
        fetched: count,
        limit: pages.limit,
        list_of,
        stopped,
        detail,
    };
    if options.json {
        // Written past the console: a JSON run silences progress lines,
        // and this one is the run's answer about the pages.
        eprintln!("{}", safe_text(&report.to_json().to_string()));
    } else {
        progress!("{}", report.to_text());
    }
    Ok(())
}

#[derive(Default)]
struct Answers {
    fetched: Vec<HttpResponse>,
    /// The one that ended the run: an HTTP error, or no page of a list.
    refused: Option<HttpResponse>,
}

/// Whether the answer that ended the run is printed behind `count` pages. One
/// line more is a second envelope, but no part of the one list of `--json`,
/// and what a filter finds in it would look like an item.
fn prints_failed_page(options: &ApiOutputOptions, count: usize) -> bool {
    match count {
        0 => options.prints_failure(),
        _ => options.include && options.jq.is_none(),
    }
}

/// Fetch page after page into `answers`, until one names no next page, fails
/// or is the last one asked for: why, with what there is to say about it.
async fn follow_pages(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    options: &ApiOutputOptions,
    pages: &ApiPages,
    policy: Option<&AgentPolicy>,
    call: TargetRequest,
    answers: &mut Answers,
) -> Result<(StopReason, Option<String>)> {
    let mut request = call.request;
    let first_url = request.url.clone();
    let mut requested = vec![first_url.clone()];
    let limit = api
        .max_response_bytes
        .unwrap_or(limits::HTTP.response_bytes);
    let mut held = 0;
    loop {
        let page = answers.fetched.len() + 1;
        let answer = send_request(runtime, api, options.verbose, request.clone()).await;
        let response = answer.with_context(|| format!("page {page}"))?;
        let is_whole = options.fit.is_none()
            && options.jq.is_none()
            && prints_failed_page(options, answers.fetched.len());
        let unprinted = (!is_whole).then_some(Unprinted::Read);
        if !response.is_success() {
            let mut error = runtime.http_error(api, &response).with_unprinted(unprinted);
            if page == 1 && call.route.is_none() {
                error = error.of_typed_path(api);
            }
            answers.refused = Some(response);
            return Err(anyhow::Error::from(error).context(format!("page {page}")));
        }
        if let Err(reason) = check_page(&response) {
            answers.refused = Some(response);
            let error = anyhow::Error::from(ApiError::PageUnusable { reason, unprinted });
            return Err(error.context(format!("page {page}")));
        }
        held += response.body.len() as u64;
        if held > limit {
            let error = anyhow::Error::from(ApiError::PagesTooLong { limit });
            return Err(error.context(format!("page {page}")));
        }
        let next = next_page(&pages.style, &first_url, &request.url, &response, page == 1);
        answers.fetched.push(response);
        let stopped = match next {
            // The cursor alone does not say which of the two it is.
            NextPage::Url(url) if requested.contains(&url) => (
                StopReason::Repeated,
                Some(match &pages.style {
                    PageStyle::Cursor(cursor) if page > 1 => format!(
                        "the next page is one already fetched: this was the last one, or the API does not read the parameter {} and the first page is there twice",
                        cursor.param
                    ),
                    _ => "the next page is one already fetched".into(),
                }),
            ),
            NextPage::Url(url) if page < pages.limit as usize => {
                requested.push(url.clone());
                request.url = url;
                // The response chose this path, not the call that was allowed.
                match check_api_request(policy, &request) {
                    Ok(()) => continue,
                    Err(denied) => (StopReason::Refused, Some(denied.to_string())),
                }
            }
            NextPage::Url(_) => (StopReason::Limit, None),
            NextPage::Last => (StopReason::Last, None),
            NextPage::Unnamed(reason) => (StopReason::NoNext, Some(reason)),
            NextPage::Refused(reason) => (StopReason::Refused, Some(reason)),
        };
        return Ok(stopped);
    }
}

/// Why paging stopped after `fetched` pages.
#[derive(Debug, PartialEq, Eq)]
struct StopReport {
    fetched: usize,
    limit: u32,
    list_of: ListOf,
    stopped: StopReason,
    /// What the response lacked, or why the page it named is not requested.
    detail: Option<String>,
}

impl StopReport {
    fn to_json(&self) -> serde_json::Value {
        json!({
            "schema_version": SCHEMA_VERSION,
            "pages": {
                "fetched": self.fetched,
                "limit": self.limit,
                "list_of": self.list_of.as_str(),
                "stopped": self.stopped.as_str(),
                // A continuation URL can hold a signed cursor.
                "next": null,
                "detail": self.detail,
            },
        })
    }

    fn to_text(&self) -> String {
        let list_of = match self.list_of {
            ListOf::Items => "",
            ListOf::Pages => ", each one item of the list",
        };
        let count = format!(
            "# pages: {} fetched (--pages {}){list_of}",
            self.fetched, self.limit
        );
        match (self.stopped, &self.detail) {
            (StopReason::Limit, _) => {
                format!("{count}; stopped: limit, a next page was named")
            }
            (StopReason::NoNext, Some(detail)) => {
                format!("{count}; stopped: no_next, {detail}")
            }
            (StopReason::Repeated, Some(detail)) => {
                format!("{count}; stopped: repeated, {detail}")
            }
            (StopReason::Refused, Some(detail)) => {
                format!("{count}; stopped: refused, a next page is not followed: {detail}")
            }
            _ => format!("{count}; stopped: {}", self.stopped.as_str()),
        }
    }
}

/// What a dry run says about the pages it would fetch.
pub(super) fn dry_run_note(pages: &ApiPages) -> String {
    format!(
        "# up to {} pages: each later request is this one with {}",
        pages.limit,
        follow_text(&pages.style)
    )
}

/// How the URL of each later request is found, for the dry run and the plan.
pub(super) fn follow_text(style: &PageStyle) -> String {
    match style {
        PageStyle::Link => {
            "the URL of the Link rel=\"next\" of the response before it, on the origin of base_url"
                .into()
        }
        PageStyle::Cursor(cursor) => format!(
            "the query parameter {} set to {} of the response before it",
            cursor.param, cursor.path
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::api_pages::CursorStyle;

    fn report(stopped: StopReason, detail: Option<&str>) -> StopReport {
        StopReport {
            fetched: 2,
            limit: 2,
            list_of: ListOf::Items,
            stopped,
            detail: detail.map(str::to_string),
        }
    }

    #[test]
    fn the_stop_report_explains_the_stop_without_a_continuation_url() {
        assert_eq!(
            report(StopReason::Limit, None).to_json(),
            json!({"schema_version": 1, "pages": {
                "fetched": 2, "limit": 2, "list_of": "items", "stopped": "limit",
                "next": null, "detail": null,
            }})
        );
        assert_eq!(
            report(StopReason::Limit, None).to_text(),
            "# pages: 2 fetched (--pages 2); stopped: limit, a next page was named"
        );
        assert_eq!(
            report(StopReason::Last, None).to_text(),
            "# pages: 2 fetched (--pages 2); stopped: last"
        );
        assert_eq!(
            StopReport {
                list_of: ListOf::Pages,
                ..report(StopReason::Repeated, Some("one already fetched"))
            }
            .to_text(),
            "# pages: 2 fetched (--pages 2), each one item of the list; stopped: repeated, one already fetched"
        );
        assert_eq!(
            report(StopReason::Refused, Some("off origin")).to_text(),
            "# pages: 2 fetched (--pages 2); stopped: refused, a next page is not followed: off origin"
        );
        assert_eq!(
            report(StopReason::NoNext, Some("no Link header")).to_json()["pages"]["detail"],
            "no Link header"
        );
    }

    #[test]
    fn the_dry_run_note_says_how_each_later_request_is_made() {
        let note = |style| dry_run_note(&ApiPages { limit: 3, style });
        assert_eq!(
            note(PageStyle::Link),
            "# up to 3 pages: each later request is this one with the URL of the Link rel=\"next\" of the response before it, on the origin of base_url"
        );
        assert_eq!(
            note(PageStyle::Cursor(
                CursorStyle::parse("meta.next=cursor").unwrap()
            )),
            "# up to 3 pages: each later request is this one with the query parameter cursor set to meta.next of the response before it"
        );
    }
}
