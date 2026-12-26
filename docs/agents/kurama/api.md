## `kurama api`

`kurama api <API> <TARGET>` with `TARGET` = `/path` (under `base_url`), a
URL on the origin of `base_url` (another host is `API_ARGUMENT_INVALID`: the
bearer token never leaves the API), `METHOD /path`, or an operation of the
API's OpenAPI description (an `operationId` such as `issues/create`, or
`METHOD /path/{param}` with the path template). Options: `-X METHOD`,
`-H "Name: value"` (repeatable), `-d DATA` (`@file`, `@-` for stdin; makes
the default method POST), `-P name=value` (repeatable; an operation's path,
query or header parameter, placed where the description says), `--json`,
`--include` (`-i`),
`--jq FILTER`, `-o` / `--output PATH`, `--pages N`, `--cursor PATH=PARAM`,
`--shape`, `--sample N`, `--dry-run`, `-v`, `-k` (anonymous calls only),
`--timeout SECONDS` (60), `--max-bytes BYTES` (`max_response_bytes` of the
`[api.*]`, else 256 MiB, or no limit with `--output PATH`): a longer 2xx response is `API_RESPONSE_TOO_LONG`
(exit 1) with nothing on stdout, after the API carried the request out -- narrow
the request or raise the limit, and do not repeat a write. A longer error
response is `API_HTTP_ERROR` with nothing on stdout. Use verified HTTPS for authenticated APIs,
descriptions and pagination. HTTP is allowed for credentials only on loopback.
`-v` also prints one `< secret read: ...` line on stderr each time a secret
is read from its store -- `ssm:GetParameter <id> (<region>)`,
`secretsmanager:GetSecretValue <id> (<region>)` or `op item get <item> --vault <vault>`, never
the value. A secret the process already read prints nothing, and
`--dry-run` reads none. `token`, `env`, `exec` and `login` take the same
`-v` for the secrets of an `[auth.*]` source; `exec` prints the lines before
the command starts.

The description is `openapi` under `[api.<name>]` (a URL, cached under
`~/.cache/kurama/openapi/` and reused without a request for
`[openapi] revalidate_after` seconds, default `3600`, integer seconds only;
`0` checks on every use). After that interval, `ETag` / `Last-Modified`
revalidate the copy, and a 304 starts a new interval. An expired cached copy
is used with a `# warning:` line when the server is unreachable or sends a
document longer than the limit.
`--refresh-spec` ignores the interval, and `-v` prints the source and cache
timestamp. Local JSON / YAML files, absolute or under `~`, are always reread.
YAML is read with the types of JSON: `NO`, `on`, `0123` and `1_000` are texts.
A copy fetched with a credential (`openapi_auth`, `graphql`) belongs to the
`[auth.*]` section as config.toml has it, or to the name of the AWS profile. What
changes behind them (a `role_arn`, a login, the value of a secret reference) is
not seen: run `--refresh-spec` then. A public description has one copy for all
(one per set of `headers` on the origin of `base_url`).

`<API>` is an `[api.<name>]` section, or a path to a description file: a value
that names no section and has a `/` or ends in `.json`, `.yaml` or `.yml`
(`kurama api ./openapi.yaml --ops --json`). The file is OpenAPI, Swagger or a
Google Discovery Document. It needs no configuration, and `--ops`,
`--describe`, `--schema` and `--dry-run` work on it. An agent's run reads it and never sends
a request to it: that is `API_ARGUMENT_INVALID` (exit 2) before anything is
sent, and `--confirm` does not change it. Name the `[api.*]` section, whose
`[agent]` policy applies, or ask a person to add one. A person's request goes
to the description's first absolute server URL, or to `--base-url URL`, and
carries no configured credential or header; without either URL it is
`API_ARGUMENT_INVALID`. `--base-url` with a section is refused.

A Google API describes itself with a Discovery Document instead:
`discovery = "<URL or file>"` in place of `openapi` (both on one API is
`CONFIG_INVALID`), read, cached and revalidated the same way. Each method is
an operation named by its Discovery id (`sheets.spreadsheets.get`), its path
is relative to `rootUrl + servicePath` -- the `base_url` to set
(`https://sheets.googleapis.com`) -- and a `{+name}` parameter is sent with
its `/` and `!` as they are. Several methods can have one path template
(`GET /v2/{+name}` in the newer APIs): name the one you want by its id. The
document-level parameters (`fields`, `alt`) are not an operation's `-P`: put
them in the query of a plain path
(`kurama api sheets '/v4/spreadsheets/<id>?fields=properties.title'`).
A GraphQL API names its endpoint instead: `graphql = "/graphql"` (the path
under `base_url`; exclusive with `openapi` and `discovery`). Its schema is
introspected -- one POST of the introspection query, with the API's
credential when it has one -- and cached like a description (a POST has no validators, so an
expired copy is introspected again). Every field of the Query and Mutation
types is an operation `query.<field>` / `mutation.<field>`, `POST
<endpoint>`; `--describe` gives its arguments as the `request_body` (the
variables object: `GraphQL variables: input: IssueCreateInput!`, a
`skeleton` with the input type's non-null fields, the rest `optional`) and
its return type as the `response` (object types two levels deep).
An operation id as TARGET calls the field: kurama writes the query
document (`query($first: Int) { issues(first: $first) { nodes { id } } }`)
and POSTs `{"query", "variables"}` to the endpoint. `-d` is the variables
object and each `-P name=value` one variable over it, typed by the
argument's GraphQL type (`-P first=3` is the number 3, `-P input='{...}'`
the object), and a second one for a list more of its items, for any other argument
`API_ARGUMENT_INVALID`. A number is sent with the digits it is written with. A
non-null argument without a value is `error[API_PARAMETER_MISSING]` before
anything is sent. `--select 'nodes { id title }'` is the selection set; without
it the scalar and enum fields of the return type are selected, except the ones
with a required argument, and a type with none is `API_ARGUMENT_INVALID` naming
its fields with the arguments they need (`--select 'price(currency: "EUR")'`). An answer with `errors` is `error[API_GRAPHQL_ERROR]` (exit 4),
whatever the status; with `--json` the answer, `data` included, is printed first. `--dry-run`
prints how long the body is (`> body (73 bytes)`), but not the document or the
variables in it. A mutation is sent only
when its `mutation.<field>` is the TARGET, and under the `[agent]` policy
every GraphQL call is a POST to the endpoint. `kurama api <name> POST
/graphql -d '{"query":"..."}'` (or `/graphql -d ...`) still sends a body as
it is. A server that
refuses introspection is `error[API_INTROSPECTION_REFUSED]` (exit 4): save
an introspection result (JSON with `__schema`) and name it with
`graphql_schema = "<file>"` next to `graphql`; it is read without a request.
`--ops [QUERY] --json` lists `{id, method, path, summary, tags, scopes,
deprecated}` for the operations matching QUERY (id, method, path, summary
or tag; every operation without QUERY).

`--describe` and `--schema` are flags: the operation is the TARGET, as in a call, and is
not called. Put one of them on the command that calls it, `-P`, `-X`, `-d` and `--confirm`
included, and the call is not sent, so an agent's run may do it where it may not make the
call. The description is loaded as for `--ops`, which can take the API's credential
(`openapi_auth`, `graphql`). A bare `/path` is the operation that command calls: of GET, of
`-X`, or of POST with `-d`; what follows its `?` is left out. The endpoint of a GraphQL API
is no operation. `--describe` without an operation, `--skill` with one, and an option about
the answer of a call (`-o`, `--include`, `--shape`, `--sample`, `--pages`, `--select`)
beside any of the three are refused (exit 2).

`kurama api <API> <OP> --describe --json` returns
the parameters (`name`, `in`, `type` = the schema type, `required`, `enum`,
empty where it is only that of one of several alternatives, `default`, and
`example_value`, the JSON to type for an object or a list, `null` where the value is
plain text or JSON cannot be sent), the `request_body` with its `content_type`, a `skeleton`
holding the required properties only (seeded with the document's example,
default or first enum value: replace them) and `optional`, the paths of the
properties the skeleton leaves out (`labels`, `reviewer.email`,
`assignees[].role`; add the ones you need yourself), the `scopes`, what is
`unsupported`, and an `example_command` to run. `response` is null when the
selected response has no schema; otherwise it contains `status`,
`content_type`, `description` and `shape` (all properties, including optional
ones, with scalar types at the leaves). Selection is `200`, `201`, the first
other 2xx, then `default`; `application/json` wins over other media types.
References stop at depth six, or at the first level above it where a schema has
no more than 5000 parts, and cycles become `{}`; `oneOf` / `anyOf`
keep only the first branch, except that branches which only name values
(`const`, `enum`) are one enum of them all. `--jq` applies to
either JSON document. `--refresh-spec` fetches the description again
(alone, or with `--ops` / `--describe` / `--schema` / a TARGET).

A `-P` value is checked against the type and the enum of its parameter (an integer may
have any length), but not where the parameter takes one of several types (`oneOf`, `anyOf`, a type array):
`-P workflow_id=ci.yml` is sent though the first alternative is an integer. A type
or `null` is no such choice, and `null` is right there. Each item of a list is checked
against the enum of the items. `-P status=new,old` is two items only where the
description joins them with commas (`form` without `explode`); elsewhere it is one, and
`-P 'status=["new","old"]'` is right everywhere in the query.
Each `-P` of one name goes to the next parameter of that name without a value, the
required ones first and then in the order `--describe` lists them, those of the path
first: with an `id` in the path and one in the query, `-P id=1 -P id=2` fills both,
and an error says which one has no value (`-P id=<value> (query)`). Only a query
parameter takes more values than one; a second one for the path or a header is
`API_ARGUMENT_INVALID`.
An object for a query parameter is typed as JSON and sent in the `style` of the
parameter: `-P 'created={"gte":1}'` is `created[gte]=1` for `deepObject`, `gte=1` for
`form`, the default, and `created=gte,1` for `form` without `explode`. A list is
written the same way: `-P 'tags=["a","b"]'` is `tags=a&tags=b`, without `explode`
`tags=a,b`, and for `deepObject`, which has no form for a list in OpenAPI,
`tags[]=a&tags[]=b`, as Stripe and other servers with that style read it; a name that
has the `[]` already (`expand[]`) gets no second one.
`-P tags=a -P tags=b` is the same list. The values are sent as they are spelled
(`1.10`, a number of any length). Each is a string, a number or a boolean; anything else is
`API_ARGUMENT_INVALID`, and so is a key given twice and an empty object or list, which
would leave the parameter out. To send such a query anyway, write it yourself, JSON
included: the hint has the call, `kurama api <name> 'GET /items/7?sort=<value>'`, with
the path values that were given and the name the pair has in the query.
JSON is sent as it is typed where the description does not say object or array: for a
parameter with a `content`, with no schema or type, or with a `$ref` outside the
document, in the query, the path and a header. An object for a list of strings is one of
its items. A list for the path or a header is plain text, `-P ids=1,2`; JSON is refused
there.
An operation whose body is `application/x-www-form-urlencoded` takes the same JSON object
as every other: `-d '{"amount": 100, "metadata": {"order": 1}, "tags": ["a", "b"]}'` is
sent as `amount=100&metadata[order]=1&tags=a&tags=b` (encoded), in the styles of the
`encoding` of the description where it has them (`tags[]=a` for `deepObject`). A member
that is `null` is the empty value, and an empty list or object is refused, as a form has
no pair for it. A body that does not begin with `{` is sent as you typed it
(`-d 'amount=100'`), and so is JSON with `-H 'Content-Type: application/json'`.
`--dry-run` says `a form`.

A `multipart/...` body is sent as `-d` gives it, its parts and their boundary lines
included, so name the boundary: `-H 'Content-Type: multipart/form-data; boundary=x'`,
as the `example_command` does. Without one it is `API_ARGUMENT_INVALID` and nothing is
sent.
A path with a query of its own (`/search?kind=a`) keeps it before the parameters, and
what a path has after `#` (`/#Action=ListUsers`) is not sent. A `{name}` in that query is
the query parameter of that name, where there is one.
A header parameter named `Authorization`, `Accept`, `Content-Type` or `Host` is not
listed and takes no `-P`: the credential of the section, `-H`, the body and the URL set
these.

`kurama api <API> [OP] --schema` prints the contract to build calls from: one JSON document
on one line (whatever the terminal), for every operation or for OP. It
loads the description the way `--ops` does and calls no operation of the
API. Keys: `schema_version` (2; raised when a key changes meaning or goes
away), `api` (`name`, `base_url`), `description` (`title`, `version`,
`description`, `server`, and `source`: `kind` = `file` with `path`, or
`fetched` / `cached` / `validated` / `stale` with the origin of its `url` and, for the cache,
`fetched_at`), `options` (every option of `kurama api`: `name`, `short`,
`value`, `repeatable`, `help`, read from the parser itself), `operations`
and `warnings`. Each operation carries what `--describe` does plus whole
JSON Schemas instead of the skeleton and shape: each parameter's `schema`
and `example_value`, `request_body.schema` and `response.schema` (`type` -- an array such as
`["string", "null"]` for a 3.1 type array, a 3.0 `nullable` or an `anyOf` of a
schema and `null` --, `enum`, which has one value for a `const` and those of all
alternatives where they are nothing but values, `default`,
`example`, `items`, `additionalProperties`, `properties` with `{}` for a name the
document only requires, `required`, every other keyword that limits a value as the
document writes it, such as `format`, `pattern`, `maxLength` and `minimum`, and
`$ref` for a reference outside the document), and `limitations`: every place the
reduction left something out, with `at` a JSON pointer into the operation and
`kind` one of `first_alternative_only` (`keyword`, `alternatives`, and the `types`
of the ones left out, `any` for one that names none), `cycle` (`ref`),
`depth_bound`, `unresolved_ref` (`ref`), `keyword_not_read` (`keyword`: one that
points into the document by a `$ref`, or that two parts have with rules no one
schema says, such as two patterns), `other_content_types` (media types whose
schema is not read) and `unsupported_parameter` (`detail`; a call is refused). The
parts of an `allOf`, and what stands beside a `$ref` or a combinator, are one
schema with the tighter rule of each. An empty `limitations` means the schemas
have every rule the document gives for a value. kurama checks the
type and the enum of a `-P` value; the API holds it to the rest. `--jq`
applies to the document; `--json` changes nothing. For a description file
`api.name` is the path, and `api.base_url` is `null` when the file names no
absolute server URL and `--base-url` is not given.

`--skill` prints an Agent Skill for the profile (a section, not a description
file) on stdout: one `SKILL.md`,
written from the same contract `--schema` prints (no second reading of the
description), and nothing else -- no operation is called. It holds a
frontmatter with `name: kurama-api-<name>` and a one-line double-quoted
`description` without `<` / `>`. The `name` is the profile name when it
is already lowercase letters, digits and single hyphens; otherwise it is
reduced to them, `claude` / `anthropic` are replaced, it is cut to 64
characters, and an eight-digit hash of the profile name is appended, so
two profiles never share a name,
then the profile (base URL; how it authenticates, by source and header
name or AWS profile only, never a reference or a value; whether the
description is a file or a URL), the steps to find, read, preview
(`--dry-run --json`) and call an operation and how to read a failure (the
JSON error document's `code`, `category`, `retry`, `next_actions`; the exit
codes), every option of `kurama api` from the parser, and the operations.
Up to 25 operations each get their description (behind `About:`), their
parameters (location, type, up to five enum values, default), body,
response, scopes, limitation count and an example command that uses a
parameter's first enum value or default where it has one; above that, the tags with their
counts and one line per operation, at most 200 lines, then how many more
`--ops QUERY` finds. Description text is put on one line, stripped of
control characters and cut (160 characters a line, 800 for the API's own
description), and no line starts with it, so it cannot end the
frontmatter, open a fence, an HTML comment or a heading. The same
description and configuration give the same bytes, wherever the
description was read from. It loads the description the way `--schema`
does: a file is read and nothing else; a URL is read from the cache within
`[openapi] revalidate_after`, otherwise fetched or revalidated -- with the
API's credential when `openapi_auth` is set, which is the only way it can
start a credential source. `--refresh-spec` is the explicit fetch.
`--skill` refuses a TARGET, `--ops`, `--describe`, `--schema`, `--json`,
`--jq` and `--output`. To install it, name the directory after the
printed `name` (a loader requires the two to match):

```sh
skill="$(kurama api <API> --skill)" &&
dir=~/.claude/skills/"$(printf '%s\n' "$skill" | sed -n 's/^name: //p' | head -n 1)" &&
mkdir -p "$dir" && printf '%s\n' "$skill" > "$dir/SKILL.md"
```

and again after the description changes.

- stdout is the response body. `--json` prints it as one JSON document, also of
  a call that failed: JSON is what the server wrote, and any other body is a string.
  An error is a JSON document on stderr. With
  `--jq` it is one line per result (strings raw, other values compact JSON), and
  `--json` beside it changes nothing. A body that is not JSON is `JQ_ERROR` there,
  and an empty one, such as of a DELETE, has no result. `--include` prints one line
  `{"status": 200, "headers": {...}, "body": <JSON or string>}` in place of the
  body, also of an HTTP error, implies `--json`, and is what `--jq` then filters:
  `--include --jq '.headers.etag'`. Header names are lowercase
  and a repeated header is joined with `, `, except `set-cookie`, which is
  always an array with one string per cookie (`.headers["set-cookie"][0]`).
- On a terminal a JSON body is laid out over several lines (two-space
  indentation) for the person reading it: only the whitespace between tokens
  changes, so the values, the key order and the number notation stay the
  server's. A control character in any answer is written out as JSON does
  (`\u001b`). A pipe or a file gets the server's bytes exactly, with nothing
  added (not even a final newline, which `--json` adds); a terminal gets a final newline. A
  agent's run gets the pipe's bytes on a terminal too.
- `--include` and `--jq` print the same results wherever they run. `--jq` on the
  body and `--json` print a number with the digits the server wrote. The `--include` envelope
  is built from the parsed body: `10.00` comes
  back as `10.0`. Integers up to 64 bits (ids included) are exact; one beyond
  that becomes a double and loses digits, and a number outside a double's
  range makes the whole body a string in the envelope. Read an exact decimal
  without `--include`.
- `--output PATH` writes a 2xx body to PATH byte for byte (binary, an
  empty body, the server's number notation and duplicate keys included) and
  prints nothing on stdout. The bytes go to a temporary file in PATH's
  directory that is renamed over PATH once all of them are written, so PATH
  is either what it was or the whole body. PATH is replaced, not written
  through: a symlink or a hard link at PATH is replaced by a new file (its
  target and the other links are left alone), and the old file's mode does
  not carry over -- the new file has mode 600. A status outside 2xx, a
  timeout or a failed connection writes nothing and keeps an existing file.
  The body is written as it arrives: its size is limited by `--max-bytes` or
  `max_response_bytes` only where one is set, and `--timeout` is the longest
  pause, not the whole download (a GraphQL answer is read first, with the
  limits of a printed one).
  There is no fsync, and a process killed (SIGKILL) during the write leaves a
  `.tmp` file beside PATH. A read-only file or a directory at PATH is
  `error[API_OUTPUT_FAILED]` (exit 1) before any request; a directory the
  file cannot be created in (missing, no write permission) is the same
  error after the request, with the path and the cause only. `--output -`
  is stdout, the same as leaving the option out, and combines with `--include`
  / `--jq`; an empty `--output` is a usage error.
  `--output PATH` with `--include` or `--jq` is `error[API_ARGUMENT_INVALID]`
  (exit 2) before anything is sent: the file takes the body, and the
  envelope or the filter results would have to go elsewhere. A dry run
  accepts them, because `--dry-run --json` prints the plan and writes no
  file; the plan lists the write as a `file_write` effect with
  `performed: false` and `when: "on_success"`. `--output` needs a TARGET.
- `--pages N` fetches up to N pages of a listing; without it a run is one
  request, whatever the response says about a next page. Each next page
  is found one way, named by the caller, never guessed from the
  description: the `Link` header's `rel="next"` (RFC 8288; a relative URL
  is resolved against the request), or with `--cursor PATH=PARAM` the value
  at PATH in the JSON body (dot-separated keys, a number for an array
  index, a leading `.` allowed: `meta.next_cursor`) sent as the query
  parameter PARAM of the first request, in place of any value it had (the
  rest of the query keeps the bytes it was written with). `--pages` takes
  a GET only: any other method, `-X` or the POST `-d` defaults to, is
  `error[API_ARGUMENT_INVALID]` (exit 2) before any request, in a dry run
  too, because each page repeats the request. Each
  later request is the first one with only its URL
  changed, sent through the same credential path: the bearer token (an
  `oauth` 401 still refreshes and retries once, per request), the header
  of a `token` source, or a SigV4 signature over that request. A next page
  off the origin of `base_url` is not requested. Requests are sequential.
  stdout gets one JSON array once the last page is there, each value in the
  text the server wrote: the items where every page is an array, otherwise the
  pages. A page without a body, or `null`, adds nothing. `--jq` runs once, on that array:
  `length` counts the items, or the pages where they are objects, whose items
  are `.[].items[]`. `--include` prints one envelope with the array as its `body`
  and the `status` and `headers` of the last page. The last stderr line says
  which of the two the array has (`list_of`: `items` or `pages`) and why
  paging stopped: with `--json` or `--jq` one JSON document
  `{"schema_version": 1, "pages": {"fetched", "limit", "list_of", "stopped", "next",
  "detail"}}` (without `-v`, the only thing on stderr), otherwise `# pages: 3 fetched
  (--pages 3); stopped: ...`. `stopped` is `limit` (N pages were fetched
  and the last page named one more). `next` is always null because a
  continuation URL may carry a credential. The other reasons are
  `last` (a response said there is no next page: a `Link` without `next`
  on any page, `null` or `""` at PATH, or a later page without the marker
  earlier ones carried; a separate flag such as `has_more` is not read, so
  an API that keeps the cursor on its last page, such as OpenAI's
  `last_id` beside `has_more: false`, costs one more GET whose empty page
  ends it, and `limit` can name a page that turns out empty),
  `no_next` (exit 0: the first page carried no `Link` header or nothing at
  PATH: it is the whole listing, or the API pages in another way, which
  `--cursor` names; where PARAM is a guess, compare the items of two pages, as
  an API that does not read it answers its first page again up to the limit),
  `repeated` (exit 0: the next page is one already
  requested: the API names its last cursor again at the end, or it does not
  read PARAM and its first page is in the list twice, which looks the same), or
  `refused` (exit 0: a next page was
  named and is not requested -- it is off the origin of `base_url`, not a
  URL, or the value at PATH is not a string or a number; `next` is null and
  `detail` says why). A page that fails ends the run as a single request
  would (`API_HTTP_ERROR` exit 4, a timeout `API_REQUEST_FAILED`, ...) with
  its message starting `page N:` and no stop report; stdout has the pages
  before it, with `--json` alone the answer of a first page that failed, and with `--include` and no `--jq` a second line, the envelope of the
  answer that failed. A 2xx page that is not JSON kurama can read is
  `API_PAGE_UNUSABLE` (exit 1) in the same way, with the place in its body. Together the pages are held to the limit of one response
  (`max_response_bytes`, `--max-bytes`), else `API_RESPONSE_TOO_LONG`.
  `--pages` needs a TARGET and refuses `--output` (a file
  holds one body); `--cursor` needs `--pages`. `--dry-run` sends nothing
  and adds `# up to N pages: ...` on stderr; its plan adds
  `"pages": {"limit", "follow": "link" | "cursor", "cursor": null |
  {"path", "param"}}` and, for N above 1, a second `api_request` effect
  with `when: "on_next_page"` for the up to N-1 requests that may follow.
- `--shape` and `--sample N` fit a large JSON body into a context; they
  change what is printed, never the request. `--shape` prints the type of
  every value and no value: `"string"`, `"number"`, `"boolean"`, `"null"`,
  an object with its keys, an array as `{"array": COUNT, "of": SHAPE}` (no
  `of` when empty) with its elements' shapes merged (an inner array's COUNT
  is then the total over the elements), and shapes that still differ as a
  JSON array of the alternatives. `--sample N` keeps the first N
  elements of every array at any depth and ends one it cut with
  `{"…": {"omitted": M}}`. A body that is not JSON has the shape `"string"`
  and is not sampled; an empty one stays empty. Both apply to the body before `--include` (whose status
  and headers stay the server's) and `--jq`, and with `--pages` to the one array,
  while the next page is still read from the body the server sent. They exclude
  each other and `--output`, which writes the server's bytes: either beside
  it is a usage error with exit code 2.
- A status outside 2xx is `error[API_HTTP_ERROR]: HTTP 404 Not Found` with exit code 4. `--json` prints what the API answered
  on stdout, and `--include` the envelope;
  with `--jq` alone, or none of them, stdout has nothing of it. Use `--json` or `--include` for a call that
  writes: sending it again to see why it failed can do it twice. With `--json`, stderr is the JSON error document with that code and
  `category: "remote"`. On an `oauth` source a 401 gets a new token and
  retries once. `OAUTH_REJECTED` means that the authorization server gave none, and the
  stored one is kept: call again later where `retry` is `read_only_retry`, as the server
  is busy, else a person does what the `hint` says. On a `token` source nothing was cached and reading the
  reference again would send the same value, so the 401 is the answer.
- `--dry-run` prints the request on stderr with `Authorization: Bearer ****`
  -- or `****` in the header a `kind = "token"` source names -- and sends no
  request to the API. A dry run of a TARGET starts no credential source: no
  token store, authorization server, 1Password or STS call. An operation
  target loads the description to build the request; a URL description is
  fetched (or read from the cache) as usual, but one behind `openapi_auth`
  is only read from the cache -- without a cached copy the dry run is
  `error[API_SPEC_UNAVAILABLE]` (exit 1), and the hint says to run `kurama
  api <name> --refresh-spec` without `--dry-run` first. `--ops`,
  `--describe`, `--schema` and the explorer ignore `--dry-run`.
- `--dry-run --json` prints the plan on stdout as one JSON document (and
  `--jq` filters it); stderr carries only the JSON error document, or with
  `-v` the human dry run too. The plan:
  `{"schema_version": 1, "dry_run": true, "api", "target", "request":
  {"method", "url", "headers": [{"name", "value", "masked"}], "body": null
  | {"bytes", "json", "form"}}, "auth", "description", "agent", "effects"}`. The target is
  redacted, the request URL is the origin, and every header value is masked.
  The body records only size and whether it is JSON or a form.
  `auth` is `{"mode": "none"}`, `{"mode": "bearer", "kind": "oauth" |
  "token", "source", "header"}` (the credential of an `[auth.*]` source in
  `header`; `grant_type` for `oauth`), `{"mode": "basic", "kind": "token",
  "source", "header"}` (a `username` source), `{"mode": "query", "kind":
  "token", "source", "query"}` (a `query` source) or `{"mode": "sigv4", "aws_profile", "service",
  "region"}`. `description` is `null` when the target needed
  none, else `{"source": {"kind": "file" | "fetched" | "cached" |
  "validated" | "stale" | "unchecked", ...}, "cache_hit", "network"}`,
  where `network` says whether this dry run reached the server for it.
  `agent` is what an agent's run of the same call is told, by the rules it
  is held to (`kurama agent rules`): `{"decision": "allowed" | "needs_confirm" | "refused",
  "reason"}`, `reason` where it is not allowed. It is a preview and lets nothing
  through, whether or not `--confirm` is given: on `needs_confirm` ask the person
  before you call. With `--pages` it is about the first page. With
  `description.source.kind` `unchecked` it goes by an old copy, and the run reads
  the description again: list it with `--ops --refresh-spec` first. Without
  `--json` the last line on stderr says it.
  `effects` lists `{"effect", "performed", "network", "when",
  "may_require_human", "detail"}`: `performed: true` is what the dry run
  did (`description_fetch`, `filesystem`); `performed: false` with `when:
  "always" | "if_needed" | "on_success" | "on_next_page"` is what the run would do (`api_request`,
  `description_fetch`, `token_store`, `authorization_server`, `browser`,
  `1password`, `keychain` (on Linux `secret_service` or `kernel_keyring`, and neither
  it nor `token_store` where nothing is kept), `sts`, `iam_identity_center` (the
  credentials of an SSO profile), `aws_secret_store`, and `file_write` for
  `--output PATH`, after a 2xx only). `filesystem` is only ever a read
  the dry run did (`-d @file`).
  `may_require_human: true` marks a browser or a grant a person answers.
  The plan reads no keychain, so it cannot know whether a usable token is
  stored: an `authorization_server` effect with `when: "if_needed"` and
  `may_require_human: true` can end the run in `OAUTH_LOGIN_REQUIRED`
  (exit 3) without a terminal. A setting the run would stop on (an unknown
  AWS profile, an SSO login that has ended, a token file that is not there, an
  undecidable SigV4 target, a missing parameter) fails the plan with the same
  `code` and `hint`. An OAuth grant whose client secret is read through such a
  profile gets its plan, as its token may be stored.
- An operation target is refused before any request when a required
  parameter or the body is missing (`error[API_PARAMETER_MISSING]`, exit 2,
  the missing names listed), when a value does not fit its type or enum, or
  when an unknown parameter is given (`error[API_ARGUMENT_INVALID]`, exit
  2). A value that leaves a part of the path empty, or makes one that a server
  reads as `.` or `..`, is refused too: where that path is meant, write it as
  TARGET (`/repos/o/r/contents/`). An operation the description lacks is `error[API_OPERATION_NOT_FOUND]`
  (exit 2) with up to three candidates; `--ops` lists them. Without
  `openapi` under `[api.<name>]`, `--ops`, `--describe`, `--schema`,
  `--skill`, `--refresh-spec` and the explorer are `error[API_SPEC_REQUIRED]` (exit 2). A description
  that cannot be read or fetched (and is not cached) is
  `error[API_SPEC_UNAVAILABLE]` (exit 1), and so is, in an agent's run, an
  `operationId` in no cached copy where the fetch takes the credential (`kurama agent rules`); one that is not OpenAPI 3.x /
  Swagger 2.0 (or, under `discovery`, not a Google Discovery Document) is
  `error[API_SPEC_INVALID]` (exit 2).
- A `METHOD /path` that the description does not know is sent as a plain
  request when no `-P` is given, so undocumented paths still work.
- `headers` under `[api.<name>]` go with every request, over the default
  `Accept`; `-H` replaces one of the same name (case does not matter). They go
  with the request for a description or a GraphQL introspection on the origin of
  `base_url` as well, whose cached copy is for these headers alone and which
  `-H` does not change. Beside a
  credential, `Host` is set here only: `-H 'Host: ...'` is refused.
  `--dry-run` and `-v` omit their values. They are signed like any other header
  on an `aws_profile` API. A recognized credential header or a
  value that is not printable ASCII on one line is
  `error[CONFIG_INVALID]` (exit 2) with its line.
- An API with `aws_profile` is SigV4-signed with that profile's role
  credentials (the same MFA session cache, 1Password and STS path as
  `kurama exec <profile>`) and sent once: a rejection is
  `error[API_HTTP_ERROR]` (exit 4) with no retry. The service and region
  come from `--service` / `--region`, the profile's `service` / `region`,
  the host (API Gateway, Lambda function URLs, OpenSearch, AppSync,
  `<service>.<region>.amazonaws.com`), then the AWS profile's region. When
  they cannot be told (a custom domain), kurama stops before any STS call
  with `error[API_SIGNING_TARGET_REQUIRED]` (exit 2) and a `hint:` naming
  the `[api.<name>]` keys and the options. `--dry-run` uses placeholder
  keys. The JSON plan names the signing service and region in `auth`.

