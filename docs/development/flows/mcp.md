# MCP

How `kurama mcp` maps tool calls to kurama's own JSON command lines, on stdio or Streamable HTTP.

MCP: `kurama mcp` (`commands/mcp.rs`) reads JSON-RPC lines on stdin and
answers on stdout, one request at a time; `domain/functions/mcp.rs` maps
each tool call to one of kurama's own JSON command lines (every agent value
after `--` or glued with `=`), and `adapters/own_command.rs` runs this
binary again with `KURAMA_AGENT=1`, stdin null or the request, and a
deadline. The policy, the audit entry and the error document are the
command line's, not a copy. `domain/functions/mcp_access.rs` holds the
sections `[mcp] apis` / `databases` / `workspaces` name and the row and
byte limits: one `Access` refuses a call before its command line is built
and filters what `ready` and `list_apis` list, so the two cannot disagree.
`domain/functions/mcp_answer.rs` is what reaches the client of the
command's answer: the fields its tool is permitted, one document for the
text and `structuredContent`, and of a failure the error document alone. `kurama mcp --listen` requires an explicit, nonempty
`[mcp] tools` list, and the list of each kind of section an offered tool
names, before binding the loopback `[mcp] listen` or reading the
token. It serves those tools over Streamable HTTP for a cloud client.
`domain/functions/mcp_http.rs` decides each response (token first, then
`Host` and `Origin`, path, method, headers, body) and `adapters/mcp_http.rs` only
listens with hyper and reads the bounded body. Files: `cargo xtask map mcp`.
