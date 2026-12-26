# MCP サーバー
<!-- en: 6be3f3f1457a -->

[ガイド](README.ja.md) · [English](mcp.md)

`kurama mcp` は、stdio 経由で MCP クライアントに kurama を提供します。提供するツールは `ready`、`list_apis`、`list_operations`、`describe_operation`、`call_api`、`query_data`、`query_db`（読み取り専用）です。各ツールは kurama 自身の JSON コマンドの 1 つを `KURAMA_AGENT=1` で実行します。そのため、どの呼び出しにも[`[agent]` ポリシー](agents.ja.md#エージェント向けのガードレールagent)が適用され、監査ログに記録されます。失敗したときは、人が実行すべき `next_actions` を含む同じ JSON エラードキュメントを返します。プロンプトも Touch ID での確認も出ません。ポリシーが許可していない呼び出しは拒否します。`[mcp] tools` で提供するツールを絞り、`[mcp] call_timeout`（既定 600 秒）で 1 回の呼び出しの上限を決めます。stdio でも HTTP でも同じです。設定は起動時に読むので、不正な設定では `kurama mcp` は `CONFIG_INVALID` で止まります。

`[mcp] apis`、`databases`、`workspaces` には、クライアントが到達できる `[api.*]`、`[db.*]`、`[data.*]` のセクション名を書きます。一覧を返すツール（`ready`、`list_apis`）はそのセクションだけを表示し、それ以外のセクション、パスで指定した SQLite ファイル、その場限りの `args.from` への呼び出しは、何も実行する前に拒否します。`max_rows` と `max_result_bytes` は、リクエストが何を指定しても問い合わせの上限になります。後者はほかのすべてのツールの応答にも適用されます。ツールの応答には、そのツールに許可されたフィールドだけが入ります。問い合わせが通ったファイル・ホスト・トンネル、API 記述を読んだパス、認証情報を運ぶレスポンスヘッダーは手元のマシンに残り、失敗時に返るのは kurama のエラードキュメントだけで、stderr のほかの行は返しません（エラーメッセージ自体がパスやホスト名を含むことはあります）。問い合わせの文は `args.sql` で送ります。`args.file` は MCP 経由では受け付けません。コマンドライン自体の JSON は変わりません。Claude Code に登録するには次のようにします。

```bash
claude mcp add kurama -- kurama mcp
```

## リモート MCP クライアント（`kurama mcp --listen`）
<!-- en: ba437fcd5014 -->

クラウドで動くエージェントは、Mac 上で `kurama mcp` を起動できません。`kurama mcp --listen` では `[mcp] tools` に 1 個以上のツールを指定する必要があります。未指定または空なら、ループバックアドレスの確保やトークンの取得前に停止します。加えて、提供する各ツールが到達するセクションの一覧も必要です。API のツールには `apis`、`query_db` には `databases`、`query_data` には `workspaces` を書きます。クライアントが使うツールとセクションだけを指定してください。標準入出力では引き続き、一覧を省略すると利用可能な全ツールと全セクションが有効になります。必要な一覧がないと `CONFIG_INVALID` で停止します。専用の設定ファイルを用意し、TLS を終端するリバースプロキシで転送先の `Host` を `127.0.0.1:8807` などのループバックに設定してください。`Origin` と `Authorization` はそのまま渡します。公開ホスト名や `Origin` を含むリクエストは拒否されます。標準入出力では従来どおり `[mcp]` 直下の一覧が適用され、HTTP のクライアント設定は使いません。固定トークンはシークレットストアに保管し、更新したらサーバーを再起動してください。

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

同じリスナーでクライアントごとに権限を分ける場合は、上の設定例を次の内容に置き換えます。`[mcp]` 直下の `token` は省略し、クライアントごとに異なるトークンを用意してください。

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

各クライアントには `[mcp]` 直下で許可したツールと接続先だけを指定できます。接続先の一覧を省略した種類にはアクセスできません。この例で API を呼べるのは `reader` だけで、`[api.example.agent]` の制限も適用されます。失効させるにはクライアントを削除するかトークンを更新し、サーバーを再起動します。設定したクライアント名はアクセスログに出るため、個人情報を含めないでください。

プロキシが Host を書き換えることを確認してください。トークンの更新と権限の範囲は[エージェント向けガイド](../agents/kurama/mcp.md#over-http-kurama-mcp---listen)を参照してください。

| クライアント | 使えるか | トークンの渡し方 |
| --- | --- | --- |
| ElevenLabs Agents | はい | MCP サーバーの secret token（先にワークスペースのメンバーが MCP Server Terms に同意する） |
| xAI API (Grok) | はい | Remote MCP Tools の `authorization` |
| Claude API | はい | MCP connector の `authorization_token` |
| OpenAI API | はい | remote MCP tool の `authorization` |
| claude.ai | 条件付き | "No sign-in" のカスタムコネクタと `Authorization: Bearer <token>` のリクエストヘッダー（一部の組織にだけ見えるベータ） |
| ChatGPT | いいえ | OAuth か認証なししかなく、固定ヘッダーを送れない |

同じトークンを持つ人は全員、そのクライアントの権限を使えます。エージェントは自分専用にし（電話番号、ウィジェット、共有を付けない）、応答がそのサービスに届いてよい API だけを公開してください。

## Obsidian の vault（`kurama obsidian`）
<!-- en: 8a701100e185 -->

`[obsidian]` セクションがあると、kurama は公式の Obsidian CLI（Obsidian 1.12.7 以降、Settings > General > Command line interface）を通して Obsidian の vault を読み、`kurama mcp` に `obsidian_search`、`obsidian_read`、`obsidian_files` のツールが加わります。検索と読み取りの対象は `allow_paths` に挙げたフォルダだけです。vault には一切書き込まず、CLI のコマンドも `search:context`、`read`、`files` 以外は実行しません。Obsidian が起動している必要があります。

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

絶対パス、`..` を含むパス、`allow_paths` の外のパスは、CLI を実行する前に `OBSIDIAN_PATH_REFUSED` になります。`--listen` 経由で読んだノートは、ほかのツールの結果と同じくクライアントをホストするサービスのログに残ります。そこに渡ってよいフォルダだけを挙げてください。
