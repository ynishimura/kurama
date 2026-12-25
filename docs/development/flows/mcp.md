# MCP

How `kurama mcp` maps tool calls to kurama's own JSON command lines, on stdio or Streamable HTTP.

MCP: `kurama mcp` (`commands/mcp.rs`) reads JSON-RPC lines on stdin and
answers on stdout, one request at a time; `domain/functions/mcp.rs` maps
each tool call to one of kurama's own JSON command lines (every agent value
after `--` or glued with `=`), and `adapters/own_command.rs` runs this
binary again with `KURAMA_AGENT=1`, stdin null or the request, and a
deadline over the wait for a slot and the run. The policy, the audit entry and the error document are the
command line's, not a copy. `domain/functions/mcp_access.rs` holds the
sections `[mcp] apis` / `databases` / `workspaces` name and the row and
byte limits: one `Access` refuses a call before its command line is built
and filters what `ready` and `list_apis` list, so the two cannot disagree.
`domain/functions/mcp_answer.rs` is what reaches the client of the
command's answer: the fields its tool is permitted, one document for the
text and `structuredContent`, and of a failure the error document alone. `kurama mcp --listen` requires an explicit, nonempty
`[mcp] tools` list, and the list of each kind of section an offered tool
names, before binding the loopback `[mcp] listen` or reading the
tokens. With `[mcp.clients.NAME]`, each token has a narrower tool and
resource list. A request selects one scope before reading its body. The
same scope controls discovery, execution and filtering the child result.
Both transports hand a message to `Calls` in `commands/mcp.rs`, which
records what is decided about a tools/call before it runs the command. An
unknown tool name becomes a fixed label. An allowed call is an
`audit::McpCall`: its id goes to the command as `KURAMA_MCP_CALL_ID`, for
that entry, and a call dropped before its command ended, by the deadline, a
closed connection or the end of the server, records itself as interrupted.
The client identity never comes from JSON-RPC arguments. Named clients cannot coexist with
a shared token. The listener rejects duplicate resolved tokens at startup.
`domain/functions/mcp_http.rs` decides each response (token first, then
`Host` and `Origin`, path, method, headers, body) and `adapters/mcp_http.rs` only
listens with hyper and reads the bounded body. Files: `cargo xtask map mcp`.

## Listener review (#139)

**Confirmed.** Stdio opens no socket and inherits the local process's
authority. HTTP requires an explicit loopback listener and one matching
authorization value. Host accepts IPv4 loopback addresses, `[::1]` and
`localhost` with an optional port. Browser origins and preflight requests
receive no CORS grant. Tool and section allowlists apply before execution.
See `mcp_http_checks_the_listener_boundary_before_running_a_tool`,
`mcp_http_holds_a_client_to_the_listed_sections` and
`mcp_tool_results_follow_the_output_policy`.

**Not applicable.** The OAuth login callback binds separately to IPv4
loopback for one flow, checks state and has no MCP tools. Keep it out of
the reverse proxy.

**Needs follow-up.** A shared bearer identifies one trust group. Use
independent tokens under `[mcp.clients.NAME]` to separate clients. Single-use
approvals and finer client permissions remain in #58.
Restrict access
to the secret store and configuration. Tokens have no automatic expiry.
Stop the listener to revoke access, rotate the secret and restart. Check
proxy forwarding and token rotation on upgrades. Remote OAuth is #61.

Use [short-lived roles with minimum permissions](https://docs.aws.amazon.com/IAM/latest/UserGuide/best-practices.html).
Review [CloudTrail events](https://docs.aws.amazon.com/awscloudtrail/latest/userguide/cloudtrail-user-guide.html)
for unexpected role use. Configure [AWS cost alerts](https://docs.aws.amazon.com/cost-management/latest/userguide/manage-ad.html)
and usage alerts at the model provider.
