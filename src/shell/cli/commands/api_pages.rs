//! `kurama api --pages N`: up to N requests, each through `ApiRuntime::call`,
//! each page one line on stdout as it arrives, and why paging stopped as the
//! last line on stderr.
//!
//! A page's line is its body as JSON (a body that is not JSON is a JSON
//! string, as in the envelope), its `--json` envelope, or its `--jq` results.
//! The stop report is `# pages: ...` text, or with `--json` / `--jq` one JSON
//! document `{"schema_version": 1, "pages": {"fetched", "limit", "stopped",
//! "next", "detail"}}`. A page that fails ends the run with the error of a
//! single request, its message starting `page N:`, in place of the report:
//! every line already on stdout is a page that was fetched whole.

use anyhow::{Context, Result};
use serde_json::json;

use super::api::{fitted, result_lines, send_request};
use super::api_command::{ApiOutputOptions, ApiPages};
use super::api_target::TargetRequest;
use crate::adapters::config::ApiProfile;
use crate::console::progress;
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::api_pages::{NextPage, PageStyle, StopReason, next_page};
use crate::domain::functions::api_request::response_envelope;
use crate::domain::functions::terminal_text::safe_text;
use crate::ports::HttpResponse;
use crate::shell::agent_policy::check_api_request;
use crate::shell::api_runtime::ApiRuntime;
use crate::stdout::{is_closed, print_lines};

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
    let mut request = call.request;
    let first_url = request.url.clone();
    let mut requested = vec![first_url.clone()];
    let mut fetched = 0;
    loop {
        let page = fetched + 1;
        let response = send_request(runtime, api, options.verbose, request.clone())
            .await
            .with_context(|| format!("page {page}"))?;
        let printed = print_page(&fitted(&response, options), options);
        if !response.is_success() {
            let mut error = runtime.http_error(api, &response);
            if page == 1 && call.route.is_none() {
                error = error.of_typed_path(api);
            }
            return Err(anyhow::Error::from(error).context(format!("page {page}")));
        }
        printed.with_context(|| format!("page {page}"))?;
        if is_closed() {
            // `| head`: nobody reads the next page.
            return Ok(());
        }
        fetched = page;
        let next = next_page(&pages.style, &first_url, &request.url, &response, page == 1);
        let (stopped, detail) = match next {
            // A server that ignores the cursor (a PARAM it does not know)
            // or echoes it back would answer the same page up to the limit.
            NextPage::Url(url) if requested.contains(&url) => (
                StopReason::Unsupported,
                Some("the next page is one already fetched".to_owned()),
            ),
            NextPage::Url(url) if fetched < pages.limit => {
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
            NextPage::Unsupported(reason) => (StopReason::Unsupported, Some(reason)),
            NextPage::Refused(reason) => (StopReason::Refused, Some(reason)),
        };
        let report = StopReport {
            fetched,
            limit: pages.limit,
            stopped,
            detail,
        };
        if options.wants_json() {
            // Written past the console: a JSON run silences progress lines,
            // and this one is the run's answer about the pages.
            eprintln!("{}", safe_text(&report.to_json().to_string()));
        } else {
            progress!("{}", report.to_text());
        }
        return Ok(());
    }
}

/// One page on stdout. A status outside 2xx prints only its `--json`
/// envelope, as a single request does.
fn print_page(response: &HttpResponse, options: &ApiOutputOptions) -> Result<()> {
    if !response.is_success() && !options.json {
        return Ok(());
    }
    let lines = match result_lines(response, options)? {
        Some(lines) => lines,
        None => vec![response_envelope(response)["body"].to_string()],
    };
    print_lines(lines);
    Ok(())
}

/// Why paging stopped after `fetched` pages.
#[derive(Debug, PartialEq, Eq)]
struct StopReport {
    fetched: u32,
    limit: u32,
    stopped: StopReason,
    /// With `unsupported` and `refused`: what the response lacked, or why
    /// the page it named is not requested.
    detail: Option<String>,
}

impl StopReport {
    fn to_json(&self) -> serde_json::Value {
        json!({
            "schema_version": SCHEMA_VERSION,
            "pages": {
                "fetched": self.fetched,
                "limit": self.limit,
                "stopped": self.stopped.as_str(),
                // A continuation URL can hold a signed cursor.
                "next": null,
                "detail": self.detail,
            },
        })
    }

    fn to_text(&self) -> String {
        let count = format!("# pages: {} fetched (--pages {})", self.fetched, self.limit);
        match (self.stopped, &self.detail) {
            (StopReason::Limit, _) => {
                format!("{count}; stopped: limit, a next page was named")
            }
            (StopReason::NoNext, Some(detail)) => {
                format!("{count}; stopped: no_next, {detail}")
            }
            (StopReason::Unsupported, Some(detail)) => {
                format!("{count}; stopped: unsupported, more pages cannot be told: {detail}")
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
            stopped,
            detail: detail.map(str::to_string),
        }
    }

    #[test]
    fn the_stop_report_explains_the_stop_without_a_continuation_url() {
        assert_eq!(
            report(StopReason::Limit, None).to_json(),
            json!({"schema_version": 1, "pages": {
                "fetched": 2, "limit": 2, "stopped": "limit",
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
            report(StopReason::Unsupported, Some("not JSON")).to_text(),
            "# pages: 2 fetched (--pages 2); stopped: unsupported, more pages cannot be told: not JSON"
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
