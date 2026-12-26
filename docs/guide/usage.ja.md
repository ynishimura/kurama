# コマンド
<!-- en: 1c2872585820 -->

[ガイド](README.ja.md) · [English](usage.md)

シェル、AWS、API、設定のコマンドを例で示します。ほかは[ファイルと S3](data.ja.md)、[データベース](databases.ja.md)、[コーディングエージェント](agents.ja.md)（`audit`、`diagnose`）、[MCP サーバー](mcp.ja.md)にあります。

```bash
kurama                       # TUI: pick a profile (needs a terminal)

kurama env dev               # assume the role and export the credentials into this shell
kurama env prod --readonly   # attach the ReadOnlyAccess policy to the session
kurama env dev --json        # credential_process JSON on stdout, no shell changes
kurama exec dev -- aws s3 ls  # run one command with the credentials; this shell is unchanged
kurama console prod          # assume the role and open the AWS console
kurama console prod --no-browser   # print the sign-in URL on stdout instead, for a browser on another machine

kurama login ops             # get and cache an MFA session now (no-op while one is valid)
kurama login ops --force     # replace the cached session
kurama login corp            # SSO profile: sign in to IAM Identity Center now (no-op while the login is valid)
kurama status                # profiles, sources and APIs with their state; * marks what this shell holds
kurama status --json         # the same as one JSON array
kurama config check          # every problem in config.toml at once; no secret store, keychain or network
kurama config show auth.github   # the saved values, literal secrets redacted (list, path: sections, the file)
kurama config add --file new.toml   # append sections, checked whole first; --dry-run writes nothing
kurama config set core.log_level debug       # change one key in place; set --file replaces whole sections
kurama config remove api.old   # remove sections (unset removes keys); an [auth.*] an API still uses is refused
kurama preset                # the bundled provider presets (GitHub, Google, Linear, ElevenLabs, OpenAI, Slack, Contentful, Fireworks, Jira, Zendesk, Backlog); reads no configuration
kurama preset setup github --dry-run  # its TOML, checked with the file; nothing written or sent
kurama preset setup github   # asks for the token, tries and keeps it; add (or keep), check, Claude Code Skill, first read; resumable
kurama preset setup github --set secret=op://Agent/kurama-github/credential  # with a token 1Password has: nothing is asked
kurama logout ops            # remove the cached MFA session of the profile's MFA device
kurama logout --all          # remove the MFA session of every profile and the token of every source

kurama login github          # OAuth source: run the grant and store the token (no-op while valid)
kurama login github --no-browser   # print the authorization URL instead of opening the browser
kurama token github          # print the access token (refreshed when needed)
kurama token github --fingerprint   # sha256:<hex> of the token: same value or not, without printing it
kurama api github /user --jq .login          # one request with the bearer token
kurama api github "POST /repos/o/r/issues" -d '{"title":"x"}' --json
kurama api apigw-dev /items                  # SigV4-signed with the aws_profile's role credentials
kurama api github            # the OpenAPI explorer (needs openapi under [api.github])
kurama api ./openapi.yaml    # the same for a description file, without a section or a credential
kurama api github --ops issues               # operations of the description matching "issues"
kurama api github issues/create --describe   # parameters, request/response shapes, scopes, example command
kurama api github issues/create --schema     # the JSON contract an agent builds calls from
kurama api github --skill                    # an Agent Skill (SKILL.md) for the API
kurama api github issues/create -P owner=o -P repo=r -d '{"title":"x"}'
kurama api github --refresh-spec             # fetch the description again
kurama env github            # export the token into its env_var (GITHUB_TOKEN)
kurama exec github -- gh api /user
kurama exec github --env-var GH_TOKEN -- gh api /user   # under the name the command reads

kurama unset                 # remove the variables kurama exported from this shell

kurama agent                 # the first page for agents and scripts: rules, examples, the topics
kurama agent setup           # one topic; `all` prints every page
kurama agent --skill         # an Agent Skill that tells an agent to read it first
kurama agent install         # write it and one Skill per API under ~/.claude/skills
kurama agent --json          # every subcommand, argument and exit code as one JSON catalog
```

エージェントやスクリプト向けの[自動化ガイド](../agents/kurama/start.md)は、作業ごとの例を載せた 1 ページから始まります。続く章に、コマンド、JSON のフィールド、終了コード、`[auth.*]` ソースや `[api.*]` プロファイルの追加方法があります。`kurama agent` はインストール済みのバイナリからこのガイドを出力するので、エージェントはどのマシンでも、実際に動かしているバージョンの説明を読めます。ほかに 2 つの形式もあります。

- `kurama agent --json` は、すべてのサブコマンドと引数、終了コードを 1 つの JSON ドキュメントとして出力します。内容はバイナリ自身の定義から読み取ります。
- `kurama agent --skill` は、まずガイドを読むようエージェントに指示する Agent Skill（`SKILL.md`）を出力します。

Claude Code が見つけられる場所に Skill をインストールするには、次のようにします。

```bash
kurama agent install    # kurama/SKILL.md and kurama-api-<name>/SKILL.md under ~/.claude/skills
```

`agent install` は内容が変わったファイルだけを書き込み、ほかのディレクトリには触れません。定義を持たない API は理由を示して飛ばします。ほかに `--dir DIR`、`--offline`（キャッシュ済みの定義だけを使う）、`--dry-run`、`--json` も指定できます。

## シェルへのエクスポートとコマンドの分離
<!-- en: 02560d43a77d -->

AWS プロファイルの場合、`kurama env` は `AWS_ACCESS_KEY_ID`、`AWS_SECRET_ACCESS_KEY`、`AWS_SESSION_TOKEN`、`AWS_SESSION_EXPIRATION`、`AWS_REGION`、`AWS_DEFAULT_REGION` をエクスポートします。あわせて `KURAMA_AWS` にプロファイル名を設定し、読み取り専用モードでは `AWS_READONLY_SESSION` も設定します。シェル統合を使わない場合は、`eval "$(command kurama env dev)"` で同じことができます。

切り替えのたびに、まず古い認証情報とプロファイルの変数を削除します。`AWS_CREDENTIAL_EXPIRATION` と `AWS_DEFAULT_PROFILE` も対象です。`AWS_CA_BUNDLE` は TLS を制御する変数なので残します。

`[auth.*]` ソースの場合、`kurama env` はトークンをソースの `env_var` にエクスポートします。`kind = "secrets"` のソースでは、各シークレットをそれぞれの変数にエクスポートします。あわせて `KURAMA_AUTH` にソース名を、`KURAMA_AUTH_VAR` に変数名を（空白区切りで）設定します。`kurama unset` は設定を読まず、`KURAMA_AUTH_VAR` にある変数を消します。そのため、設定で変数の名前を変えたり削除したりした後でも、設定ファイルを読み込めないときでも使えます。

`kurama exec` は同じ変数を 1 つのコマンドにだけ設定し、自身をそのコマンドに置き換えます。終了コードとシグナルはコマンド自身のものになります。

## AWS コンソール
<!-- en: 9710a02f78b4 -->

`kurama console` はサインイン URL をブラウザにだけ渡し、どこにも出力しません。この URL は、15 分のあいだ、開いた人をそのロールでサインインさせるためです。ブラウザが開かないときや、ブラウザが別のマシンにあるときは、`--no-browser` を付けると URL を stdout に出力します。エージェントの実行ではこれを拒否し、ブラウザで開くときも先にあなたに確認します。コンソールは、`~/.aws/config` のプロファイルの `region` で開きます。プロファイルに `region` がなければ `[default]` の `region` を使い、どちらにもなければコンソールが選びます。コンソールのサインインは、ロールの認証情報の有効期間（既定では 1 時間）だけ続きます。延ばすには、`~/.aws/config` のプロファイルに `duration_seconds` を書きます（ロールが許す長さまで）。

## 終了コードとエラー出力
<!-- en: 9e0f91c1a49a -->

失敗すると、stderr に `error[CODE]: message` の行が 1 行出力され、場合によってはその後に `hint:` の行が続きます。

| 終了コード | 意味 |
| --- | --- |
| `0` | 成功 |
| `1` | ツールのエラー（ネットワーク障害、jq のエラー） |
| `2` | 使い方の誤り: 不明なプロファイルや API、不正な設定、ソースの種類が対応していない動詞、TUI 用の端末がない、`exec` が起動できないコマンド。不正な引数では `error[CODE]` の行は出ず、clap の使い方の説明が出力されます。ただし、サブコマンドが使い方のエラーを自分で報告する場合は除きます（`kurama agent --json` の `usage_error`） |
| `3` | 人の操作が必要です。hint に従ってください（端末での `kurama login <source>` や `kurama preset setup <ID>`、`op signin`、キーチェーンのロック解除） |
| `4` | リモート側がリクエストを拒否しました: AWS、認可サーバー、または 2xx 以外の HTTP ステータス |

`exec` は起動したコマンド自身の終了コードを返します。`Ctrl-C`、SIGTERM、SIGHUP を受け取ると、起動した `op` や `session-manager-plugin` も含めて 1 秒ほどで終了し、シェルには 128 + シグナル番号（`Ctrl-C` なら 130）が渡ります。例外は `db` と `data` のステートメントを実行している間の `Ctrl-C` だけで、ステートメントを止めて `error[DB_FAILED]` または `error[DATA_FAILED]` として報告します。SIGTERM と SIGHUP は、このときも実行を終了します。

stderr に出るのは、kurama 自身の行（`# ...`）と、エラーとそのヒントです。ログは `RUST_LOG` か `[core] log_level` を指定したときだけ出ます。`KURAMA_LOG_FORMAT=json` を設定すると、ログが 1 行 1 つの JSON オブジェクトになります。`RUST_LOG` には `target=level` の指定をカンマ区切りで書きます（`kurama=debug,hyper=trace`）。レベルだけを書くと全ターゲットに適用され、ターゲットだけを書くとそのターゲットのすべてのログが出ます。レベルとして読めない指定は stderr に示したうえで無視します。AWS SDK の `trace` のログには秘密の値が入ることがあるため、出力しません。stdout に出るのはデータだけです。エクスポート用のスクリプト、JSON、ステータスの表、または `exec` で実行したコマンドの出力です。
