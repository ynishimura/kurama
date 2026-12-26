# MCP server

[Guide](README.md) · [日本語](mcp.ja.md)

`kurama mcp` serves kurama to an MCP client over stdio. It offers these
tools: `ready`, `list_apis`, `list_operations`, `describe_operation`,
`call_api`, `query_data` and `query_db` (read only). Each tool runs one of
kurama's own JSON commands with `KURAMA_AGENT=1`. So every call is held to the
[`[agent]` policy](agents.md#guardrails-for-agents-agent) and recorded in the audit log. A failure returns the
same JSON error document, including the `next_actions` for a person to run.
Nothing prompts, and nobody is asked with Touch ID: a call that the policy does not
allow is refused. `[mcp] tools` names
a subset of the tools and `[mcp] call_timeout` (600 seconds by default)
bounds each call, over stdio and HTTP alike; the configuration is read at
start, so an invalid one stops `kurama mcp` with `CONFIG_INVALID`.

`[mcp] apis`, `databases` and `workspaces` name the `[api.*]`, `[db.*]` and
`[data.*]` sections a client reaches. The tools that list (`ready`,
`list_apis`) show those sections only, and a call of any other one, of a
SQLite file by its path or of an ad-hoc `args.from` is refused before
anything runs. `max_rows` and `max_result_bytes` cap a query whatever the
request asks for; the second also caps every other answer. A tool's answer
holds the fields that tool is permitted and no others: the file, host or
tunnel a query went through, the path a description was read from and
response headers that carry a credential stay on your machine, and a
failure is kurama's error document, never the rest of stderr (its message
can still name a path or a host). A query sends its statement as
`args.sql`; `args.file` is not offered over MCP. The command line's own
JSON is unchanged. To register it with Claude Code:

```bash
claude mcp add kurama -- kurama mcp
```

## Remote MCP clients (`kurama mcp --listen`)

An agent that runs in the cloud cannot start `kurama mcp` on your Mac.
`kurama mcp --listen` requires a nonempty `[mcp] tools` list before it
binds a loopback address or reads the token, and the list of sections each
offered tool reaches: `apis` for the API tools, `databases` for `query_db`,
`workspaces` for `query_data`. Add only the tools and sections this client
needs. Stdio still offers all available tools and every section when a list
is omitted. A list that an offered tool needs and `[mcp]` does not have is
`CONFIG_INVALID`.
Use a dedicated configuration and a TLS reverse proxy. Set the upstream
`Host` to the loopback listener (for example `127.0.0.1:8807`). Preserve
`Origin` and `Authorization`. A public Host or any Origin is refused.
Stdio uses the top-level lists and ignores HTTP client identities.
Keep the token in a secret store and restart the server after rotating it.

```toml
# ~/.config/kurama/remote.toml, named by KURAMA_CONFIG_PATH
[mcp]
listen = "127.0.0.1:8807"
token = "op://Agent/kurama-mcp-token/credential"
tools = ["list_operations", "describe_operation", "call_api"]
apis = ["example"]     # the [api.*] sections those tools reach
call_timeout = 25

[api.example]
base_url = "https://api.example.com"

[api.example.agent]
allow_paths = ["/v1/items*"]
```

```bash
KURAMA_CONFIG_PATH=~/.config/kurama/remote.toml kurama mcp --listen
```

To separate clients on the same listener, use this configuration in place
of the previous example. Give each client a different secret and omit the
shared `[mcp] token`.

```toml
[mcp]
listen = "127.0.0.1:8807"
tools = ["list_apis", "call_api"]
apis = ["example"]
call_timeout = 25

[mcp.clients.catalog]
token = "op://Agent/catalog/credential"
tools = ["list_apis"]
apis = ["example"]

[mcp.clients.reader]
token = "op://Agent/reader/credential"
tools = ["call_api"]
apis = ["example"]

[api.example]
base_url = "https://api.example.com"

[api.example.agent]
allow_paths = ["/v1/items*"]
```

Each client's tools and sections must be a subset of the top-level lists.
An omitted resource list grants no access to that kind. For example, only
`reader` can call the API, still subject to `[api.example.agent]`.
Remove a client or rotate its secret and restart to revoke its old token.
The access log uses the configured name, so keep names free of private data.

Check that your proxy rewrites Host. See the
[guide for agents](../agents/kurama/mcp.md#over-http-kurama-mcp---listen) for rotation and access limits.

| Client | Works | How the token is passed |
| --- | --- | --- |
| ElevenLabs Agents | yes | the MCP server's secret token (a workspace member accepts the MCP Server Terms first) |
| xAI API (Grok) | yes | `authorization` of Remote MCP Tools |
| Claude API | yes | `authorization_token` of the MCP connector |
| OpenAI API | yes | `authorization` of the remote MCP tool |
| claude.ai | conditionally | a custom connector with "No sign-in" and an `Authorization: Bearer <token>` request header (a beta some organizations see) |
| ChatGPT | no | it offers OAuth or nothing, no fixed header |

Anyone with a client's token shares its permissions. Keep the agent private
and expose only APIs whose responses may reach the service hosting it.

## Obsidian vault (`kurama obsidian`)

With an `[obsidian]` section, kurama reads an Obsidian vault through the
official Obsidian CLI (Obsidian 1.12.7+, Settings > General > Command line
interface), and `kurama mcp` adds the `obsidian_search`, `obsidian_read` and
`obsidian_files` tools. Only the folders `allow_paths` names are searched and
read; nothing is ever written, and no CLI command but `search:context`,
`read` and `files` runs. Obsidian has to be running.

```toml
[obsidian]
vault = "obsidian-brain"
allow_paths = ["Wiki/", "Daily/"]
cli_path = "/Applications/Obsidian.app/Contents/MacOS/obsidian"  # default "obsidian"
max_read_bytes = 65536   # a longer note is cut and says so
timeout = 20             # seconds per CLI call
```

```bash
kurama obsidian search "kurama" --path Wiki --json   # {"matches": [{"path", "line", "text"}]}
kurama obsidian read Wiki/kurama.md --json           # {"path", "content", "truncated"}
kurama obsidian files Daily                          # one path per line
```

A path that is absolute, holds `..` or lies outside `allow_paths` is
`OBSIDIAN_PATH_REFUSED` before the CLI runs. A note read over `--listen`
stays in the logs of the service hosting the client, as every tool result
does: name only the folders that may go there.
