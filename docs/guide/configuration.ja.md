# 設定
<!-- en: 945f6a587a2d -->

[ガイド](README.ja.md) · [English](configuration.md)

kurama は `~/.config/kurama/config.toml` を読みます。別のファイルを使うには `KURAMA_CONFIG_PATH` を設定します。キーはすべて省略できます。このページで扱うセクションは次のとおりです。

- `[core]`: プロバイダーに依存しない設定
- `[aws]`: AWS の設定
- `[onepassword]`: 1Password CLI
- `[auth.<name>]`: AWS プロファイル以外の認証情報のソース（OAuth クライアントや、ほかで発行された API キーなど）
- `[api.<name>]`: それらのソースを使う API
- `[tui]`: 画面でマウスを使うかどうかと、SQL や jq をどの AI に尋ねるか（[ターミナル画面](tui.ja.md)）

`[openapi]` は [OpenAPI エクスプローラー](openapi.ja.md)、`[agent]` と `[audit]` は[コーディングエージェント](agents.ja.md)、`[mcp]` と `[obsidian]` は [MCP サーバー](mcp.ja.md)、`[data.*]` と `[s3.*]` は[ファイルと S3](data.ja.md)、`[db.*]` は[データベース](databases.ja.md)にあります。

不明なキーがあると、kurama はそのキーと行番号を示して `error[CONFIG_INVALID]` で止まります。`KURAMA_CONFIG_PATH` が存在しないファイルを指している場合も同じように失敗します。どちらの場合も、hint に使用中のファイルが示されます。

`kurama config check`（エージェントや CI 向けには `--json`）は、1 回の実行ですべての問題を列挙します。問題はセクションごとに 1 件ずつ、行番号と、失敗するコマンドが出すはずのコードを添えて示されます。使用中のファイルとそれが選ばれた理由、各 `openapi` 定義の状態も報告します。読むのはローカルファイルか URL のキャッシュだけで、何も取得しません。エラーに当たる問題が 1 つでもあれば、`CONFIG_INVALID` で終了コード 2 を返します。

ファイルに直接書かれたシークレットもエラーです。シークレットは[参照](#シークレットの参照)でだけ指定でき、エラーメッセージに値は出ません。

`config` のサブコマンドではファイルの編集もできます。

- `kurama config add --file FILE|-` は、ファイルの既存の内容の後ろに新しいセクションを追加します。互いを参照し合う複数のセクションもまとめて追加できます。ファイルにすでにあるセクションや、リテラルのシークレットは拒否します。
- `kurama config set PATH VALUE` は、セクション内のキーを 1 つ変更します。VALUE は TOML の値か、引用符なしの文字列（`debug`、`https://api.example.com`）で、配列は丸ごと置き換わります。`config set --file FILE|-` は、入力で指定したセクションを丸ごと置き換えます。
- `kurama config unset KEY...` はキーを削除し、既定値に戻します。
- `kurama config remove SECTION...` はセクションを削除します。残る API がまだ使っている `[auth.*]` の削除は拒否します。また、auth をそれを使っていた API と一緒に削除することもありません。
- `kurama config show [PATH]` と `config list [SECTION]` は、保存されている内容をリテラルのシークレットを伏せて出力します。

編集で変わるのは指定したものだけで、ほかの値、コメント、順序はそのまま残ります。結果全体を 1 度だけ検査してから、1 回で書き込みます。`--dry-run` は変更された行をリテラルのシークレットを伏せて出力し、何も書き込みません。エージェントがこの方法で自分のルールを変えようとすると、[先にあなたに確認します](agents.ja.md#確認の内容)。ファイルのパーミッションと、パスにあるシンボリックリンクは維持されます。読み取り専用にしたファイルは置き換えません。保存に失敗すると `CONFIG_WRITE_FAILED`（終了コード 1）になります。

`kurama preset` は、kurama がセクションを同梱しているプロバイダーを一覧表示します。

- GitHub（トークンまたは OAuth アプリ）
- Google Sheets、Docs、Drive
- Linear（API キーまたは OAuth アプリ）
- ElevenLabs、OpenAI、Fireworks（API キー）
- Slack（ボットトークン）
- Contentful（個人用アクセストークン）
- Jira（HTTP Basic による API トークン）
- Zendesk（OAuth の client credentials グラント）
- Backlog（クエリ文字列に入れる API キー）

`kurama preset setup <ID> [--set <key>=<value>]...` は、プリセットを 1 つ、何もない状態から最初の応答まで進めます。各手順を `done`、`planned`、`needs_action`、`failed`、`skipped` のいずれかで報告し、次に実行するコマンドを示します。

1. `config add` と同じ書き込み処理で、プリセットのセクションを追加します。TOML は省略せずに展開され、プリセット名のコメントが付くので、認証情報の送り先となる URL はすべてファイルを見れば分かります。ファイルの既存の内容とコメントは残ります。既存の `[auth.*]` は、その内容がプリセットと一致する場合に限って再利用します（足りないスコープは、同じ書き込みで追加します）。`--as` で API の名前を、`--auth-as` で認証の名前を変えられます。書き込みの前に、結果全体を検証します。`[api.*]` がすでにあればそのまま残すので、2 回目の実行は前回止まったところから再開します。`--set` で指定していないトークンやクライアントシークレットは、端末で尋ねます。トークンは手順 4 の読み取りで先に試します。プロバイダーが拒否したトークンはもう一度尋ね、応答が得られなければ何も保存せず、何も書き込みません。有効でも、その読み取りの権限がない（HTTP 403）トークンは保存します。すでに保存されているキーがあれば、Enter だけでそれを使えます。OAuth のクライアントシークレットは単独では試せないため、試さずに保存し、その旨を表示します。端末に人がいない実行は、終了コード 3 と実行すべきコマンドを示して止まります。
2. config.toml を読み直し、人の操作なしで認証情報を使えるかを示します（必要なログインは次の手順として示します）。
3. kurama の Agent Skill を `~/.claude/skills/kurama/SKILL.md` に書きます。
4. プリセットの例を 1 回の GET で送ります。この読み取りには `kurama api` と同じく `[agent]` ポリシーと監査ログが適用されます。

失敗は通常どおりのコードで報告します。1Password のロックは `SECRET_UNAVAILABLE`、ログイン未完了は `OAUTH_LOGIN_REQUIRED`、認証情報の拒否は `API_HTTP_ERROR` です。`--dry-run` はセクションを計画・検証して TOML を出力するだけで、何も書かず何も送りません。`--offline` は読み取り以外のすべてを行うため、トークンは試さずに保存します。権限を絞ったトークンを、プロバイダーが HTTP 401 で拒否する場合にも使えます。

```toml
[core]
log_level = "info"             # logs of kurama on stderr: off (default), error, warn, info, debug or trace; RUST_LOG wins

[aws]
# Optional: the proxy kurama's own STS requests go through (see "STS through a proxy" in docs/guide/aws.md).
sts_proxy = "socks5h://proxy.example.com:1080"

[aws.session_name]
# Role session name template. Placeholders: {prefix}, {profile}, {readonly}, {role}, {account}.
# {readonly} expands to readonly_indicator in readonly mode; otherwise it is
# removed together with one adjacent hyphen.
template = "{prefix}-{readonly}-{profile}"
prefix = "kurama"
readonly_indicator = "ro"

[aws.session_cache]
enabled = true      # Reuse MFA-authenticated IAM-user sessions (default)
duration = 43200    # Seconds; 900..=129600, independent of role duration

[onepassword]
enabled = true
cli_path = "op"
# Item with access_key_id, secret_access_key and a one-time password field.
item_name = "my-aws-credentials"
# Optional: vault to search. Required when using a 1Password service
# account (OP_SERVICE_ACCOUNT_TOKEN); narrows the search otherwise.
vault = "Agent"
# Optional: seconds op may take when nobody is at the terminal (default 30).
# Reaching it fails (SECRET_UNAVAILABLE, or MFA_PROVIDER_FAILED for a TOTP
# code) instead of hanging. With a terminal the approval takes as long as the
# person needs. Must be at least 1.
timeout = 30
# Optional: macOS keychain service holding a 1Password service account token, read
# for the current user and passed to op as OP_SERVICE_ACCOUNT_TOKEN, so an
# unattended run never waits for a biometric prompt. A token already in the
# environment wins. Add one with:
#   security add-generic-password -a "$USER" -s OP_SERVICE_ACCOUNT_TOKEN -w
service_account_keychain = "OP_SERVICE_ACCOUNT_TOKEN"

[onepassword.mappings]
# Optional: another item. The AWS keys are looked up by the profile's name,
# then by its source_profile; the one-time password by the MFA serial ARN,
# then by the user name in it.
work = "work-aws"

[auth.github]                  # an OAuth 2.0 source; the name must not be an AWS profile name
kind = "oauth"                 # optional: the default
grant_type = "authorization_code"   # or device_code, client_credentials
auth_url = "https://github.com/login/oauth/authorize"
token_url = "https://github.com/login/oauth/access_token"
client_id = "Iv1.xxxxxxxx"
client_secret = "op://Agent/GitHub OAuth App/client_secret"   # op://, aws-secrets://, aws-ssm:// or keychain://github
scopes = ["repo", "read:user"]
env_var = "GITHUB_TOKEN"       # kurama env / exec put the token here; default KURAMA_TOKEN
# redirect_port = 8080         # fixed loopback port; default: an ephemeral port

[auth.google]
kind = "oauth"
grant_type = "device_code"
issuer = "https://accounts.google.com"   # endpoints from OpenID Connect discovery
client_id = "..."
scopes = ["openid", "email"]

[auth.elevenlabs]              # an API key issued elsewhere: no grant, nothing cached
kind = "token"
token = "keychain://elevenlabs"   # the key you paste at `kurama login elevenlabs`; or op://, aws-secrets://, aws-ssm://. A literal is refused
header = "xi-api-key"          # holds the key alone; default Authorization, which holds "Bearer {token}"; `format` says otherwise
env_var = "ELEVENLABS_API_KEY" # kurama env / exec put the credential here; default KURAMA_TOKEN

[auth.jira]
kind = "token"
token = "op://Agent/kurama-jira/credential"
username = "me@example.com"    # instead of header/format: HTTP Basic, the credential as the password

[auth.backlog]
kind = "token"
token = "op://Agent/kurama-backlog/credential"
query = "apiKey"               # instead of header/format/username: the credential in this query parameter;
                               # an error message names the URL without its query

[auth.example-login]           # values for the environment of `kurama exec`: no request, no grant, nothing cached
kind = "secrets"
[auth.example-login.env]       # VARIABLE = reference; a literal, AWS_* and KURAMA_* are refused
SITE_USER = "op://Agent/<item-id>/username"
SITE_PASS = "op://Agent/<item-id>/password"
SITE_OTP = "op://Agent/<item-id>/one-time password?attribute=otp"

[api.github]
description = "GitHub REST API"
base_url = "https://api.github.com"
auth = "github"                # default: the [auth.*] with the same name, else no authentication
openapi = "https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json"
headers = { Accept = "application/vnd.github+json", "X-GitHub-Api-Version" = "2022-11-28" }
                               # sent with every request, the explorer's too, and for a description or GraphQL
                               # introspection on the origin of base_url; -H replaces one of the same name in a call.
                               # Authorization and other credential headers are CONFIG_INVALID, and so is a
                               # value that is not printable ASCII on one line

[api.internal]
base_url = "https://api.example.com"
openapi = "~/specs/internal-swagger.yaml"   # a local file (absolute or ~): OpenAPI 3.x or Swagger 2.0, JSON or YAML
# openapi = "https://api.example.com/openapi.json"
# openapi_auth = true          # fetch the URL with the API's own credential; it must be on the origin of base_url
# max_response_bytes = 1073741824   # the longest response that is read, of openapi's URL too; default 268435456 (256 MiB), none with --output
auth = "google"                # a source with a different name than the API

[api.apigw-dev]                # an AWS API: requests are SigV4-signed with the profile's role credentials
description = "Member API dev"
base_url = "https://abc123.execute-api.ap-northeast-1.amazonaws.com/prod"
aws_profile = "dev"            # exclusive with auth
# service = "execute-api"      # only when the host does not name them (a custom domain);
# region = "ap-northeast-1"    # --service / --region on the command line win
```

STS へのリクエストは、選んだプロファイルが得るリージョン（自身のもの、なければ `[default]` のもの）で署名します。どちらもなければ `source_profile` のリージョンを使います。ロールのセッション期間は `~/.aws/config` の `duration_seconds` から取ります（ない場合は 3600 秒）。ロールの信頼ポリシーが外部 ID を求める場合に備え、`external_id` も送ります。読み取り専用モードでは `arn:aws:iam::aws:policy/ReadOnlyAccess` を付与します。

認証情報の取得元を自分で指定しているプロファイル（`web_identity_token_file`、`credential_source`）のロールと、`~/.aws/credentials` だけに書かれたロールは、AWS SDK が引き受けます。1Password のアイテムやほかのプロファイルのキーでは署名しません。`source_profile` をたどった先がこのようなプロファイルになるロールも同じです。`credential_source = Environment` のロールはキーを得られません。kurama が先に自身の環境から AWS の変数を消すためです。SDK は `role_session_name` と、トークンファイルを使う場合を除いて `external_id` を送ります。`duration_seconds`（セッションは 1 時間）、MFA コード、ポリシーは送らないため、`--readonly` は拒否されます（`PROFILE_INVALID`）。

`sso_account_id` と `sso_role_name` のあるプロファイルは、IAM Identity Center からロールを得ます。`sso_session` を使う形と、`sso_start_url` を自分で持つ形のどちらにも対応します。このようなプロファイルは、[ホーム画面](tui.ja.md)で開始 URL から作れます。ログインがないか期限が切れているとき、端末で実行したコマンドはブラウザーを開き、そこで承認されると続きを実行します。数分たっても承認がなければ終了します。`kurama login NAME` で先にサインインしておくこともできます。`--force` を付けると、ログインがまだ有効でも取り直します。`--no-browser` を付けると、別のマシンで入力するためのページとコードを表示します。端末のない実行とエージェントの実行は何も開かず、終了コード 3 で終わって `kurama login NAME` を示します。`kurama status` はアカウント、ロール、ログインの残り時間を表示します。

ログインは `~/.aws/sso/cache` のファイルで、AWS CLI と AWS SDK も読み書きします。`aws sso login` と kurama は互いのログインを使います。`sso_session` のログインは、IAM Identity Center がセッションを終わらせるか、`kurama logout NAME` を実行するまで、人の操作なしで更新します。`kurama logout NAME` はセッションを終わらせ、そのログインを使うすべてのプロファイルからログアウトします。AWS CLI でもログアウトした状態になります。それまでに渡したロールの認証情報は、期限が来るまで有効です。AWS CLI も `~/.aws/cli/cache` に保存しています。`kurama logout --all` はこのログインを残し、ログアウトするコマンドを表示します。`sso_session` と `sso_region` を同じプロファイルに書くなど、AWS SDK が受け付けない設定は、`kurama status --ready` と実行時のエラーが理由を示します。このようなプロファイルにほかのキーで署名することはなく、ロールの権限を絞り込む手段もないため、`--readonly` はここでも拒否されます。

AWS プロファイルは `~/.aws/config` と `~/.aws/credentials` にあるものです。リージョンと、認証情報の取得元に関する設定（`role_arn`、`source_profile`、SSO の設定など）が両方にあるときは、AWS CLI と同じく `~/.aws/credentials` の値を使います。`mfa_serial`、`duration_seconds` と、kurama が送る `external_id` は、`~/.aws/config` のものだけを使います。`~/.aws/credentials` にだけある名前に、1Password のアイテムで署名することはありません。`source_profile` に指定したプロファイルがロールで、アクセスキーも持つ場合は、そのキーで署名します。先にそのロールを引き受けることはありません。`role_arn` のないプロファイルは IAM ユーザーとして使います。AssumeRole はせず、そのプロファイルが署名に使う長期キー（`[onepassword]` / `[onepassword.mappings]` の 1Password アイテム、なければ `~/.aws/credentials` にあるそのプロファイル自身のエントリ）を、セッショントークンなしで `env` がエクスポートし、`exec` が渡します。`mfa_serial` があれば代わりに MFA セッション（MFA コードで GetSessionToken）を取得し、ほかの MFA セッションと同じくキャッシュして再利用します。このようなプロファイルには絞り込む対象のロールセッションも、コンソールにサインインするためのロールセッションもないため、`--readonly` は拒否され（`PROFILE_INVALID`）、`console` も拒否されます（`KIND_UNSUPPORTED`）。`kurama status` では `"auth": "iam_user"` として表示されます。

`issuer` は `auth_url` / `token_url` / `device_auth_url` の明示的な指定と同時には使えず、`auth` は `aws_profile` と同時には使えません。これらの URL と、ディスカバリードキュメントが示す各エンドポイントは、`https://` でなければなりません。`http://` は `localhost` かループバックアドレスに限って受け付けます。それ以外では、グラントの認証情報（クライアントシークレット、コード、リフレッシュトークン、デバイスコード）が平文でネットワークを流れてしまうためです。ソースが受け付けるキーは `kind` で決まり、もう一方の種類に属するキーは行番号付きで拒否されます。

OpenID Connect Discovery を使う場合は、パスや末尾のスラッシュも含め、プロバイダーが示す `issuer` と同じ値を設定してください。応答に `issuer` がない場合や設定値と一致しない場合は、クライアントシークレットを取得したり、応答内のエンドポイントを使ったりする前に処理を中止します。

`kind = "token"` のソースには、グラントもトークンストアのエントリもありません。`kurama api` は呼び出しのたびに参照を読み、認証情報を送ります。送り方は、`header` に入れる（形は `format` で決まる）、`username` と組み合わせて HTTP Basic で送る、`query` パラメーターに入れる、の 3 通りです。401 の後に再試行はしません。このソースでは次のようになります。

- `kurama token` は値を出力します。
- `kurama env` と `kurama exec` は値を `env_var` に入れます。
- `kurama login` と `kurama logout` は何もしません。
- `kurama status` はシークレットを解決しないため、`not_checked` と報告します。

`token = "keychain://<source>"` と書くと、貼り付けたキーを使います。

- `kurama login <source>` は、config.toml に書かれた送り先のホストを示してから、キーを画面に出さずに尋ね、ログインキーチェーンに保存します。すでにあるキーはそのまま残ります。`--force` を付けると新しいキーを尋ねるので、プロバイダーがキーを拒否したときはこれを使います。何も入力せずに Enter を押すと、今のキーが残ります。
- `kurama logout <source>` は、セクションがなくなっていてもキーを削除します。`kurama logout --all` は削除せず、残したことを知らせます。
- `kurama status` は `stored`、`none`、`stored, macOS asks`（アップグレード後、[読み取りを許可](aws.ja.md#キーチェーンのプロンプトと無人実行)するまで）、`unreadable` のいずれかを示します。`--ready` を付けると、キーを尋ねるコマンドも示します。
- エージェントの実行では、`kurama api` と `kurama exec` はキーを使えます。キーを出力することになる `kurama token` と `kurama env`、キーを削除する `kurama logout` は拒否されます。

`kind = "secrets"` のソースは、複数のシークレットを環境変数で受け取るコマンドのためのものです。たとえば、ブラウザー自動化ツールがログイン画面を通過する場合に使います。`kurama exec` か `kurama env` の実行時に `env` 配下の参照をすべて読み、すべて読めてからコマンドを起動します。読めない参照があれば、最初の 1 つの `SECRET_*` コードで失敗します。1 つの 1Password アイテムのフィールドは 1 回の `op` 呼び出しで読み、`?attribute=otp` の参照は実行のたびに新しく読みます。このソースでは次のようになります。

- `kurama exec <source> -- <cmd>` はすべての変数を設定して `<cmd>` を実行し、`kurama env` はそれらをシェルにエクスポートします。
- `kurama token`、`console`、`--readonly` は拒否され（`KIND_UNSUPPORTED`）、`[api.*]` の `auth` にも使えません（`CONFIG_INVALID`）。
- `kurama login` と `kurama logout` は何もしません。
- `kurama status` は変数名だけを `not_checked` として表示し、値は表示しません。

`kurama exec` は親プロセスの `OP_SERVICE_ACCOUNT_TOKEN` を除いてから、選択したソースの変数を設定します。ソース側で同名の変数を明示的に指定することはできます。ほかの環境変数は引き継がれる場合があり、実行したコマンドは受け取った値を出力できます。自律型エージェントには専用の OS アカウントを用意し、ロールと保管庫へのアクセスを必要最小限に絞ってください。重要な操作には、エージェントから独立した承認手続きを設けてください。

## シークレットの参照
<!-- en: a5d0b818b001 -->

`[auth.*] client_secret`、`[auth.*] token`、`[auth.*.env]` の各値、`[db.*] username`、`[db.*] password`、`[mcp]` と `[mcp.clients.*]` のトークンには、シークレットの保管場所への参照を使います。

```
op://<vault>/<item>/<field>
aws-secrets://<aws-profile>/<secret-id>[?region=<region>][#<json-key>]
aws-ssm://<aws-profile>/<parameter-name>[?region=<region>]
keychain://<source>
```

`op://` は 1Password CLI を通して読みます。AWS の 2 つの形式は、AWS プロファイルのロールで Secrets Manager と Parameter Store を読みます。経路は `kurama env` と同じ AssumeRole です。1 回の実行の中では、同じプロファイルを指すトンネル、IAM トークン、参照がいくつあっても、ロールを引き受けるのは 1 回だけです。`SecureString` は常に復号されます。

`#<json-key>` は、JSON 形式の `SecretString` からトップレベルの文字列を 1 つ取り出します。RDS のマネージドシークレットがこの形です。その中の 2 つのキーを読んでも `GetSecretValue` は 1 回で済みます。より一般には、どのストアに保管されていても、各シークレットは 1 プロセスにつき 1 回しか読みません。そのため、1Password の 1 つのアイテムの 2 つのフィールドを読んでも、`op item get` は 1 回、生体認証のプロンプトも 1 回です。

リージョンは ARN、`?region=`、AWS プロファイルの順に決まります。

`keychain://<source>` は、`[auth.<source>]` のために貼り付けたキーです。使えるのは、そのセクションの `token` と `client_secret` だけです。`kurama login <source>` がキーを尋ね、ログインキーチェーンのサービス `kurama-secret` に保存します（Linux ではデスクトップのキーリング）。config.toml にキーそのものを書くことはありません。だれが読み取れるかは [SECURITY.md](../../SECURITY.md) にあります。

これ以外の値は行番号付きで拒否されます。シークレットそのものかもしれない値は表示しません。名前を直接書けるのは `[db.*] username` だけです。

`kurama status`、`--dry-run`、シェル補完では何も解決しません。解決した値をファイル、ログ、エラーメッセージに書き込むこともありません。
