# OpenAPI flow

How an API description is loaded, cached, revalidated and normalized into an `ApiSpec`.

OpenAPI flow: `[api.*] openapi` (a URL or an absolute file) is loaded by
`src/shell/spec_loader.rs`: a file is read as is; a URL is fetched through
`ApiRuntime` (with the API's credential when `openapi_auth`, which the
config restricts to the origin of `base_url`, and with the `headers` of the API
on that origin), cached in the part of `~/.cache/kurama/openapi/` that
`ApiDescription::cache_owner` names (below), reused for `[openapi] revalidate_after` seconds
(default 3600; 0 checks every time), then revalidated with `ETag` /
`Last-Modified`. A 304 restarts the interval by updating only the matching
generation's metadata. Short per-entry write locks prevent an older 304
from replacing a newer fetch; reads and completion do not create locks.
An expired cached copy is used
with a warning when the server is unreachable, answers 5xx or sends more than
`max_response_bytes`. `--refresh-spec` ignores
the interval; files are always reread. Local-file reads,
home/cache paths and byte parsing/normalization live in `adapters/openapi`,
with no HTTP client or credential dependency. The document is
normalized into an `ApiSpec` (`src/domain/types/api_spec.rs`) by the
format its key names (`SpecFormat`): `openapi` by `functions/openapi.rs`,
`discovery` (a Google Discovery Document, loaded the same way) by
`functions/discovery.rs`, which rewrites it as OpenAPI 3 first,
`graphql` (an endpoint path, introspected by a POST with the API's
credential, or a `graphql_schema` file) by `functions/graphql.rs`; the
`ApiSpec` is what
`--ops`, `--describe`, operation targets with `-P` and the explorer TUI
read. A schema is expanded to `SHAPE.depth` levels; one that has more than
`SHAPE.nodes` schemas then is read again with a level less, until it fits
(`Document::read_within_bounds`), so it is cut at one level everywhere and in
the same places each time. The files: `cargo xtask map api-explorer`.

Whose copy it is: `ApiToml::typed` gives a description that is fetched with a
credential its `account` (`AuthToml::account`, the `[auth.*]` section without
its `client_secret`, or the name of the `aws_profile`), and that value alone
says that one is sent. The `headers` of the API go with it on the origin of
`base_url`, its `Accept` preferred to any other type a description can have.
`SpecCache::new` takes both as one text (`ApiDescription::cache_owner`), so every
reader, the offline ones too (completion, the palette, `config check`), sees that
directory and nothing else; without an account and headers it is `public/`,
whatever the format. Without an account a dry run fetches the description. A copy at the root of the cache is from before
this: it is not read, and storing a copy of the same URL deletes it. An account
is what the kurama configuration says, by name and reference, no more: after a
login to the same source as somebody else, another `role_arn` under the same
profile name in `~/.aws/config`, or another `OP_SERVICE_ACCOUNT_TOKEN` behind
the same `op://` reference, the copy that is there is read. Telling them apart
takes the secret; `--refresh-spec` fetches it again.

`kurama api <PATH>` opens a description file without a section
(`src/shell/cli/commands/api_source.rs`, `resolve_api`): a section's name wins,
then a value with a `/` or a description's extension is a path, the rule
`kurama db` has. The path becomes an `ApiProfile` with nothing to authenticate
with and no headers (`ApiProfile::of_file`), so everything after it is the code
a section runs. What differs is one enum, `BaseUrl`: `Configured` (a section),
`Given` (`--base-url`) or `OfDescription`, the first absolute http(s) server URL
of the file (`functions/openapi_servers.rs`: variables take their defaults,
relative URLs and URLs with a user name are skipped, and Swagger 2.0 prefers
https). `request_base_url` fails with `BaseUrlRequired` when there is none, and
`check_sender` refuses an agent's request (`SectionRequired`) before the file is
read or anything is sent; both are `API_ARGUMENT_INVALID`. The format is told by
the content (`SpecFormat::ByContent`). The explorer writes no history for a
path: a file has no name that is its own, and what was sent is listed until it
is closed.
