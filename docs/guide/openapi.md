# OpenAPI explorer

[Guide](README.md) · [日本語](openapi.ja.md)

With a description of an API, kurama lists its operations, checks your parameters and has
a screen to try them: the explorer, `kurama api <API>`.

`openapi` under `[api.<name>]` points to the API's OpenAPI 3.0 / 3.1 or
Swagger 2.0 description. It is either a URL or a local JSON or YAML file
(an absolute path, or one starting with `~`). Local files are read again
on every use. YAML has the types of JSON there, as OpenAPI says: `NO` and `on`
are texts and no booleans, `0123` and `1_000` are texts and no numbers.

A URL is fetched through the API's HTTP client and cached under
`~/.cache/kurama/openapi/`. The cached copy is reused for one hour without
a request; set `[openapi] revalidate_after` to another number of seconds to
change that, or to `0` to revalidate on every use. Once the interval has
passed, kurama sends `ETag` / `Last-Modified` to check for updates, and a
304 starts the next interval. If the server is unreachable, the expired
copy is used with a warning. `--refresh-spec` always fetches again, alone
or together with `--ops`, `--describe` or a TARGET. `-v` says where the
description came from and when it was fetched.

With `openapi_auth = true`, the URL is fetched with the API's own bearer
token or SigV4 signature. It must then be on the origin of `base_url`, the
only host the credential goes to. The cached copy belongs to the settings it
was fetched with: the `[auth.*]` section as config.toml has it, or the name of
the AWS profile. Another source, or this one with another client or token
reference, fetches its own. kurama does not see a change behind those
settings, such as a new `role_arn` under the same profile name, another login,
or another 1Password account behind the same `op://` reference:
`--refresh-spec` fetches the copy again. A description fetched
without a credential has one copy for every section. The `headers` of the
section go to a description on the origin of `base_url` as well, since one of
them can name the version that is described, and each set of them has its own
copy. The cache holds the
document only, never a credential, and its files have mode 600.

<p align="center">
  <img src="../assets/kurama-explorer.webp" alt="The OpenAPI explorer on the GitHub API: the six operations a search for list-for-authenticated-user found on the left, issues/list-for-authenticated-user selected, its request, scopes, parameters and response shape on the right" width="100%">
</p>

```bash
kurama api github                                # the explorer, on a terminal
kurama api github --ops issues                   # ID / METHOD / PATH / SUMMARY of matching operations
kurama api github --ops issues --json            # [{id, method, path, summary, tags, scopes, deprecated}]
kurama api github --ops issues --jq '.[].id'     # --jq works on the JSON listing and description
kurama api github issues/create --describe       # parameters, request/response shapes, scopes, example command
kurama api github issues/create --describe --json
kurama api github --schema                       # one JSON contract: options, full schemas, limitations
kurama api github issues/create --schema --jq '.operations[0].limitations'
kurama api github --skill                        # SKILL.md for this API, from the same contract
kurama api github issues/list-for-repo -P owner=o -P repo=r -P state=open --jq '.[].title'
kurama api github "POST /repos/{owner}/{repo}/issues" -P owner=o -P repo=r -d '{"title":"x"}'
kurama api github --refresh-spec
```

A description file opens without a configuration. In place of the API's name,
give a path: a value with a `/`, or one that ends in `.json`, `.yaml` or
`.yml`. A section with that name comes first.

```bash
kurama api ./openapi.yaml                        # the explorer, on a terminal
kurama api ./openapi.yaml --ops pets
kurama api ./openapi.yaml getPet -P petId=7
kurama api ./openapi.yaml getPet -P petId=7 --base-url http://localhost:8080
```

- The request goes to the first absolute `http` or `https` server URL of the
  description, or to `--base-url URL`. Without either, everything that reads the
  description works, and sending is refused with a hint (exit code 2).
- No configured credential or `[api.*]` header is sent, even when a section has
  the same base URL. Pass a header yourself with `-H`.
- The explorer keeps no history file for it. `h` lists what you sent until you
  quit.
- An agent's run can read the description. To send a request it needs an
  `[api.*]` section; without one it is refused, and nobody is asked.
- `--skill` needs a section too, because the skill an agent gets has to name one.

A TARGET that is an `operationId`, or `METHOD /path/{param}` written with
the description's path template, is an operation call:

- `-P name=value` fills the path, query and header parameters wherever the
  description puts them.
- Values are checked against the parameter's type and enum, unless it takes one of
  several types. An integer of any length is sent as it is typed.
- A JSON object or list for a query parameter is written in the style the
  description names: `-P 'created={"gte":1}'` as `created[gte]=1` or `gte=1`,
  `-P 'tags=["a","b"]'` as `tags=a&tags=b`, the same as two `-P`. `--describe`
  shows the JSON to type.
- A name that is both in the path and in the query takes two `-P`, the one of
  the path first.
- A missing required parameter or body stops the call before anything is
  sent (exit code 2), and the missing names are listed.
- An unknown operation is reported with up to three candidates.
- The body (`-d`) is sent with the operation's media type. Where that is a form
  (`application/x-www-form-urlencoded`), a JSON object is sent as one:
  `-d '{"amount": 100}'` is `amount=100`, and `-d 'amount=100'` stays as it is. A multipart body
  needs its boundary: `-H 'Content-Type: multipart/form-data; boundary=x'`.

A `METHOD /path` the description does not know is still sent as a plain
request, as long as no `-P` is given.

A call with `--describe` or `--schema` added to it is not sent. It prints what the
description says about the operation. The description is loaded as for `--ops`, which
can take the API's credential. A bare path such as `/user` is the operation that the
call is for: the `GET` of the path, the method that `-X` names, or the `POST` with `-d`.

`--schema` prints one versioned JSON document for agents, about the operation
before it or, without one, about the whole API. It holds the
API's identity and description source, every option of `kurama api`, and
each operation with the full JSON Schemas of its parameters, request body
and response, patterns, ranges and lengths included. It also lists
`limitations`: a JSON pointer and a kind for every construct the normalizer
simplified, instead of dropping it silently.
Examples are a `oneOf` cut to its first branch, a cycle, an external
`$ref`, a media type whose schema is not read, and a `formData` parameter.
`--schema` loads the description like `--ops` and calls no operation.

`--skill` turns the same contract into an Agent Skill (`SKILL.md`). The
skill names the profile and its authentication, explains how to find,
preview and call an operation and how to read a failure, and lists the
options and the operations. Up to 25 operations are described in detail;
above that, each gets one line, up to 200. Save the output as `SKILL.md` in
`~/.claude/skills/<name>/`, where `<name>` is the `name:` line it prints
(`kurama-api-github` for `github`). A profile name that is not all
lowercase letters, digits and hyphens gets a hash appended. Regenerate the
skill when the description changes; the same description always gives the
same bytes.

The body skeleton that `--describe` prints, and that the explorer starts
from, holds only the required properties. Each is seeded with the
document's example, default or first enum value where it has one. Optional
properties are left out and named below the skeleton (`optional: labels,
reviewer.email`), so their example values are never sent by accident.

The response shape includes optional fields and names scalar types instead
of giving sample values. The response shown is the first of `200`, `201`,
any other 2xx, then `default`. Its media type is `application/json`, or
else the first one listed. A response without a schema has no shape.

Local references are followed up to six levels deep, fewer where a schema
would have more than 5000 parts. A cycle ends as an empty object, and `oneOf`
/ `anyOf` show their first branch only, or every value where the branches only
name values.
`formData` and `cookie` parameters, and `$ref`s that do not resolve, are not
supported: the operation says so, and a call to it is refused.

On the home screen, `Ctrl-K` (or `:`) opens a palette that searches by any
part of the name, its words in any order. It finds everything the list
has, what there is to connect (`connect aws`, `connect github`), requests from the explorer's
history, and operations of descriptions already on disk (a file, or the cached copy
of a URL; nothing is fetched). It also finds what the keys do: `console dev`,
`readonly dev`, `login github`, `open app.sqlite`, `readonly mode`. A name typed in
full comes first. An action of a row without its name is for the selected row. Enter
does it as its key would, and the key is shown at the end of the line. An operation
or a request opens the explorer on that form, and leaving it returns to the home
screen.

Before anything is typed, the palette lists what was used last: in this run,
in the explorer's history, and in the audit log when it records your own
calls (`[audit] enabled = true`). It writes nothing for this. It ranks at most
200 matches per keystroke, over at most 20000 candidates.

The explorer opens on a terminal. In it you can:

- search the operations (`/`);
- read the selected operation's parameters, scopes and documentation link
  (`o` opens the link);
- press Enter to open its form and type the values (Tab moves between
  fields, F1 shows help);
- press `e` or `Ctrl-E` on the body row to edit the body in `$EDITOR`;
- press Enter to send the request, through the same code path as the CLI;
- press `a` on the result to ask an AI for a jq filter, with the paths of the response
  and their types, and paste its answer (see [Terminal UI](tui.md));
- press `j` to run a jq filter on the result, and `h` to show the headers;
- press `c` (or `Ctrl-Y` in the form) to copy the `kurama api ...` command
  that repeats the call.

Anything the description could not represent is printed as `# warning:`
lines after the explorer exits. Every screen works at 80x24 and larger.

The explorer appends the operation and filtered parameter values to
`~/.local/state/kurama/history/<api>.jsonl` (mode 600 on creation).
`h` lists recent requests and favorites. `s` saves a named favorite.
Enter opens the form with the saved parameters and a fresh body template.
Opening a form sends nothing. History and favorites omit request and
response bodies. The parameter filter uses names such as `Authorization`,
`X-Api-Key`, `token` and `password`. Keep sensitive values out of other
parameters and favorite names.

To discard the entries of an API, close kurama and remove its JSONL file. This
also removes its favorites.

On a JSON result, `t` switches to a tree view. The arrow keys move, Right
and Left open and close a node (arrays and objects show their size), `y`
copies the selected node's jq path (`.items[3].name`), and `j` opens the jq
input with that path. The tree only walks the nodes that are open. It lists
at most 500 children per node and 2000 rows, and, like the jq preview, it is
off for a response over 1 MiB. Numbers are shown as parsed (`10.00` reads
`10.0`); the text view keeps the server's digits.

The search, parameter and jq inputs support Left/Right, Home/End
(`Ctrl-A/E`), Backspace/Delete, `Ctrl-U` (erase before the cursor) and
`Ctrl-W` (erase the previous word). Long input keeps the cursor in view,
including full-width text.

In the jq input, Tab completes field names from the actual response,
including nested objects and array items. Enter inserts the selected
candidate before the filter is applied. F1 opens runnable examples, and
Up/Down recalls the filters applied in this session when no choice list is
open; in a filter of several lines it goes through the lines first. `Ctrl-G` asks an AI for the filter, a paste of its answer takes the place of the one
there, on several lines and with comments too, and `Ctrl-Z` brings the last one back.
Esc closes one panel at a time. A live preview shows the first few
outputs or an inline error, using the same jq engine as the CLI. Responses
over 1 MiB and non-JSON responses get no preview, but Enter still applies
the filter. The copied CLI command includes the completed filter.
