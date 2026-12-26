# コーディングエージェント
<!-- en: 0ecef84c9f1c -->

[ガイド](README.ja.md) · [English](agents.md)

**「いま使っている GitHub アカウントは？」** とエージェントに聞いてみましょう。`github` API を設定しておくと、送信前にリクエストの内容を確認し、ユーザー名だけを取り出せます。

```sh
kurama api github /user --dry-run --json
kurama api github /user --jq .login
```

- **`kurama api` は Kurama が認証を担当します。** プロンプトにトークンを貼らずに API を呼び出せます。ただし、応答自体に機密情報が含まれることがあります。`--jq` で必要な項目を選び、共有前に結果を確認してください。
- **`kurama exec` は起動したコマンドに認証情報を渡します。** コマンドとその子プロセスは環境変数から認証情報を読めます。信頼できるコマンドと必要最小限のロールを選んでください。元のシェルの環境は変わりません。

無人実行する場合は、[エージェント向けのガードレール](#エージェント向けのガードレールagent)、[監査ログ](#監査ログkurama-audit)、[MCP サーバー](mcp.ja.md)も参照してください。

## コマンドの調べ方、Claude Code のスキル、エラー処理
<!-- en: d218695d8cc8 -->

| エージェントに必要なこと | kurama が用意するもの |
| --- | --- |
| 実行前にコマンドを知る | `kurama agent` が、インストール済みのバージョンの短い最初のページを表示します。守ること、作業ごとの例、章の一覧が載っています。`kurama agent <TOPIC>` は章を 1 つ、`kurama agent --json` は全コマンドのカタログを出力します。 |
| 呼ぶ前に API を知る | `kurama api <API> --schema` が、すべてのオペレーションを網羅した JSON の契約を 1 つ出力します。`--skill` を付けると Agent Skill（`SKILL.md`）になります。 |
| 呼び出しが何をするか知る | `--dry-run --json` は、リクエストの概要と、実行した場合に起きる作用を 1 つずつ表示します。作用とは、API リクエスト、1Password の読み取り、STS の呼び出し、ブラウザの起動です。 |
| 失敗から立て直す | `--json` か `--jq` を付けると、失敗は stderr に 1 つの JSON ドキュメントとして出ます。中身は `code`、`category`、`exit_code`、`message`、`hint`、`retry`、`next_actions` です。 |
| 手を止めて人に頼むべき時を知る | 終了コード 3 は、人の操作が必要という意味です（ログインの承認、キーの貼り付け、1Password のロック解除など）。エラーには、人に渡すべきコマンドが書かれています。ターミナルがなければ、プロンプトで待ち続けることはありません。 |
| 無人で動く | キーチェーンから読んだ 1Password のサービスアカウントトークンで、MFA コードとシークレットをプロンプトなしで取得します。キャッシュした 1 つの MFA セッションで、その背後にあるすべてのロールをまかなえます。 |

契約は一度エージェントに渡しておくだけです。

```bash
kurama agent install   # ~/.claude/skills/kurama/SKILL.md, and one Skill per API
                       # generated from its description (kurama-api-<name>/SKILL.md)
```

ホーム画面の `claude-code` の行で Enter を押しても追加できます。API ごとの Skill は、kurama がすでに定義を持っているものだけが対象です。

あとは「自分の GitHub の未解決 Issue を一覧にして」「S3 にある先月の orders は何行？」のように普通の言葉で頼めば、エージェントが kurama を実行します。

```bash
kurama api github issues/list-for-authenticated-user -P state=open --jq '.[].title'
kurama data 's3://my-bucket/orders/2026-08.parquet' --aws-profile ops --query 'SELECT count(*) FROM data' --json
```

## エージェント向けのガードレール（`[agent]`）
<!-- en: 345e8a1d1eb4 -->

Claude Code と Codex が実行するコマンドは、設定なしでエージェントの実行として扱われます。どちらも自分が起動するコマンドに環境変数（`CLAUDE_CODE_CHILD_SESSION` と `CODEX_THREAD_ID`。Claude Code は 2.1.172 以降）を設定するので、kurama はそれで見分けます。ほかのエージェントでは、そのエージェント自身の設定で `KURAMA_AGENT=1` を指定してください。kurama を呼び出す MCP サーバーも、`kurama mcp` でなければ同じです。空でなければ、`0` を含むどの値でもエージェントの実行になります。エージェントのコマンドを人の実行に変える値はありません。

エージェントの実行には `[agent]` ポリシーが適用され、人の実行には適用されません。ポリシーが許可していない呼び出しでは、Mac の前にいる人に macOS が確認します。

### 確認の内容
<!-- en: 82334446626b -->

macOS のダイアログが、Touch ID かログインパスワードを求めます。認証情報を読む前に出ます。kurama が何をするか、どこに対してか、エージェントが書いた内容、の順に表示します。

```text
kurama is trying to let an agent send POST to https://api.github.com

API: github
Credential: token of github
Path: /repos/acme/shop/issues/12/comments
Body: {"body":"Fixed in 1.4."}
```

- 1 回の許可は 1 回の呼び出しだけに使われ、どこにも保存しません。オペレーションが移動していた、次のページが別のパスだったなど、許可した後でリクエストが変わったときは、もう一度確認します。
- `API` は使うセクション、`Credential` はリクエストに付けるトークンか AWS プロファイル（`AWS profile prod`）です。同じホストのセクションが 2 つあることもあります。
- 内容を読んでから許可してください。1 行目より後は、すべてエージェントが書いたか選んだものです。改行、表示されない文字、長く続く空白は `\n`、`\u{202e}`、`\u{20}` のように表示するので、kurama の行に見せかけることはできません。
- macOS が表示できるのは 512 文字です。収まらない呼び出しでは、クエリ、パラメーター、ヘッダー、本文、コマンド、SQL 文は先頭だけを表示し、残りの量を `... and 1200 more characters` のように示します。API の呼び出しでは、パスが長いと、量だけの表示になることもあります。それだけで判断できないときは断って、残りをエージェントに見せてもらってください。
- メソッド、ホスト、パスと、誰の認証情報を使うかは、省略しません。SQL 文とコマンドは、少なくとも 60 文字を表示します。それだけの場所がない呼び出しは、確認せずに拒否します。そのコマンドはあなたが自分で実行してください。
- 認証情報を運ぶヘッダーの値は `****` と表示します。`exec` では、エージェントが `PATH` をどう設定していても、実際に動くファイルを表示します。スクリプトの中身は、ファイルでも標準入力でも表示しません。
- 断ったとき、60 秒以内に答えなかったとき、確認できる人がいないときは、`error[AGENT_POLICY_DENIED]`（終了コード 3）で終わります。確認できないのは、画面のロック中、ほかのユーザーが画面を使っているとき、SSH 経由の実行、ログインパスワードのない Mac、Linux です。どれだったかはメッセージに書かれています。何も送りません。
- `kurama mcp` 経由の呼び出しでは誰にも確認せず、拒否します。
- エージェントが、エージェント向けのルールを `kurama config` で変えようとしたときも、保存する前に確認します。対象は `[agent]`、独自のルール（`[api.<name>.agent]`）を持つ `[api.<name>]`、データベースの `allow_write = true`、記録する内容（`[audit]`）、`kurama mcp` が公開する範囲（`[mcp]`）、読めるノート（`[obsidian]`）、あなたの質問を受け取る AI やコマンド（`[tui] ask`）です。ダイアログには、変わる項目を `+agent.allow_methods = ["GET","POST"]` のように 1 行ずつ、すべて表示します。収まらない変更は、確認せずに拒否します。エージェントが一度に変える項目を減らすか、あなたが自分で実行してください。あなたに確認することになるかどうかは、`--dry-run` で分かります。

この確認が防ぐのは、エージェントがあなたの代わりに答えることです。kurama を避けようとするプログラムは止められません。あなたのユーザーで動いているので、エージェントの印になる変数を消す、config.toml を直接編集する、ルールの違う別のファイルを使わせる（`KURAMA_CONFIG_PATH`、`HOME`、`XDG_CONFIG_HOME`）、kurama を使わずに認証情報を読む、といったことができるからです。`[api.<name>.agent]` のルールは、そのセクションにだけ効きます。エージェントは、同じサービスのセクションをもう 1 つ追加したり、ルールのないセクションの `auth` を別のものに変えたり、`[auth.*]` の読み取り先を変えたりでき、そのときは誰にも確認しません。すべての API に効かせたいルールは `[agent]` に書いてください。AWS SDK が自分でロールを取得するプロファイル（IAM Identity Center、`web_identity_token_file`、`credential_source`、`~/.aws/credentials` だけに書かれたロール）では、あなたが答えた後に SDK が `~/.aws/config` をもう一度読みます。**操作を不可能にするのは、その権限を持たないトークンやロールです。** `[auth.*]` の取得元に対する `kurama exec`、`env`、`token` は、誰にも確認せずにエージェントへトークンを渡します。

`operationId` だけではメソッドもパスもわからないため、kurama は API の定義で調べます。定義の取得に API の認証情報が必要な場合（`openapi_auth`）は、取得する前に、キャッシュした定義がどれだけ古くてもそれで判断します。キャッシュにないオペレーションは `error[API_SPEC_UNAVAILABLE]`（終了コード 1）で終わり、キャッシュした後に変わったオペレーションは、元のパスや、新しいパラメーターを理由に拒否されることがあります。どの場合も、`kurama api <API> --ops --refresh-spec` を実行してからやり直してください。その認証情報で定義を取得し、オペレーションを一覧にするコマンドで、エージェントも実行できます。パラメーターだけが変わったときは、呼び出し自体に `--refresh-spec` を付ければ足ります。あなたに確認した後、新しい定義でパラメーターを検査します。対象を `METHOD /path/{param}` の形で指定すれば、定義を調べる必要はありません。拒否対象のメソッドやパスへ移ったオペレーションについては、定義を取得し直してから確認します。あなたが答えるまで、リクエストは送りません。

エージェントの実行は、ストリームが何であっても非対話として扱われます。これは、ハーネスが疑似端末を与えるエージェントで意味を持ちます。TUI は開かず、stdout にはパイプのときと同じバイト列が出力され、進行表示が行を書き換えることも、MFA コードを尋ねることもありません。OAuth のログインと 1Password のプロンプトには影響しません。

```toml
[agent]
allow_methods = ["GET", "HEAD"]  # the default: what `kurama api` may send
allow_paths = []                 # empty: every path; `*` is any run of characters
deny_paths = ["/admin*"]         # matched against the URL path, never the query
exec_readonly = true             # the default: `exec` and `env` of an AWS profile attach ReadOnlyAccess, `console` asks

[api.github]
base_url = "https://api.github.com"

[api.github.agent]               # each key named replaces the [agent] one for this API
allow_methods = ["GET", "POST"]
```

GraphQL の呼び出しは、読み取りも含めてすべて POST です。`linear` などでは `[api.linear.agent]` に `allow_methods = ["GET", "POST"]` を書きます。これで mutation も許可されます。

パスは、送信するままの形と、サーバーが読み取りうる形（デコードし、`//` と `;x` を取り除いたもの）の両方でルールと照合します。`deny_paths` はどちらか一方でも一致すれば拒否し、`allow_paths` は両方の一致を必要とします。エンコードされた `..` は、どちらのルールがある場合も拒否します。サーバーがパスをどう振り分けるかを kurama がすべて知ることはできないので、`deny_paths` より `allow_paths` を優先し、エージェントには、拒否したい操作がそもそもできないトークンを渡してください。リクエストのメソッドの代わりにヘッダーが名指しするメソッド（`X-HTTP-Method-Override` など）も `allow_methods` と照合します。クエリや本文が名指しするもの（`_method=DELETE`）はわかりません。

エージェントの実行では、`db --execute --commit` のたびにあなたに確認します。セクションに `allow_write = true` があるときだけです。`--rollback` とすべての `--dry-run` では確認しません。ルールを試すには、自分で `kurama api <API> <TARGET> --dry-run` を実行します。エージェントがそのリクエストを送れるか、あなたに確認するか、拒否されるかと、その理由になったルールを表示します。`exec_readonly` のもとでは、AWS プロファイルの `exec` と `env` が受け取るロールに ReadOnlyAccess が付きます。`--full-access` を付けると、ロール本来の権限で使ってよいかをあなたに確認します。人の実行では何も変わりません。`console` も、サインインしたブラウザをエージェントが操作できるかもしれないので、あなたに確認します。`--readonly` を付ければ確認しません。IAM ユーザー、IAM Identity Center のプロファイル（ホーム画面が作るものを含む）、認証情報の取得元を自分で指定しているプロファイルには、kurama が ReadOnlyAccess を付けられるロールセッションがありません。そのためどちらも、本来の権限で使ってよいかをあなたに確認します。`exec` への許可は、表示したコマンドと、そのコマンドが起動するものすべてに及びます。`env` では、期限が切れるまで使える認証情報をエージェントが受け取ります。`~/.aws/config` に書いた `credential_process = kurama env <profile> --json` も、エージェントがそのツールを実行したときはこの制限を受けます。その行に `--full-access` を書いておくと、ツールが認証情報を必要とするたびに確認します。

## 監査ログ（`kurama audit`）
<!-- en: 7ecf759f616f -->

<p align="center">
  <img src="../assets/kurama-audit.webp" alt="kurama audit --watch の画面: エージェントの 7 件の呼び出しが新しい順に並び、それぞれの時刻、コマンド、対象、リクエスト、状態、所要時間が分かる。GitHub への POST と DELETE は refused と表示" width="100%">
</p>

実際の `diagnose` ではローカル CLI でも既定で UID、許可・拒否、リクエスト ID を記録します。診断結果の `request_id` と `kurama audit --json` の同じ項目を照合できます。実行名、ステート名、履歴の内容は記録しません。

`kurama mcp` が受けた `tools/call` ごとに、既定で `mcp` の記録が残ります。stdio でも HTTP でも同じです。`target` は既知のツール名（不明なら `unknown`）、`client` は `[mcp.clients]` に設定した名前（ある場合）、`decision` は次のいずれかです。

- `allow`: コマンドを起動しました。その後、コマンド自身の確認で拒否されることもあります。結果はコマンド自身の記録に残り、`call_id` が同じです。`ready` と `list_apis`、設定が不正で止まったコマンドには、コマンド自身の記録はありません。
- `deny`: サーバーが拒否し、何も実行していません。
- `interrupted`: 許可した呼び出しのコマンドが、終わらずに止まりました。`[mcp] call_timeout` に達した、クライアントまたはサーバーがいなくなった、コマンドを起動できなかった、のいずれかで、2 つ目の記録として残ります。

`call_id` はサーバーが作り、クライアントが送った値は使いません。`mcp` の記録には終了コードが付きません。

既定では、エージェントの実行による `api`、`exec`、`env`、`console`、`token`、`db`、`data`、`s3`、`obsidian` の各呼び出しと、ルールについてあなたに確認した `kurama config` のコマンドが、`~/.local/state/kurama/audit.jsonl`（パーミッション 600）に追記されます。下の例のように `[audit] enabled` で変更できます。記録される内容は次のとおりです。

- 時刻、コマンド、API・ソース・データベース・ワークスペース・S3 接続の名前（`s3 --aws-profile` の場合と、エージェントが設定にない名前やパスを渡した場合は `ad-hoc`）。`config` では、確認したセクション
- HTTP メソッド。OpenAPI の操作では展開前のルートを `route` に記録
- ステータス、終了コード、所要時間
- エージェントによる実行かどうかと、確認を受けた人の答え（`yes`、`no`、`timeout`、または確認できなかった理由。確認の内容は記録しない）
- `exec` のプログラム（引数は記録しない）
- `db` と `data` の SQL の SHA-256

直接指定したパスは記録しません。監査画面では固定ルートをコピーできます。ルートがない場合や未指定のパラメーターがある場合はコピーできません。

シークレット、ヘッダー、本文は一切書き込みません。`kurama audit [--since 12h] [--json]` でログを一覧表示できます。ログを書き込めない場合、kurama は警告を 1 つ出しますが、呼び出し自体は失敗しません。

`kurama audit --watch` は、エージェントが作業している間の呼び出しを新しい順に表示します。`/` に続けて入力した単語をすべて含む呼び出しだけに絞れます。長い語の一部にも一致します。使える単語は、実行した側（`agent`、`person`）、MCP クライアント、コマンド、対象、パス、結果（`ok`、`failed`、`refused`、`404` など）です。次の例では、エージェントが書き込もうとして `[agent]` ポリシーに止められています。

```text
┏ Calls 1/6  /agent refused ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃   UTC      CMD  TARGET REQUEST              STATUS      TOOK   ┃
┃ ▸ 08:01:01 api  pets   POST /v1/pets        refused     3ms    ┃
```

ここにない呼び出しも、実行されていないとは限りません。残るのは `max_bytes` のファイル 2 つ分で、タイトルに出る日付より前の記録はありません。自分の呼び出しは、`enabled = true` にしない限り `diagnose` しか入りません。読めない行は、表示せずに行数だけを知らせます。

```toml
[audit]
enabled = true         # every run; false: none; absent: agent calls, diagnoses and MCP decisions
max_bytes = 1048576    # the default: past it the log moves to audit.jsonl.1
```

## Step Functions の実行失敗を調べる
<!-- en: 9715b122752a -->

まずはオフラインで試せます。設定や認証情報を読まず、通信も監査ログへの書き込みも行いません。実行 ARN は指定できません。

```sh
kurama diagnose --sample
```

先頭の `"sample": true` がサンプルの目印です。`linked` ではイベントをたどり、失敗したステートを `Charge` と特定できます。`insufficient_evidence` ではステート開始の記録が最初のページに収まらず、ステートは null、確信度は unknown になります。別アカウントの `wrong_account` と別のローカル UID の `unapproved_caller` はどちらも `deny` です。

Standard ワークフローの実際の実行を調べるには、端末で ARN を指定して実行します。

```sh
kurama diagnose arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed --json
```

最初は、どの実行も診断できません。kurama は ARN のアカウントとリージョンに合うロールを持つ AWS プロファイルを探し、複数あればどれを使うかを尋ねます。続けて下のようなセクション（`states` は空）を表示し、`y` と答えると config.toml に追加して、そのまま診断に進みます。それ以降は、エージェントも同じステートマシンを診断できます。尋ねるのはセクションがないときだけです。すでにあるセクションは変更せず、エージェントの実行では尋ねずに拒否します。

ステート名は、`states` に追加するまで `withheld`（非表示）です。表示してよい名前だけを追加してください。ロールには、対象の実行 ARN に対する `states:DescribeExecution` と `states:GetExecutionHistory` の権限を付与します。`[mcp]` は任意です。この例では stdio で診断ツールだけを公開します。既存のツールを使う場合はリストに追記してください。HTTP では公開できません。自分で書いたセクションは `kurama config add --file FILE` で保存でき、すでに `[agent]` があるファイルにも追加できます。`uid` は `id -u` の結果です。

```toml
[agent.step_functions]
uid = 501
profile = "dev"
role_arn = "arn:aws:iam::123456789012:role/Dev"
state_machine_arn = "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders"
states = ["Charge"]

[mcp]
tools = ["diagnose_execution"]
```

端末がないときやエージェントの実行で設定がない場合や、実行ユーザー、ロール、アカウント、リージョン、ステートマシンが一致しない場合は、認証情報を取得する前に拒否します。拒否したときは合わないキーの名前を示します。`kurama config check` なら、実行しなくても確認できます。ここでは Touch ID での確認はしません。UID が同じクライアントは権限を共有します。起動方法と設定を信頼できる環境で使ってください。同じユーザーのシェルを操作できる場合、認証情報を子プロセスに渡す `exec` なども実行できます。

たとえば失敗イベントから ID `[6,5,4,3,2]` を順にたどって `Charge` を特定できても、根本原因は未確定です。履歴に証拠がない場合、取得範囲が足りない場合、表示が許可されていない場合はステート名を返しません。取得は直近100イベントの1ページ、各応答は1 MiB、認可後の処理は合計30秒が上限です。入出力や原因の原文、上流のエラー本文は返しません。Lambda やログの追加検索もしません。読み取りが拒否されたときは、待つ（`DIAGNOSIS_THROTTLED`）、もう一度実行する（`DIAGNOSIS_SESSION_EXPIRED`）、ロールの権限を見直す（`DIAGNOSIS_DENIED`）のどれが必要かをコードで示します。

対象は `arn:aws:states` の通常の実行 ARN で、ステートマシン名と実行名には半角英数字、ハイフン、アンダースコアを使えます。単純な Task、Lambda、Fail の履歴をたどれる場合のみステートを表示します。
