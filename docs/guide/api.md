# APIs and OAuth

[Guide](README.md) · [日本語](api.ja.md)

How a source gets its token, how `kurama api` sends a request, and how a request to an
AWS API is signed.

`kurama login <source>` runs the source's grant and stores the token in the
login keychain under the service `kurama-token`. Each grant works
differently:

- `authorization_code` opens the browser and waits up to 5 minutes for the
  redirect on `127.0.0.1` (with PKCE).
- `device_code` shows a code and polls until you approve it.
- `client_credentials` needs no person and works without a terminal.

A source whose `client_secret` is `keychain://<source>` asks for the client secret
before its grant, once, and keeps it when the grant worked. `--force` runs the grant
again and asks for a new client secret first; press Enter alone to keep the current one.
The question says which hosts get the secret, or which `issuer` names them.

A stored token is reused while it is valid, and refreshed when a refresh
token came with it, so `login` usually has nothing to do. Without a
terminal, a grant that needs a person stops with exit code 3 and
`hint: run \`kurama login <source>\` in a terminal`. A refresh asks for a new
login only when the server says that it refreshes this token no more;
`client_credentials` gets a new token by itself after any answer without one.
After any other answer the run stops and the stored token stays: with
`OAUTH_REJECTED` (exit code 4) and a hint when the server is busy (try again
later), does not accept the client secret, or refuses for another reason
(`kurama login <source> --force` gets a new token), and with `OAUTH_FAILED` (exit
code 1) when it does not answer as an authorization server does.

A stored token belongs to the configuration that got it: the `issuer` (or
`token_url`), `client_id`, `grant_type` and `scopes` of its `[auth.*]`
section. After one of them is edited, the stored token is neither sent nor
refreshed. A `client_credentials` source gets a new token on the next call;
the other grants ask for `kurama login <source>`. The old entry stays in the
keychain until the new token replaces it or `kurama logout <source>` removes
it.

`kurama api <API> <TARGET>` sends one request to `base_url` with the source's
bearer token. `TARGET` is a path (`/user`), a URL on the origin of
`base_url`, or `METHOD /path`. The token never goes to another host. `-X`,
`-H` and `-d` work like curl, and `-d` also takes `@file`, or `@-` for
stdin. `Accept` defaults to `application/json`, and so does `Content-Type`
when `-d` is given.

The response body goes to stdout. On a terminal, a JSON body is indented
for reading, keeping the values, key order and number notation the server
sent, and control characters in any answer are written out, such as `\u001b`.
In a pipe or a file you get the exact bytes, with nothing added (`--json` ends them with a newline).
`--json` prints the body as JSON, a text as a string, also of an HTTP error, and
errors as JSON.
`--include` (`-i`) prints `{"status", "headers", "body"}` instead of the body, and
implies `--json`. `--jq` runs a jq filter on the body, or on all three with
`--include`; the filter runs through [jaq](https://github.com/01mf02/jaq). Every command with
`--json` takes `--jq`, which implies it: each result is a line, a string raw,
and `@tsv` and `@csv` work. A body that is not JSON does not fit a filter, and an empty one has no result. A string with line breaks keeps them; `tojson` writes it on one line. A filter that does not parse is refused before
anything is sent, and a result that is no JSON, such as an object with a number as its
key, is an error, as in jq. So is a filter that recurses too deep or takes more
than 5 seconds: it runs in a process of its own, and the call it is for is reported and
recorded all the same.

A 401 on a bearer token fetches a new token and retries once. A status
outside 2xx is `error[API_HTTP_ERROR]` with exit code 4. With
`--json` or `--jq`, a failure of any command is
reported as one JSON error document on stderr instead of the `error[CODE]`
and `hint:` lines. It has the fields `code`, `category`, `exit_code`,
`message`, `hint`, `retry` and `next_actions`. What the API answered to a call that failed is on stdout with `--json` or
`--include`. Otherwise the hint says how to see it.

`--output PATH` (`-o`) writes a 2xx body to PATH, byte for byte, and leaves
stdout empty. The body goes to a temporary file in the same directory, which
is renamed over PATH only once the whole body is written. An HTTP error, a
timeout or a lost connection therefore leaves an existing file untouched.
PATH is replaced, not written through: a symlink or hard link there is not
followed, and the new file has mode 600. A read-only file or a directory at
PATH is refused before the request is sent. `--output -` means stdout.
Other rules:

- `--output PATH` with `--include` or `--jq` is refused (`API_ARGUMENT_INVALID`,
  exit 2), except in a dry run, which writes nothing and lists the write in
  its plan.
- The body is written as it arrives, so its size is only limited by
  `--max-bytes` or `max_response_bytes`, where you set one. `--timeout` is then
  the longest pause, not the whole download. A GraphQL answer is read first and
  has the limits of a printed one.
- A file that cannot be written is `error[API_OUTPUT_FAILED]` (exit 1).

`--pages N` fetches up to N pages instead of one. It follows the `Link`
header's `rel="next"`, or, with `--cursor PATH=PARAM`, takes the value at
PATH in the JSON body and sends it as the query parameter PARAM. The answer
is one JSON array: the items where each page is an array, otherwise the pages
themselves. `--jq` runs once, on that array: `length` counts the items, or the
pages where they are objects, whose items are `.[].items[]`. The last line on
stderr says which the list has and why paging stopped:

- `limit`: N pages were fetched. Continuation URLs are withheld and `pages.next` is null.
- `last`: a page named no next page.
- `no_next`: the first page named no next page. It is all there is, or the API pages
  in another way, which `--cursor` names.
- `repeated`: the next page is one already fetched. It was the last one, or the API
  does not read PARAM and its first page is there twice.
- `refused`: the next page is off the API's origin, or the `[agent]` rules
  refuse its path to an agent.

With `--json` / `--jq` that line is a JSON document. kurama does not read
flags such as `has_more`, so an API that keeps its cursor on the last page
costs one extra request. `--pages` takes a GET only and cannot be combined
with `--output`. A page that fails reports the same error a single request
would, prefixed with `page N:`; the pages before it are printed, and with `--include`
and no `--jq` the envelope of the answer that failed. One that is not
JSON is `API_PAGE_UNUSABLE` (exit 1). Together the
pages have the limit of one response, `max_response_bytes`.

`--dry-run` and `-v` show the method, origin, header count and body size.
Paths, queries, header values and payloads stay out of these diagnostics.
A dry run calls no credential source and sends no API request. It can still
load a public API description. `--dry-run --json` reports the auth mode,
description source and planned effects, with a redacted target and an
origin-only request URL. See [sharing diagnostics](../../SECURITY.md#sharing-diagnostics).

A response longer than `max_response_bytes` of the `[api.*]`, 256 MiB when it
is not set (no limit with `--output PATH`), ends the call with
`API_RESPONSE_TOO_LONG` (exit 1): nothing of it goes to stdout, and the file of
`--output` stays as it was. The API has carried the request out by then, so do
not repeat a write. `--max-bytes BYTES` sets another limit for one call. A body
that is printed is held in memory, and `--json`, `--jq` and `--pages` take
several times its size. An error status keeps its own code, `API_HTTP_ERROR`, with
nothing on stdout. The limit also covers a description fetched from a URL,
where a cached copy is used in its place with a warning.

The remaining options are `--timeout` (default 60 seconds), `-v` and `-k`.
Use HTTPS with a trusted certificate for APIs with `auth` (including an
implicit same-name source), `aws_profile` or a recognized credential header.
The same rule covers authenticated descriptions and every page. Plain HTTP
is allowed for these calls only on loopback, including `localhost`.
`-k` / `--insecure` is for anonymous calls only, and a description that such a
run fetches is not kept. Anonymous endpoints may
still use HTTP. `-v` also prints one line each time a secret is
read from its store, never the value, for example
`< secret read: ssm:GetParameter <id> (<region>)`,
`secretsmanager:GetSecretValue ...` or
`op item get <item> --vault <vault>`. A secret already read in the same
process prints nothing. `kurama token`, `env`, `exec` and `login` take the
same `-v` for the secrets of an `[auth.*]` source; `exec` prints the lines
before the command starts.

No token of an `[auth.*]` source touches a file. Parallel `kurama api` calls on
the same source share one refresh through a lock under `~/.cache/kurama/locks/`.

## AWS APIs (SigV4)

An `[api.*]` with `aws_profile` instead of `auth` is signed with SigV4. The
profile is resolved the same way as for `kurama env <profile>` (MFA session
cache, 1Password TOTP, AssumeRole). The request gets `Authorization`,
`x-amz-date` and `x-amz-security-token` headers and is sent once; a
rejection is reported as is, with exit code 4. This covers API Gateway with
IAM authorization, Lambda function URLs, OpenSearch, AppSync and any other
service endpoint. S3 and OpenSearch Serverless requests also get
`x-amz-content-sha256`.

The service name and region are taken from the first of these that has
them:

1. `--service` / `--region` on the command line.
2. `service` / `region` in the `[api.*]` profile.
3. The host: `<id>.execute-api.<region>.amazonaws.com`,
   `<id>.lambda-url.<region>.on.aws`, `<domain>.<region>.es.amazonaws.com`,
   `<service>.<region>.amazonaws.com`, and so on.
4. For the region only, the AWS profile's region.

Global `.amazonaws.com` endpoints use `us-east-1`. The common dualstack,
FIPS (`-fips`) and VPC endpoint forms are recognized. Other aliases and
signing names, including partition-global GovCloud aliases, need explicit
`service` / `region` settings. A custom domain needs `service`; its region
can still come from the AWS profile. If either is still missing, kurama
stops with `error[API_SIGNING_TARGET_REQUIRED]` (exit code 2) before any STS
call.

`--dry-run` uses placeholder keys. To see the resolved service and region,
read `auth` in `--dry-run --json`. The signature and session token stay private.

```bash
kurama api apigw-dev /items --jq '.[].id'
kurama api apigw-dev "POST /items" -d '{"name":"x"}'
kurama api custom-domain /items --service execute-api --region ap-northeast-1
```
