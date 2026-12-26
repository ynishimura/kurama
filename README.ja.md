<!-- en: 125f9123cb5a -->
<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/?lang=ja"><img src="docs/assets/kurama-cover.png" alt="Kurama 鞍馬 — AWS、API、SQL" width="100%"></a>
</h1>

<p align="center">
  <strong>ターミナルからも、AI エージェントからも。AWS ロールの切り替え、API 呼び出し、データ分析をひとつに。</strong><br>
  Kurama は macOS と Linux で動く Rust 製の CLI です。対話式のターミナル画面も使えます。
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="https://ynishimura.github.io/kurama/?lang=ja#watch">デモを試す</a> ·
  <a href="#クイックスタート">クイックスタート</a> ·
  <a href="#コーディングエージェントのために">エージェント連携</a> ·
  <a href="#設定">設定</a> ·
  <a href="https://ynishimura.github.io/kurama/commands.html">コマンド一覧</a>
</p>

**まずは認証情報なしで試せます。** Homebrew でインストールして、組み込みのガイドを表示します。ここまでは AWS アカウントも API キーも不要です。

```sh
brew install ynishimura/tap/kurama
kurama agent
```

[ほかのインストール方法](#インストール) · [動作環境](#動作環境) · [最新リリース](https://github.com/ynishimura/kurama/releases/latest)

<a href="https://ynishimura.github.io/kurama/?lang=ja#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.png">
    <img src="docs/assets/kurama-tour.gif" width="100%" alt="GitHub のユーザー情報、dev ロールの AWS アカウント、CSV の発送済み注文の合計を順に表示するデモ。">
  </picture>
</a>

*デモには架空のデータを使っています。[デモページ](https://ynishimura.github.io/kurama/?lang=ja#watch)では例を選んで、一時停止、再生、コマンドのコピーができます。*

## 機能
<!-- en: 86c5efe4a49f -->

| やりたいこと | コマンド | 設定と使い方 |
| --- | --- | --- |
| プロファイルを探し、リージョンを確認してロールを切り替える | `kurama` を開いて `Ctrl-K` | [TUI モード](#tui-モード) |
| 指定したアカウントで AWS CLI を実行する | `kurama exec dev -- aws s3 ls` | [AWS プロファイルと MFA](#設定) |
| 選んだロールで AWS コンソールを開く | `kurama console dev` | [シェルとコンソール](#使い方) |
| GitHub のユーザー名を確認する | `kurama api github /user --jq .login` | 不要。[初回だけトークンを尋ねます](#最初の切り替え) |
| API を試して再実行用のコマンドをコピーする | `kurama api github` | [OpenAPI エクスプローラー](#openapi-エクスプローラー) |
| 内蔵の DuckDB で行数を数える | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [CSV、JSONL、Parquet](#ファイルの分析) |
| バケットの中身を見る | `kurama` のあと `s` | [S3 の閲覧](#s3-の閲覧) |
| データベースのテーブルを一覧表示する | `kurama db app --tables` | [SQLite、PostgreSQL、MySQL、Aurora DSQL](#データベース) |

`dev` と `app` は設定済みの名前に読み替えてください。`kurama status` で一覧を確認できます。ローカルファイルの集計には、手元のファイルのパスを指定します。

<details>
<summary>TUI と OpenAPI エクスプローラーの操作を GIF で見る</summary>

<p align="center">
  <img src="docs/assets/kurama-tui.gif" alt="kurama のホーム画面。AWS プロファイル、API、データベース、バケット、ファイルが 1 つの一覧に並び、google で検索する。続いて Ctrl-K で app データベースをデータベースエクスプローラーで開いてテーブルをプレビューし、GROUP BY クエリを実行する" width="100%">
</p>

<p align="center">
  <img src="docs/assets/kurama-explorer.gif" alt="OpenAPI エクスプローラーが Swagger Petstore のオペレーションをリクエストとレスポンスの形とともに一覧表示して絞り込み、続いて JSONPlaceholder に id 1 で users/get を送り、結果を jq で絞り込む" width="100%">
</p>

</details>

## コーディングエージェントのために
<!-- en: f51e661133fe -->

**「いま使っている GitHub アカウントは？」** とエージェントに聞いてみましょう。`github` API を設定しておくと、送信前にリクエストの内容を確認し、ユーザー名だけを取り出せます。

```sh
kurama api github /user --dry-run --json
kurama api github /user --jq .login
```

- **`kurama api` は Kurama が認証を担当します。** プロンプトにトークンを貼らずに API を呼び出せます。ただし、応答自体に機密情報が含まれることがあります。`--jq` で必要な項目を選び、共有前に結果を確認してください。
- **`kurama exec` は起動したコマンドに認証情報を渡します。** コマンドとその子プロセスは環境変数から認証情報を読めます。信頼できるコマンドと必要最小限のロールを選んでください。元のシェルの環境は変わりません。

無人実行する場合は、[エージェント向けのガードレール](#エージェント向けのガードレールagent)、[監査ログ](#監査ログkurama-audit)、[MCP サーバー](#mcp-サーバーkurama-mcp)も参照してください。

<details>
<summary>コマンドの調べ方、Claude Code のスキル、エラー処理</summary>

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

</details>

## クイックスタート
<!-- en: ccc0b8bdcef4 -->

インストールしたら、やりたいことに合わせて始めましょう。

- **API** — `kurama api github /user` を実行します。初回だけ kurama が[トークンを尋ね](#最初の切り替え)、続けて結果を表示します。次のリクエストは `--dry-run --json` で事前に確認できます。
- **AWS** — シェルごと切り替える場合は [zsh 連携](#インストール)を有効にします。1 コマンドだけなら `kurama exec dev -- <command>` を使います。以下の例では既存のロール名を `dev` としています。
- **ローカルデータ** — [手元のファイルに SQL を実行](#ファイルの分析)できます。クラウドの設定は不要です。

### 動作環境
<!-- en: 2f61e8745391 -->

kurama は macOS と zsh（macOS の既定のシェル）を対象にしています。MFA セッションキャッシュ、OAuth トークン、貼り付けた API キーの保存先は、ログインキーチェーンです。

Linux（`x86_64` と `aarch64`、glibc）でもビルドと実行ができます。既定では MFA セッションと OAuth トークンを毎回取得します。`KURAMA_SESSION_STORE` で保存先を指定すると、次の実行でも使えます。

- `export KURAMA_SESSION_STORE=kernel`: Linux カーネルのメモリ（ユーザーごとの永続キーリング）に保存します。デスクトップもパッケージも不要で、SSH やエージェントからも使えます。同じユーザーのプログラムはどれも中身を読み取れます。MFA セッションとトークンは期限が来ると消えます。リフレッシュトークン付きのトークンは `kurama logout` まで残ります。再起動するか、kurama を 3 日間使わないとすべて消えます。Docker の既定の seccomp プロファイルでは使えません。コンテナに使用を許可すると、ホストや他のコンテナの同じユーザー ID とキーリングを共有します。
- `export KURAMA_SESSION_STORE=secret-service`: 信頼できるデスクトップのキーリングに保存します。`libsecret-tools` と GNU coreutils を導入し、Secret Service の既定のコレクションを解錠してください。同じコレクションにアクセスできる他のアプリからも読み取れる場合があります。SSH、エージェント、標準入力が端末でない場合には利用しません。Linux では、貼り付けたキーを保存できるのはここだけです。そのため、こうした実行では 1Password や AWS への[参照](#シークレットの参照)を使ってください。

`kurama login` が保存したものを `kurama logout` で削除できるように、シェルの設定ファイルに書いておきます。設定の解除だけでは削除されません。macOS ではこの変数は無視されます。

保存しない場合も、平文のキャッシュは作成しません。`kurama login` はログインできることを確認して終了コード 0 で終わり、セッションやトークンがそのコマンドの間だけ有効であること、その理由と対処を表示します。指定した保存先が使えない場合（ロック中、未導入、カーネルの拒否、容量不足、デスクトップで 8192 バイト、カーネルで 32767 バイトを超えるトークン）、`kurama login` は終了コード 3 で終わります。`kurama status` は同じ理由とともに `not kept` と表示します。また 1Password のサービスアカウントトークンは `OP_SERVICE_ACCOUNT_TOKEN` から渡す必要があります。

[Linux のスモークテスト](.github/workflows/linux-smoke.yml) はリリース処理の成功後または手動実行時に、両アーキテクチャの最新安定版でローカル SQL、エージェント用 JSON、端末なしの起動、zsh の補完登録を検証します。Bash、jq、coreutils、zsh がある Linux では、リポジトリのルートから `bash .github/scripts/linux-smoke.sh /path/to/kurama` で再現できます。

Alpine Linux（x86_64、aarch64）向けに [musl の動的リンクによるソースビルド](docs/development/setup.md#alpine-linux) を試験的に用意しています。musl 版バイナリは配布していません。Windows は未対応です。

必要なものは、つなぐ相手によって変わります。API キーには 1Password も AWS も要りません。kurama がキーを尋ね、保存します。

- AWS を使う場合: 会社の IAM Identity Center の開始 URL（start URL）。[ホーム画面](#tui-モード)がサインインし、プロファイルを作ります。`~/.aws/config` にすでにあるものも使えます。ロールのプロファイルとその元になる認証情報へのアクセス、SSO プロファイル、自身のキーをそのまま認証情報とする IAM ユーザーのプロファイル（`role_arn` なし）のいずれでも構いません
- 任意: `op://` シークレットと、MFA コードの自動入力のための [1Password CLI](https://developer.1password.com/docs/cli/)（`op`）。アイテムの用意は[設定](#設定)で説明します。アイテムがなければ、kurama が端末で[コードを尋ねます](#mfa-セッションキャッシュ)

### インストール
<!-- en: 53ab896bd812 -->

リリースごとに、macOS（Apple シリコンと Intel）と Linux（x86_64 と arm64）向けのビルド済みバイナリを公開しています。

```bash
brew install ynishimura/tap/kurama
# or, without Homebrew, into ~/.cargo/bin:
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/ynishimura/kurama/releases/latest/download/kurama-installer.sh | sh
```

ソースからビルドするには、[rustup](https://rustup.rs) で入れた Rust ツールチェーン（1.95.0 以降）と、`PATH` に通した `~/.cargo/bin` が必要です。

```bash
git clone https://github.com/ynishimura/kurama.git
cd kurama
cargo xtask install-signed        # -> ~/.cargo/bin/kurama
```

`install-signed` はバイナリをビルドし、固定のローカル ID で署名してインストールします。続いてログインキーチェーンのパスワードを一度だけ尋ねます。これで、このビルドが kurama の使うキーチェーン項目を読めるようになります。以後は再ビルドしてもダイアログは出ません。最初の一度だけ必要な証明書の準備は `docs/development/setup.md` にあります。`cargo install --locked --path . --features bundled-duckdb` でもインストールできますが、署名が置き換わるため、キーチェーンがまた尋ねてきます。

開発時の既定の `cargo build` は DuckDB をコンパイルせず、`mise run setup` がダウンロードして検証した公式のビルド済みライブラリにリンクします。`--features bundled-duckdb` を付けると、リリースと同じく DuckDB をコンパイルします。`--no-default-features` は DuckDB と httpfs のダウンロードを省き、AWS、API、データベース、S3、TUI は引き続き使えます。詳しくは[開発用ビルド](docs/development/setup.md#development-builds)を参照してください。

Bash では `~/.bashrc` に `eval "$(kurama init bash)"` を追加します。`kurama env` と `kurama unset` が現在のシェルに反映され、単純な単語をオフラインで補完できます。補完だけを出力するには `kurama init bash --completion-only` を使います。

zsh では、`~/.zshrc` の `compinit` より後に 1 行追加します。

```zsh
eval "$(kurama init zsh)"
```

この行は `kurama` というシェル関数を定義し、エクスポートした認証情報が今のシェルに入るようにします。タブ補完も登録します。新しいシェルを開いて確かめてください。

```bash
kurama --version
whence -w kurama   # kurama: function
```

タブ補完の対象は次のとおりです。

- `env`、`exec`、`login`、`logout`、`status` の認証情報ソース名
- `console` の AWS プロファイル名と、`token` の認証ソース名
- `api` の API 名とオペレーション ID、`db` のデータベース名、`data` のワークスペース名
- ファイルを受け取るコマンドではファイル名: `kurama api ./op`、`kurama db app`、`kurama data ./sales`。入力した文字で始まる設定済みの名前があれば、ファイルの代わりにその名前が出ます。`./` から始めるとファイルを選べます

候補にはそれぞれ説明が付きます。オペレーションでは、`-P` が `name=` を末尾の空白なしで提示します。必須パラメーターが先に並び、指定済みの名前は出てきません。`=` の後では、定義にある enum の値、真偽値、デフォルト値、例を補完します。

`--jq` は、API の `openapi` 定義からレスポンスのフィールドを補完します。`.content[].name` のようなパスや、`'.content[] | select(.na'` のようなクォート付きの式にも対応します。単語は閉じないので、書きかけのクォート付きの式をそのまま打ち続けられます。単純なパスの場合、補完に使うのは `-X` で指定したメソッドのレスポンスです。`-X` がなければ、`-d` があるときは POST、ないときは GET のレスポンスを使います。`--include` を付けると、フィールドは `.body` の下に置かれます。この補完には、API プロファイルに `openapi` が必要です。スキーマが空の場合や、辞書だけのスキーマには候補がありません。レスポンスのスキーマは深さ 6 までたどり、`oneOf` / `anyOf` は最初の分岐だけを使います。候補はスキーマに従うので、実際のレスポンスと違っていても変わりません。`map({a: .x}) | .[0].` のように変換した出力は推測しません。

補完が読むのは設定と、ローカルまたはキャッシュ済みの OpenAPI ファイルです。そのため、URL で指定した定義がまだキャッシュされていなければ、オペレーションの候補は出ません。補完が認証したり、定義を取得したり、キャッシュを変更したりすることはありません。

補完は、スクリプトを出力したバイナリを絶対パスで呼び出し、シェルのラッパーを通りません。バイナリを切り替えたら `eval` の行を実行し直してください。`fpath` を自分で管理している場合は、補完スクリプトだけを出力する `kurama init zsh --completion-only` を使えます。

### 最初の切り替え
<!-- en: 734d0e578d53 -->

```bash
kurama status                # See the profiles of ~/.aws/config and ~/.aws/credentials
kurama env dev               # Export temporary credentials into this shell
kurama unset                 # Clear the credentials when you are done
```

プロファイルがまだない場合や、一覧から選びたい場合は、ターミナルで `kurama` を実行してください。`aws` の行で Enter を押すと、会社の IAM Identity Center の開始 URL から[接続できます](#tui-モード)。スクリプトやエージェントからは、まず `kurama exec dev -- <command>` を使います。

<p align="center">
  <img src="docs/assets/kurama-first-run.png" alt="何も設定していない kurama: AWS と 15 のプロバイダーが接続先として並び、aws を選択中。右側に尋ねる内容と得られるもの" width="100%">
</p>

API は、そのまま呼び出してください。事前の設定は要りません。

```bash
kurama api github /user
```

初回は、トークンを作るページを示し、トークンを尋ねます。貼り付けたトークンは画面に表示しません。kurama は 1 回の読み取りでトークンを試し、ログインキーチェーンに保存して、config.toml にはその名前だけを書き、続けて呼び出しの結果を表示します。`elevenlabs`、`openai`、`slack`、`contentful`、`fireworks` も同じで、`kurama exec`、`env`、`token`、`login` でも同じように動きます。`linear` も同じですが、キーは試さずに保存し、最初に送るのは入力した呼び出しです。`jira` のようにキー以外の入力も必要なプロバイダーでは、残りを指定するコマンドをエラーが示します。端末に人がいない実行では何も尋ねず、エラーが実行すべきコマンドを示します。

`kurama preset setup github` は同じことを先に済ませ、Claude Code 用の kurama の Skill も追加し、どこで止まっても次に実行するコマンドを示します。トークンがすでに 1Password や AWS にある場合は、その[参照](#シークレットの参照)も指定できます（`--set secret=op://Agent/kurama-github/credential`）。

その後、`kurama agent recipes` がエージェント向けのレシピを出力します。たとえば、AWS Lambda 関数が失敗する原因を、ログとリポジトリの最近の変更から読み取りだけで調べる手順です。

<details>
<summary><strong>アップデートとアンインストール</strong></summary>

### アップデート
<!-- en: b5db835f93f6 -->

```bash
brew upgrade kurama                          # a Homebrew install
cd kurama && git pull && cargo xtask install-signed   # a build from source
```

シェルインストーラーで入れた場合は、インストーラーをもう一度実行します。そのあと新しいシェルを開くか `eval` の行を実行し直し、ラッパーと補完を新しいバイナリのものにしてください。新しいバイナリは、キーチェーン項目ごとに一度アクセスの許可を求めることがあります。[キーチェーンのプロンプト](#mfa-セッションキャッシュ)を参照してください。

この最初の許可はターミナルから行ってください。macOS はキーチェーンへのアクセスをバイナリの署名ごとに許可しますが、ターミナルがないと承認するプロンプトが出ません。その場合は読み取りが `macOS denied this build access to the keychain entry` で失敗し、`kurama status` はセッションを `unreadable` と表示し、`env` / `exec` はキャッシュを使わずに新しい MFA セッションを取得します。貼り付けたキーは取得し直せないため、それを使う実行は終了コード 3 で止まります。ターミナルで一度承認すれば解決します。`kurama login <source>` を実行すると確認が出ます。

### アンインストール
<!-- en: f2f2e32cff70 -->

```bash
kurama logout --all      # remove the MFA sessions and OAuth tokens of what is configured; it names the keys you pasted
kurama logout <source>   # remove a key you pasted, once for each
brew uninstall kurama    # or: cargo uninstall kurama, or rm ~/.cargo/bin/kurama
```

ログアウトは、バイナリを削除する前に行ってください。キーチェーンに残ったものを消す手段が、ほかにないためです。`logout --all` は、MFA デバイスを `~/.aws/config` から、ソースを config.toml から読み取ります。セクションを消したソースのキーやトークンも `kurama logout <source>` で削除できます。キーチェーンアクセスでは、貼り付けたキーはサービス `kurama-secret` に、トークンは `kurama-token` にあります。

そのあと `~/.zshrc` から `eval "$(kurama init zsh)"` の行を削除します。設定は `~/.config/kurama/` に残ります。

</details>

## 使い方
<!-- en: 35484e9b8f2a -->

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

エージェントやスクリプト向けの[自動化ガイド](docs/agents/kurama/start.md)は、作業ごとの例を載せた 1 ページから始まります。続く章に、コマンド、JSON のフィールド、終了コード、`[auth.*]` ソースや `[api.*]` プロファイルの追加方法があります。`kurama agent` はインストール済みのバイナリからこのガイドを出力するので、エージェントはどのマシンでも、実際に動かしているバージョンの説明を読めます。ほかに 2 つの形式もあります。

- `kurama agent --json` は、すべてのサブコマンドと引数、終了コードを 1 つの JSON ドキュメントとして出力します。内容はバイナリ自身の定義から読み取ります。
- `kurama agent --skill` は、まずガイドを読むようエージェントに指示する Agent Skill（`SKILL.md`）を出力します。

Claude Code が見つけられる場所に Skill をインストールするには、次のようにします。

```bash
kurama agent install    # kurama/SKILL.md and kurama-api-<name>/SKILL.md under ~/.claude/skills
```

`agent install` は内容が変わったファイルだけを書き込み、ほかのディレクトリには触れません。定義を持たない API は理由を示して飛ばします。ほかに `--dir DIR`、`--offline`（キャッシュ済みの定義だけを使う）、`--dry-run`、`--json` も指定できます。

<details>
<summary><strong>シェルへのエクスポートとコマンドの分離</strong></summary>

AWS プロファイルの場合、`kurama env` は `AWS_ACCESS_KEY_ID`、`AWS_SECRET_ACCESS_KEY`、`AWS_SESSION_TOKEN`、`AWS_SESSION_EXPIRATION`、`AWS_REGION`、`AWS_DEFAULT_REGION` をエクスポートします。あわせて `KURAMA_AWS` にプロファイル名を設定し、読み取り専用モードでは `AWS_READONLY_SESSION` も設定します。シェル統合を使わない場合は、`eval "$(command kurama env dev)"` で同じことができます。

切り替えのたびに、まず古い認証情報とプロファイルの変数を削除します。`AWS_CREDENTIAL_EXPIRATION` と `AWS_DEFAULT_PROFILE` も対象です。`AWS_CA_BUNDLE` は TLS を制御する変数なので残します。

`[auth.*]` ソースの場合、`kurama env` はトークンをソースの `env_var` にエクスポートします。`kind = "secrets"` のソースでは、各シークレットをそれぞれの変数にエクスポートします。あわせて `KURAMA_AUTH` にソース名を、`KURAMA_AUTH_VAR` に変数名を（空白区切りで）設定します。`kurama unset` は設定を読まず、`KURAMA_AUTH_VAR` にある変数を消します。そのため、設定で変数の名前を変えたり削除したりした後でも、設定ファイルを読み込めないときでも使えます。

`kurama exec` は同じ変数を 1 つのコマンドにだけ設定し、自身をそのコマンドに置き換えます。終了コードとシグナルはコマンド自身のものになります。

</details>

`kurama console` はサインイン URL をブラウザにだけ渡し、どこにも出力しません。この URL は、15 分のあいだ、開いた人をそのロールでサインインさせるためです。ブラウザが開かないときや、ブラウザが別のマシンにあるときは、`--no-browser` を付けると URL を stdout に出力します。エージェントの実行ではこれを拒否します。コンソールのサインインは、ロールの認証情報の有効期間（既定では 1 時間）だけ続きます。延ばすには、`~/.aws/config` のプロファイルに `duration_seconds` を書きます（ロールが許す長さまで）。

### 終了コードとエラー出力
<!-- en: f35bef3b4006 -->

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

### TUI モード
<!-- en: 89a2d661d2d1 -->

コマンドを付けずに `kurama` を実行すると、ホーム画面が開きます。表示されるものは次のとおりです。

- モードのバッジを並べたヘッダー
- 1 つのリスト。先に並ぶのは、種類を問わず今使えるものです（AWS プロファイル、API、データベース、データ、S3 接続、現在のディレクトリのファイル）。各行には、今すぐ使えるかどうかが表示されます。使えるなら `ready`（ログインに期限があれば残り時間付き）、先に必要なことがあれば `needs login`、`needs a key`、`needs an MFA code` などです。使うたびに 1Password から読むキーのように kurama にも分からないものは、空欄にします。このシェルが認証情報を保持している行には `*` が付きます。その下に、これから接続できるものが `+` 付きで続きます。
- 選択中の行の詳細ペイン（幅 100 桁以上の端末のみ）。セッションやトークンの状態は `kurama status` と同じ言葉で示します。
- キー操作のヒント 1 行。選択中の行で Enter が何をするかも示します。

Enter を押すと、その行を使うところまで進みます。

- AWS プロファイルでは、`kurama env` と同じようにロールの認証情報をエクスポートします。ロールのないプロファイルでは、そのプロファイル自身のアクセスキーをエクスポートします。MFA コードを持つ 1Password のアイテムがない場合は、ダイアログでコードを尋ねます。SSO プロファイルのログインがないか期限が切れている場合は、先にブラウザーを開いてサインインします。ヘッダーには選択中のプロファイルの MFA セッションの残り時間が表示され、15 分を切ると警告が出ます。
- API、データベース、Data ワークスペース、S3 接続では、それぞれのエクスプローラーを開きます。エクスプローラーを終了すると元の行に戻ります。API のログインがまだのとき、または切れているときは、先に `kurama login` を実行します。貼り付けたキーがこの端末に保存されていない場合も、ここで尋ねます。定義（OpenAPI）のない API では、呼び出し方を表示します。
- Auth ソースでは `kurama login` を実行します。
- `found here` のファイルでは、SQLite ならデータベースエクスプローラー、API の定義なら OpenAPI エクスプローラーを開き、それ以外ならデータエクスプローラーを開いて先頭の行を表示します。
- `+` の付いた行では、後述の手順で接続します。`aws` の行はプロファイルが 1 つもない間だけ表示されます。`claude-code` の行は、プロファイルか API が 1 つでもつながっていて、この端末で Claude Code を使っており（`~/.claude` がある）、kurama の Skill がまだない間だけ表示されます。Enter で `kurama agent install --offline` を実行します。

ヘッダーの下のタブで、リストを AWS、Auth、API、DB、Data、S3 のどれかに絞り込めます（キーは `1`-`6` または `Tab`）。`0` ですべての表示に戻ります。API が使っている Auth ソースは、API の行に同じログインの状態が出るため、Auth タブだけに並びます。リストの表示やタブの切り替えでは、何も呼び出しません。

設定がなくても使えます。現在のディレクトリにある SQLite、CSV、JSONL、Parquet ファイルと、`openapi.*` と `swagger.*`（JSON か YAML）のファイルが `found here` と表示されて並びます。読むのはファイル名とサイズだけで、サブディレクトリは探しません。並べるのは種類ごとに最初の 1,000 ファイルまでです。

AWS の接続に必要なのは、会社の IAM Identity Center の開始 URL です。AWS アカウントを選ぶページの URL がそれにあたります。AWS CLI は不要で、ファイルを手で編集することもありません。

1. 開始 URL を貼り付けます。`https://<company>.awsapps.com/start` のようにリージョンが分からない URL では、リージョンを尋ね、どこに表示されているかも示します。その Identity Center のリージョンでなければ、もう一度尋ねます。
2. ブラウザーでサインインを承認します。ブラウザーが開かない場合は、別のマシンで使うページとコードを表示します。
3. 使うロールを <kbd>Tab</kbd> で選びます。文字を入力すると絞り込めます。<kbd>Enter</kbd> で次へ進みます。ロールが全部で 1 つなら、選ぶ手順はありません。ブラウザーに別の人がサインインしていた場合や、途中でログインが切れて読めないアカウントがあると表示された場合は、<kbd>Ctrl-R</kbd> でログインし直せます。
4. <kbd>Ctrl-S</kbd> を押すと、画面に表示された行を `~/.aws/config`（または `AWS_CONFIG_FILE`）に追加します。追加するのは `[sso-session]`（すでにあればそれを使います）と、ロールごとのプロファイルです。プロファイルの名前は `acme-prod-reader` のようにアカウントとロールから付けます。リージョンは `[default]` プロファイルのもの、なければ Identity Center のものです。どれも `aws configure sso` が書く行と同じで、ファイルにもとからある内容は変わりません。書き込むと最初の新しいプロファイルが選択され、<kbd>Enter</kbd> で認証情報を得られます。

Identity Center ではなくアクセスキーを使う場合は、同じダイアログが実行するコマンドを示します。閉じると、リストを読み直します。中国リージョンでは `aws configure sso` を使ってください。あとからロールや別の Identity Center を追加するには、`a` を押すか、パレットで `connect aws` を選びます。

接続できるプロバイダーは、`kurama preset` がセクションを同梱しているものです。API を設定したプロバイダーはリストから消えます。2 つ目のアカウントを接続するときは、`a` を押すとパレットにすべてのプロバイダーが `connect github` のような名前で並びます。Enter を押すと、`kurama preset setup` が書き込むのと同じセクションを、オプションを書かずに追加できます。行うのは追加までで、Claude Code 用の Agent Skill は書き込みません。

1. プリセットに必要な項目を 1 つずつ尋ねます。トークンや OAuth クライアントを作るプロバイダーのページもここで示します。トークンやクライアントシークレットはそこに貼り付けます。画面には点だけを表示します。すでに 1Password や AWS にある場合は、その参照を入力します。この端末で読める保存先ごとに例を表示します。キーを保存できる場所がない環境では、参照だけを受け付けます。API の名前がすでに使われているときは、最初に別の名前を尋ねます。その名前は、2 つ目のアカウント専用の認証情報の名前にもなります。
2. 追加する TOML と、再利用する `[auth.*]` に加わるスコープを表示します。<kbd>Ctrl-S</kbd> を押すまで、送信も保存も書き込みもしません。ここで Enter を押しても何も起きません。<kbd>Esc</kbd> で 1 つ前の手順に戻り、最初の手順からは何も変えずに閉じます。
3. 貼り付けたトークンを、プロバイダーへの 1 回の読み取りで試します。拒否されたトークンは保存せず、もう一度尋ねます。試さずに保存するコマンドも表示します。問題がなければログインキーチェーンに保存し、セクションを書き込んで、新しい API の行を選択します。そこで Enter を押すと、必要ならログインしてからエクスプローラーを開きます。定義（OpenAPI）のない API では、呼び出し方を表示します。

失敗したコマンドは、エラーと hint を画面に残します。閉じると、元の行、検索、モードのまま続けられます。ログインがブラウザを待っているときや、コマンドがキーや MFA コードを尋ねているときは、`Ctrl-C` でその処理だけをやめて、同じようにリストへ戻れます。kurama は終了しません。

どの画面でもマウスを使えます。ホイールはポインターの下にあるリスト、結果、テキストを動かし、クリックは行、セル、タブを選びます。クリックだけで処理が始まることはなく、実行するのは Enter です。マウスで文字列を選択するには、Shift を押しながらドラッグします（iTerm2 では Option、Terminal.app では Fn）。マウスを端末に任せる設定もあります。

```toml
[tui]
mouse = false
```

`NO_COLOR=1` を設定すると、ホーム画面とエクスプローラーを色なしで使えます。選択中の項目と有効なバッジは太字のままです。`NO_COLOR` が空の場合は通常の配色になります。`TERM=dumb` の環境やエージェントの実行では、TUI の入口はどれも端末を占有する前に hint を出して終了コード 2 で終わります。その環境では代わりに `kurama status`、`kurama env <profile>`、`kurama api <API> --ops`、`kurama db <DB> --tables` を使ってください。

<p align="center">
  <img src="docs/assets/kurama-home.png" alt="kurama のホーム画面: 6 つの AWS プロファイル、3 つの API、データベース、バケット、CSV ファイルが状態とともに 1 つの一覧に並び、その下に接続できるプロバイダーが続く。瑠璃色で選択された dev と、右側にそのロールとリージョン、下にキー操作のヒント" width="100%">
</p>

画面は日本の伝統色による 24 ビットカラーで描かれます。タイトルと選択には瑠璃色、枠には露草色、キーとタイトルには浅葱色、状態の表示には若竹色、山吹色、紅色を使います。明るい背景では、同系統の濃い色に切り替わります。kurama は最初の画面を開くときに端末へ背景色を問い合わせます。答えない端末では、暗い背景用の配色になります。

| キー | 動作 |
| --- | --- |
| <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>j</kbd> <kbd>k</kbd> | 移動。<kbd>Home</kbd> <kbd>End</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> でジャンプ |
| <kbd>/</kbd> | リストを検索。種類と名前が対象で、接続できるプロバイダーは説明文でも見つかります。単語の順序は問いません。入力で絞り込み、Backspace で編集、Esc でクリア。<kbd>Enter</kbd> を押すと、見つかった行を選択して絞り込みを残します。そのあとも <kbd>/</kbd> で再編集、<kbd>Esc</kbd> でクリアできます |
| <kbd>0</kbd>-<kbd>6</kbd> / <kbd>Tab</kbd> | リスト全体、または AWS、Auth、API、DB、Data、S3 の行だけを表示 |
| <kbd>Ctrl-K</kbd> / <kbd>:</kbd> | プロファイル、ソース、API、オペレーション、データベース、バケットのどれにでも移動。`console dev`、`login github`、`connect linear` のように、操作も名前で実行できます |
| <kbd>a</kbd> | AWS またはプロバイダーを接続する。接続済みのものにも、ロールやアカウントを追加できます |
| <kbd>Enter</kbd> | 選択中の行を使う、または接続する |
| <kbd>r</kbd> | AWS プロファイルの行で、読み取り専用モードを切り替え |
| <kbd>Esc</kbd> | 引き受け中のロール、または開いている途中のコンソールを中止する。中止した分はシェルに何も渡りません |
| <kbd>o</kbd> | AWS プロファイルの行で、そのロールの AWS コンソールを開く。別のロールを選んでもう一度 <kbd>o</kbd> を押すと、そのロールも開けます。別の AWS アカウントのロールを開くには、AWS コンソールでマルチセッションを有効にしておく必要があります。 |
| <kbd>c</kbd> | AWS プロファイルの行で、<kbd>Enter</kbd> でシェル用のロールを引き受ける際に、コンソールも開くかを切り替え |
| <kbd>?</kbd> / <kbd>F1</kbd> | ヘルプを表示 |
| <kbd>q</kbd> / <kbd>Ctrl-C</kbd> | 終了。ヘルプやエラーの上では <kbd>q</kbd> はそれを閉じる |

## 設定
<!-- en: 9f5db5b8d22e -->

kurama は `~/.config/kurama/config.toml` を読みます。別のファイルを使うには `KURAMA_CONFIG_PATH` を設定します。キーはすべて省略できます。ファイルには次のセクションがあります。

- `[core]`: プロバイダーに依存しない設定
- `[aws]`: AWS の設定
- `[onepassword]`: 1Password CLI
- `[auth.<name>]`: AWS プロファイル以外の認証情報のソース（OAuth クライアントや、ほかで発行された API キーなど）
- `[api.<name>]`: それらのソースを使う API
- `[tui]`: 画面で[マウスを使う](#tui-モード)かどうか

不明なキーがあると、kurama はそのキーと行番号を示して `error[CONFIG_INVALID]` で止まります。`KURAMA_CONFIG_PATH` が存在しないファイルを指している場合も同じように失敗します。どちらの場合も、hint に使用中のファイルが示されます。

`kurama config check`（エージェントや CI 向けには `--json`）は、1 回の実行ですべての問題を列挙します。問題はセクションごとに 1 件ずつ、行番号と、失敗するコマンドが出すはずのコードを添えて示されます。使用中のファイルとそれが選ばれた理由、各 `openapi` 定義の状態も報告します。読むのはローカルファイルか URL のキャッシュだけで、何も取得しません。エラーに当たる問題が 1 つでもあれば、`CONFIG_INVALID` で終了コード 2 を返します。

ファイルに直接書かれたシークレットもエラーです。シークレットは[参照](#シークレットの参照)でだけ指定でき、エラーメッセージに値は出ません。

`config` のサブコマンドではファイルの編集もできます。

- `kurama config add --file FILE|-` は、ファイルの既存の内容の後ろに新しいセクションを追加します。互いを参照し合う複数のセクションもまとめて追加できます。ファイルにすでにあるセクションや、リテラルのシークレットは拒否します。
- `kurama config set PATH VALUE` は、セクション内のキーを 1 つ変更します。VALUE は TOML の値か、引用符なしの文字列（`debug`、`https://api.example.com`）で、配列は丸ごと置き換わります。`config set --file FILE|-` は、入力で指定したセクションを丸ごと置き換えます。
- `kurama config unset KEY...` はキーを削除し、既定値に戻します。
- `kurama config remove SECTION...` はセクションを削除します。残る API がまだ使っている `[auth.*]` の削除は拒否します。また、auth をそれを使っていた API と一緒に削除することもありません。
- `kurama config show [PATH]` と `config list [SECTION]` は、保存されている内容をリテラルのシークレットを伏せて出力します。

編集で変わるのは指定したものだけで、ほかの値、コメント、順序はそのまま残ります。結果全体を 1 度だけ検査してから、1 回で書き込みます。`--dry-run` は変更された行をリテラルのシークレットを伏せて出力し、何も書き込みません。ファイルのパーミッションと、パスにあるシンボリックリンクは維持されます。読み取り専用にしたファイルは置き換えません。保存に失敗すると `CONFIG_WRITE_FAILED`（終了コード 1）になります。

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
# Optional: the proxy kurama's own STS requests go through (see "STS through a proxy").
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

`sso_account_id` と `sso_role_name` のあるプロファイルは、IAM Identity Center からロールを得ます。`sso_session` を使う形と、`sso_start_url` を自分で持つ形のどちらにも対応します。このようなプロファイルは、[ホーム画面](#tui-モード)で開始 URL から作れます。ログインがないか期限が切れているとき、端末で実行したコマンドはブラウザーを開き、そこで承認されると続きを実行します。数分たっても承認がなければ終了します。`kurama login NAME` で先にサインインしておくこともできます。`--force` を付けると、ログインがまだ有効でも取り直します。`--no-browser` を付けると、別のマシンで入力するためのページとコードを表示します。端末のない実行とエージェントの実行は何も開かず、終了コード 3 で終わって `kurama login NAME` を示します。`kurama status` はアカウント、ロール、ログインの残り時間を表示します。

ログインは `~/.aws/sso/cache` のファイルで、AWS CLI と AWS SDK も読み書きします。`aws sso login` と kurama は互いのログインを使い、`kurama logout` はこのファイルに触れません。`sso_session` のログインは、IAM Identity Center がセッションを終わらせるまで、人の操作なしで更新します。`sso_session` と `sso_region` を同じプロファイルに書くなど、AWS SDK が受け付けない設定は、`kurama status --ready` と実行時のエラーが理由を示します。このようなプロファイルにほかのキーで署名することはなく、ロールの権限を絞り込む手段もないため、`--readonly` はここでも拒否されます。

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
- `kurama status` は `stored`、`none`、`unreadable` のいずれかを示します。`--ready` を付けると、キーを尋ねるコマンドも示します。
- エージェントの実行では、`kurama api` と `kurama exec` はキーを使えます。キーを出力することになる `kurama token` と `kurama env`、キーを削除する `kurama logout` は拒否されます。

`kind = "secrets"` のソースは、複数のシークレットを環境変数で受け取るコマンドのためのものです。たとえば、ブラウザー自動化ツールがログイン画面を通過する場合に使います。`kurama exec` か `kurama env` の実行時に `env` 配下の参照をすべて読み、すべて読めてからコマンドを起動します。読めない参照があれば、最初の 1 つの `SECRET_*` コードで失敗します。1 つの 1Password アイテムのフィールドは 1 回の `op` 呼び出しで読み、`?attribute=otp` の参照は実行のたびに新しく読みます。このソースでは次のようになります。

- `kurama exec <source> -- <cmd>` はすべての変数を設定して `<cmd>` を実行し、`kurama env` はそれらをシェルにエクスポートします。
- `kurama token`、`console`、`--readonly` は拒否され（`KIND_UNSUPPORTED`）、`[api.*]` の `auth` にも使えません（`CONFIG_INVALID`）。
- `kurama login` と `kurama logout` は何もしません。
- `kurama status` は変数名だけを `not_checked` として表示し、値は表示しません。

`kurama exec` は親プロセスの `OP_SERVICE_ACCOUNT_TOKEN` を除いてから、選択したソースの変数を設定します。ソース側で同名の変数を明示的に指定することはできます。ほかの環境変数は引き継がれる場合があり、実行したコマンドは受け取った値を出力できます。自律型エージェントには専用の OS アカウントを用意し、ロールと保管庫へのアクセスを必要最小限に絞ってください。重要な操作には、エージェントから独立した承認手続きを設けてください。

### エージェント向けのガードレール（`[agent]`）
<!-- en: 3ef253131f2a -->

Claude Code と Codex が実行するコマンドは、設定なしでエージェントの実行として扱われます。どちらも自分が起動するコマンドに環境変数（`CLAUDE_CODE_CHILD_SESSION` と `CODEX_THREAD_ID`。Claude Code は 2.1.172 以降）を設定するので、kurama はそれで見分けます。ほかのエージェントでは、そのエージェント自身の設定で `KURAMA_AGENT=1` を指定してください。kurama を呼び出す MCP サーバーも、`kurama mcp` でなければ同じです。コマンドの前に `KURAMA_AGENT=0` を付けると、その実行は人の実行になります。`export` はしないでください。そのシェルから起動したエージェントにも引き継がれます。エージェントもこれらの変数や config.toml を変更できるので、意図して避けるエージェントを止める境界にはなりません。

エージェントの実行には `[agent]` ポリシーが適用され、人の実行には適用されません。拒否された呼び出しは、認証情報を読む前に `error[AGENT_POLICY_DENIED]`（終了コード 3）で終わります。人が `--confirm` を付ければ通せます。

`operationId` だけではメソッドもパスもわからないため、kurama は API の定義で調べます。定義の取得に API の認証情報が必要な場合（`openapi_auth`）は、取得する前に、キャッシュした定義がどれだけ古くてもそれで判断します。キャッシュにないオペレーションは `error[API_SPEC_UNAVAILABLE]`（終了コード 1）で終わり、キャッシュした後に移動したオペレーションは、元のパスで拒否されることがあります。どちらの場合も、`kurama api <API> --ops --refresh-spec` を実行してからやり直してください。その認証情報で定義を取得し、オペレーションを一覧にするコマンドで、エージェントも実行できます。対象を `METHOD /path/{param}` の形で指定すれば、定義を調べる必要はありません。拒否対象のメソッドやパスへ移ったオペレーションだけは、定義を取得し直してから拒否します。リクエストは送りません。

エージェントの実行は、ストリームが何であっても非対話として扱われます。これは、ハーネスが疑似端末を与えるエージェントで意味を持ちます。TUI は開かず、stdout にはパイプのときと同じバイト列が出力され、進行表示が行を書き換えることも、MFA コードを尋ねることもありません。OAuth のログインと 1Password のプロンプトには影響しません。

```toml
[agent]
allow_methods = ["GET", "HEAD"]  # the default: what `kurama api` may send
allow_paths = []                 # empty: every path; `*` is any run of characters
deny_paths = ["/admin*"]         # matched against the URL path, never the query
exec_readonly = true             # the default: `exec` and `env` of an AWS profile attach ReadOnlyAccess

[api.github]
base_url = "https://api.github.com"

[api.github.agent]               # each key named replaces the [agent] one for this API
allow_methods = ["GET", "POST"]
```

パスは、送信するままの形と、サーバーが読み取りうる形（デコードし、`//` と `;x` を取り除いたもの）の両方でルールと照合します。`deny_paths` はどちらか一方でも一致すれば拒否し、`allow_paths` は両方の一致を必要とします。エンコードされた `..` は、どちらのルールがある場合も拒否します。サーバーがパスをどう振り分けるかを kurama がすべて知ることはできないので、`deny_paths` より `allow_paths` を優先し、エージェントには、拒否したい操作がそもそもできないトークンを渡してください。リクエストのメソッドの代わりにヘッダーが名指しするメソッド（`X-HTTP-Method-Override` など）も `allow_methods` と照合します。クエリや本文が名指しするもの（`_method=DELETE`）はわかりません。

エージェントの実行では、`allow_write` の値にかかわらず `db --execute --commit` に `--confirm` が必要です。`--rollback` とすべての `--dry-run` には何も要りません。ルールを試すには、自分で `kurama api <API> <TARGET> --dry-run` を実行します。エージェントがそのリクエストを送れるか、`--confirm` が必要か、拒否されるかと、その理由になったルールを表示します。`exec_readonly` のもとでは、AWS プロファイルの `exec` と `env` が受け取るロールに ReadOnlyAccess が付きます。`--confirm` を付けると、ロール本来の権限のままになります。`role_arn` のないプロファイル（IAM ユーザー）や、認証情報の取得元を自分で指定しているプロファイルには、kurama が ReadOnlyAccess を付けられるロールセッションがないため、どちらも拒否され、`--confirm` が必要です。`~/.aws/config` に書いた `credential_process = kurama env <profile> --json` も、エージェントがそのツールを実行したときはこの制限を受けます。ロール本来の権限で使わせるには、その行に `--confirm` を書いておきます。

### Step Functions の実行失敗を調べる
<!-- en: 18bd07a1447a -->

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

端末がないときやエージェントの実行で設定がない場合や、実行ユーザー、ロール、アカウント、リージョン、ステートマシンが一致しない場合は、認証情報を取得する前に拒否します。拒否したときは合わないキーの名前を示します。`kurama config check` なら、実行しなくても確認できます。`--confirm` での解除はできません。UID が同じクライアントは権限を共有します。起動方法と設定を信頼できる環境で使ってください。同じユーザーのシェルを操作できる場合、認証情報を子プロセスに渡す `exec` なども実行できます。

たとえば失敗イベントから ID `[6,5,4,3,2]` を順にたどって `Charge` を特定できても、根本原因は未確定です。履歴に証拠がない場合、取得範囲が足りない場合、表示が許可されていない場合はステート名を返しません。取得は直近100イベントの1ページ、各応答は1 MiB、認可後の処理は合計30秒が上限です。入出力や原因の原文、上流のエラー本文は返しません。Lambda やログの追加検索もしません。読み取りが拒否されたときは、待つ（`DIAGNOSIS_THROTTLED`）、もう一度実行する（`DIAGNOSIS_SESSION_EXPIRED`）、ロールの権限を見直す（`DIAGNOSIS_DENIED`）のどれが必要かをコードで示します。

対象は `arn:aws:states` の通常の実行 ARN で、ステートマシン名と実行名には半角英数字、ハイフン、アンダースコアを使えます。単純な Task、Lambda、Fail の履歴をたどれる場合のみステートを表示します。

### 監査ログ（`kurama audit`）
<!-- en: 1ef4995b365c -->

実際の `diagnose` ではローカル CLI でも既定で UID、許可・拒否、リクエスト ID を記録します。診断結果の `request_id` と `kurama audit --json` の同じ項目を照合できます。実行名、ステート名、履歴の内容は記録しません。

`kurama mcp` が受けた `tools/call` ごとに、既定で `mcp` の記録が残ります。stdio でも HTTP でも同じです。`target` は既知のツール名（不明なら `unknown`）、`client` は `[mcp.clients]` に設定した名前（ある場合）、`decision` は次のいずれかです。

- `allow`: コマンドを起動しました。その後、コマンド自身の確認で拒否されることもあります。結果はコマンド自身の記録に残り、`call_id` が同じです。`ready` と `list_apis`、設定が不正で止まったコマンドには、コマンド自身の記録はありません。
- `deny`: サーバーが拒否し、何も実行していません。
- `interrupted`: 許可した呼び出しのコマンドが、終わらずに止まりました。`[mcp] call_timeout` に達した、クライアントまたはサーバーがいなくなった、コマンドを起動できなかった、のいずれかで、2 つ目の記録として残ります。

`call_id` はサーバーが作り、クライアントが送った値は使いません。`mcp` の記録には終了コードが付きません。

既定では、エージェントの実行による `api`、`exec`、`env`、`token`、`db`、`data`、`s3`、`obsidian` の各呼び出しが `~/.local/state/kurama/audit.jsonl`（パーミッション 600）に追記されます。下の例のように `[audit] enabled` で変更できます。記録される内容は次のとおりです。

- 時刻、コマンド、API・ソース・データベース・ワークスペース・S3 接続の名前（`s3 --aws-profile` の場合と、エージェントが設定にない名前やパスを渡した場合は `ad-hoc`）
- HTTP メソッド。OpenAPI の操作では展開前のルートを `route` に記録
- ステータス、終了コード、所要時間
- エージェントによる実行かどうか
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

### MCP サーバー（`kurama mcp`）
<!-- en: 36e4a6b80159 -->

`kurama mcp` は、stdio 経由で MCP クライアントに kurama を提供します。提供するツールは `ready`、`list_apis`、`list_operations`、`describe_operation`、`call_api`、`query_data`、`query_db`（読み取り専用）です。各ツールは kurama 自身の JSON コマンドの 1 つを `KURAMA_AGENT=1` で実行します。そのため、どの呼び出しにも上記の `[agent]` ポリシーが適用され、監査ログに記録されます。失敗したときは、人が実行すべき `next_actions` を含む同じ JSON エラードキュメントを返します。プロンプトは一切出ず、MCP 経由では `--confirm` もありません。`[mcp] tools` で提供するツールを絞り、`[mcp] call_timeout`（既定 600 秒）で 1 回の呼び出しの上限を決めます。stdio でも HTTP でも同じです。設定は起動時に読むので、不正な設定では `kurama mcp` は `CONFIG_INVALID` で止まります。

`[mcp] apis`、`databases`、`workspaces` には、クライアントが到達できる `[api.*]`、`[db.*]`、`[data.*]` のセクション名を書きます。一覧を返すツール（`ready`、`list_apis`）はそのセクションだけを表示し、それ以外のセクション、パスで指定した SQLite ファイル、その場限りの `args.from` への呼び出しは、何も実行する前に拒否します。`max_rows` と `max_result_bytes` は、リクエストが何を指定しても問い合わせの上限になります。後者はほかのすべてのツールの応答にも適用されます。ツールの応答には、そのツールに許可されたフィールドだけが入ります。問い合わせが通ったファイル・ホスト・トンネル、API 記述を読んだパス、認証情報を運ぶレスポンスヘッダーは手元のマシンに残り、失敗時に返るのは kurama のエラードキュメントだけで、stderr のほかの行は返しません（エラーメッセージ自体がパスやホスト名を含むことはあります）。問い合わせの文は `args.sql` で送ります。`args.file` は MCP 経由では受け付けません。コマンドライン自体の JSON は変わりません。Claude Code に登録するには次のようにします。

```bash
claude mcp add kurama -- kurama mcp
```

#### リモート MCP クライアント（`kurama mcp --listen`）
<!-- en: 121a8267b2be -->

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

プロキシが Host を書き換えることを確認してください。トークンの更新と権限の範囲は[リスナーの確認事項](docs/agents/kurama/mcp.md#listener-review-139)を参照してください。

| クライアント | 使えるか | トークンの渡し方 |
| --- | --- | --- |
| ElevenLabs Agents | はい | MCP サーバーの secret token（先にワークスペースのメンバーが MCP Server Terms に同意する） |
| xAI API (Grok) | はい | Remote MCP Tools の `authorization` |
| Claude API | はい | MCP connector の `authorization_token` |
| OpenAI API | はい | remote MCP tool の `authorization` |
| claude.ai | 条件付き | "No sign-in" のカスタムコネクタと `Authorization: Bearer <token>` のリクエストヘッダー（一部の組織にだけ見えるベータ） |
| ChatGPT | いいえ | OAuth か認証なししかなく、固定ヘッダーを送れない |

同じトークンを持つ人は全員、そのクライアントの権限を使えます。エージェントは自分専用にし（電話番号、ウィジェット、共有を付けない）、応答がそのサービスに届いてよい API だけを公開してください。

#### Obsidian の vault（`kurama obsidian`）
<!-- en: 21a302d94673 -->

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

### シークレットの参照
<!-- en: 6dbf3f12d744 -->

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

`keychain://<source>` は、`[auth.<source>]` のために貼り付けたキーです。使えるのは、そのセクションの `token` と `client_secret` だけです。`kurama login <source>` がキーを尋ね、ログインキーチェーンのサービス `kurama-secret` に保存します（Linux ではデスクトップのキーリング）。config.toml にキーそのものを書くことはありません。だれが読み取れるかは [SECURITY.md](SECURITY.md) にあります。

これ以外の値は行番号付きで拒否されます。シークレットそのものかもしれない値は表示しません。名前を直接書けるのは `[db.*] username` だけです。

`kurama status`、`--dry-run`、シェル補完では何も解決しません。解決した値をファイル、ログ、エラーメッセージに書き込むこともありません。
## OAuth ソースと `kurama api`
<!-- en: abcb43679736 -->

`kurama login <source>` はソースのグラントを実行し、取得したトークンをログインキーチェーンのサービス `kurama-token` に保存します。グラントごとに動作が違います。

- `authorization_code`: ブラウザを開き、`127.0.0.1` へのリダイレクトを最大 5 分待ちます（PKCE 付き）。
- `device_code`: コードを表示し、承認されるまでポーリングします。
- `client_credentials`: 人の操作が要らず、端末がなくても動きます。

`client_secret` が `keychain://<source>` のソースは、グラントの前に一度だけクライアントシークレットを尋ね、グラントが成功したら保存します。`--force` を付けると、新しいクライアントシークレットを尋ねてからグラントをやり直します。何も入力せずに Enter を押せば、今のものを使い続けます。尋ねるときに、シークレットの送り先のホスト（`issuer` の場合は、送り先を決める `issuer`）を示します。

保存済みのトークンは有効な間は再利用され、リフレッシュトークンがあれば更新されます。そのため、たいていは `login` でやることはありません。端末がない場合、人の操作が必要なグラントは終了コード 3 と `hint: run \`kurama login <source>\` in a terminal` で止まります。更新で新しいログインが必要になるのは、このトークンはもう更新しないとサーバーが答えたときだけです。`client_credentials` は、トークンのない応答が返ると自分で新しいトークンを取得します。それ以外の応答では、コマンドは止まりますが、保存済みのトークンは残ります。サーバーが混雑しているとき（後で再実行します）、クライアントシークレットが受け付けられないとき、ほかの理由で拒否されたとき（`kurama login <source> --force` で新しいトークンを取得します）は `OAUTH_REJECTED`（終了コード 4）で、ヒントが次の操作を示します。認可サーバーのものではない応答が返ったときは `OAUTH_FAILED`（終了コード 1）です。

保存済みのトークンは、それを取得した設定のものです。設定とは、その `[auth.*]` セクションの `issuer`（または `token_url`）、`client_id`、`grant_type`、`scopes` を指します。どれかを書き換えると、保存済みのトークンは送信もリフレッシュもされません。`client_credentials` のソースは次の呼び出しで新しいトークンを取得し、それ以外のグラントは `kurama login <source>` を求めます。古いエントリは、新しいトークンで置き換わるか `kurama logout <source>` で削除するまでキーチェーンに残ります。

`kurama api <API> <TARGET>` は、ソースのベアラートークンを付けて `base_url` にリクエストを 1 つ送ります。`TARGET` にはパス（`/user`）、`base_url` と同じオリジンの URL、または `METHOD /path` を指定します。トークンが別のホストに送られることはありません。`-X`、`-H`、`-d` は curl と同じように使えます。`-d` には `@file` や、stdin を表す `@-` も渡せます。`Accept` の既定値は `application/json` で、`-d` を指定したときは `Content-Type` も同じ既定値になります。

レスポンスボディは stdout に出ます。端末では、JSON ボディを読みやすくインデントします。値、キーの順序、数値の表記はサーバーが送ったとおりです。どの応答でも、制御文字は `\u001b` のような文字で表示します。パイプやファイルへの出力では、何も加えずにそのままのバイト列になります（`--json` では最後に改行が付きます）。`--json` を付けると、HTTP エラーのときも含めてボディを JSON として（JSON でないテキストは文字列として）出力し、エラーも JSON になります。`--include`（`-i`）を付けると、ボディの代わりに `{"status", "headers", "body"}` を出力します。`--include` は `--json` を兼ねます。`--jq` はボディに（`--include` と併用すればこの 3 つ全体に）jq フィルターを適用します。フィルターは [jaq](https://github.com/01mf02/jaq) で実行されます。`--jq` は `--json` のあるすべてのコマンドで使え、`--json` を兼ねます。結果は 1 件につき 1 行で、文字列は引用符なしで出ます。`@tsv` と `@csv` も使えます。JSON でないボディにはフィルターを適用できず、空のボディの結果は空です。改行を含む文字列は改行したまま出ます。`tojson` を通すと 1 行になります。構文が誤ったフィルターは、何も送らないうちに拒否します。数値をキーにしたオブジェクトのように JSON にならない結果は、jq と同じくエラーになります。再帰が深すぎるフィルターや、5 秒を超えて動くフィルターもエラーです。フィルターは専用のプロセスで動くので、その場合でも呼び出しの結果は報告され、監査ログにも残ります。

ベアラートークンで 401 が返ると、新しいトークンを取得して 1 回だけ再試行します。2xx 以外のステータスは `error[API_HTTP_ERROR]`、終了コード 4 です。`--json` か `--jq` を付けると、どのコマンドの失敗も `error[CODE]` と `hint:` の行ではなく、stderr の JSON エラードキュメント 1 つで報告されます。フィールドは `code`、`category`、`exit_code`、`message`、`hint`、`retry`、`next_actions` です。失敗した呼び出しに API が返した内容は、`--json` か `--include` を付けると stdout に出ます。それ以外では、見る方法をヒントが示します。

`--output PATH`（`-o`）は、2xx のボディをバイト単位でそのまま PATH に書き込み、stdout には何も出しません。ボディはまず同じディレクトリの一時ファイルに書かれ、全体を書き終えてから PATH へリネームされます。そのため、HTTP エラー、タイムアウト、接続断のいずれでも既存のファイルは変わりません。PATH にあるファイルへ書き込むのではなく、ファイルごと置き換えます。シンボリックリンクやハードリンクがあってもリンク先には書かず、新しいファイルのモードは 600 です。PATH が読み取り専用のファイルやディレクトリなら、リクエストを送る前に拒否します。`--output -` は stdout を意味します。そのほかのルールは次のとおりです。

- `--output PATH` と `--include` / `--jq` の併用は拒否されます（`API_ARGUMENT_INVALID`、終了コード 2）。ただしドライランは例外で、何も書き込まずに書き込み予定を計画に載せます。
- ボディは届いた分から書き込むので、大きさの上限は `--max-bytes` か `max_response_bytes` を設定したときだけかかります。このとき `--timeout` はダウンロード全体の時間ではなく、データが届かない時間の上限です。GraphQL の応答は先に全体を読むので、表示するときと同じ上限になります。
- 書き込めないファイルは `error[API_OUTPUT_FAILED]`（終了コード 1）になります。

`--pages N` を付けると、1 ページではなく最大 N ページを取得します。`Link` ヘッダーの `rel="next"` をたどるか、`--cursor PATH=PARAM` を指定した場合は JSON ボディの PATH にある値をクエリパラメーター PARAM として送ります。結果は 1 つの JSON 配列です。各ページが配列なら中の要素を、そうでなければページそのものを並べます。`--jq` はこの配列に 1 回だけ適用されます。`length` は要素の件数で、ページがオブジェクトならページ数になり、中身は `.[].items[]` で読めます。stderr の最後の行には、どちらを並べたかと、ページングが止まった理由が出ます。

- `limit`: N ページを取得した。次ページの URL は表示せず、`pages.next` は null です。
- `last`: 次のページを示さないページに達した。
- `no_next`: 最初のページが次のページを示さなかった。それで全件か、API のページングの方式が違います。後者なら `--cursor` で指定します。
- `repeated`: 次のページが取得済みのページだった。最後のページに達したか、API が PARAM を読まず最初のページが 2 回入っているかのどちらかです。
- `refused`: 次のページが API のオリジンの外にある、または `[agent]` のルールがそのパスをエージェントに許していない。

`--json` / `--jq` を付けると、この行は JSON ドキュメントになります。kurama は `has_more` のようなフラグを読まないので、最後のページにもカーソルを残す API ではリクエストが 1 回余計にかかります。`--pages` は GET にしか使えず、`--output` とは併用できません。途中のページで失敗すると、単発のリクエストと同じエラーに `page N:` を前置して報告します。それより前のページは出力し、`--include` を付けて `--jq` を付けなければ、失敗した応答のエンベロープも出力します。JSON でないページは `API_PAGE_UNUSABLE`（終了コード 1）になります。全ページを合わせた大きさには、1 レスポンスと同じ上限（`max_response_bytes`）がかかります。

`--dry-run` と `-v` はメソッド、オリジン、ヘッダー数、本文のサイズを表示します。パス、クエリ、ヘッダー値、本文は診断に出しません。ドライランは API リクエストを送信せず、認証情報も取得しません。公開 API 定義は読み込む場合があります。`--dry-run --json` では認証方式、定義の取得元、実行予定の処理を表示し、ターゲットを伏せ、URL はオリジンのみにします。[診断の共有方法](SECURITY.md#sharing-diagnostics)も参照してください。

`[api.*]` の `max_response_bytes`（指定がなければ 256 MiB、`--output PATH` では上限なし）より長いレスポンスは、`API_RESPONSE_TOO_LONG`（終了コード 1）になります。その内容は stdout に一切出ず、`--output` のファイルも元のまま残ります。この時点で API はリクエストを処理し終えているので、書き込みは繰り返さないでください。1 回の呼び出しだけ上限を変えるには `--max-bytes BYTES` を使います。表示する本文はメモリに置き、`--json`、`--jq`、`--pages` ではその数倍を使います。エラーのステータスは、本文が長くても `API_HTTP_ERROR` のままですが、stdout には何も出ません。URL から取得する API 定義にも同じ上限がかかり、超えた場合は警告を出してキャッシュ済みの定義を使います。

残りのオプションは `--timeout`（既定は 60 秒）、`-v`、`-k` です。`auth`（同名ソースの自動選択を含む）、`aws_profile`、または認証情報として認識されるヘッダーを使う場合は、信頼できる証明書を持つ HTTPS を使ってください。認証付きの API 定義取得やページ送りにも同じ条件が適用されます。認証付きで HTTP を使えるのは `localhost` などのループバックに限ります。`-k` / `--insecure` は認証なしの呼び出し専用で、その実行が取得した API 定義は保存しません。認証なしでは引き続き HTTP も使えます。`-v` を付けると、シークレットをストアから読むたびに 1 行ずつ表示します。値は表示しません。たとえば `< secret read: ssm:GetParameter <id> (<region>)`、`secretsmanager:GetSecretValue ...`、`op item get <item> --vault <vault>` のような行です。同じプロセスで読み込み済みのシークレットについては何も表示しません。`kurama token`、`env`、`exec`、`login` も、`[auth.*]` ソースのシークレットに対して同じ `-v` を受け付けます。`exec` は、コマンドを起動する前にこれらの行を出力します。

`[auth.*]` ソースのトークンがファイルに書かれることはありません。同じソースに対する `kurama api` を並列に実行した場合、`~/.cache/kurama/locks/` 以下のロックによってリフレッシュは 1 回にまとめられます。

### AWS の API（SigV4）
<!-- en: 4a33e1e74a3c -->

`[api.*]` に `auth` ではなく `aws_profile` を指定すると、SigV4 で署名します。プロファイルは `kurama env <profile>` と同じ方法（MFA セッションキャッシュ、1Password の TOTP、AssumeRole）で解決されます。リクエストには `Authorization`、`x-amz-date`、`x-amz-security-token` ヘッダーが付き、送信は 1 回だけです。拒否された場合はそのまま終了コード 4 で報告します。IAM 認可の API Gateway、Lambda 関数 URL、OpenSearch、AppSync をはじめ、あらゆるサービスエンドポイントに使えます。S3 と OpenSearch Serverless へのリクエストには `x-amz-content-sha256` も付きます。

サービス名とリージョンは、次のうち最初に見つかったものから決まります。

1. コマンドラインの `--service` / `--region`
2. `[api.*]` プロファイルの `service` / `region`
3. ホスト名（`<id>.execute-api.<region>.amazonaws.com`、`<id>.lambda-url.<region>.on.aws`、`<domain>.<region>.es.amazonaws.com`、`<service>.<region>.amazonaws.com` など）
4. リージョンのみ、AWS プロファイルのリージョン

グローバルな `.amazonaws.com` エンドポイントは `us-east-1` を使います。よく使われるデュアルスタック、FIPS（`-fips`）、VPC エンドポイントの形式も認識します。それ以外のエイリアスや署名名（パーティション全体で共通の GovCloud のエイリアスを含む）には、`service` / `region` を明示的に設定する必要があります。カスタムドメインには `service` が必要ですが、リージョンは AWS プロファイルから取れます。それでもどちらかが決まらない場合、kurama は STS を呼ぶ前に `error[API_SIGNING_TARGET_REQUIRED]`（終了コード 2）で止まります。

`--dry-run` はダミーのキーを使います。解決されたサービスとリージョンは `--dry-run --json` の `auth` で確認できます。署名とセッショントークンは表示しません。

```bash
kurama api apigw-dev /items --jq '.[].id'
kurama api apigw-dev "POST /items" -d '{"name":"x"}'
kurama api custom-domain /items --service execute-api --region ap-northeast-1
```

## OpenAPI エクスプローラー
<!-- en: 55b0891b847f -->

`[api.<name>]` の `openapi` には、API の OpenAPI 3.0 / 3.1 または Swagger 2.0 の定義を指定します。URL か、ローカルの JSON / YAML ファイル（絶対パス、または `~` で始まるパス）のどちらかです。ローカルファイルは使うたびに読み直します。YAML の値の型は、OpenAPI の決まりどおり JSON と同じです。`NO` や `on` は真偽値ではなく文字列、`0123` や `1_000` は数値ではなく文字列として読みます。

URL の場合は API の HTTP クライアントで取得し、`~/.cache/kurama/openapi/` にキャッシュします。キャッシュは 1 時間、リクエストなしで再利用します。この間隔は `[openapi] revalidate_after` に秒数で設定でき、`0` にすると毎回再検証します。間隔が過ぎると、kurama は `ETag` / `Last-Modified` を送って更新を確認し、304 が返れば次の間隔が始まります。サーバーに届かない場合は、期限切れのキャッシュを警告付きで使います。`--refresh-spec` は、単独でも `--ops`、`--describe`、TARGET と併用しても、常に取得し直します。`-v` を付けると、定義の取得元と取得日時を表示します。

`openapi_auth = true` にすると、URL の取得に API 自身のベアラートークンか SigV4 署名を使います。その場合、URL は `base_url` と同じオリジンでなければなりません。認証情報を送るのはこのホストだけです。キャッシュは、取得に使った設定のものです。設定とは、config.toml に書かれた `[auth.*]` セクション、または AWS プロファイルの名前です。別のソースも、クライアントやトークンの参照を変えた同じソースも、自分用に取得し直します。同じプロファイル名のまま `role_arn` を変えた、別のアカウントでログインした、同じ `op://` の参照が別の 1Password アカウントを指すようになった、といった設定の先の変化は、kurama にはわかりません。その場合は `--refresh-spec` で取得し直してください。認証情報なしで取得した定義のキャッシュは 1 つで、すべてのセクションが共有します。`base_url` と同じオリジンにある定義の取得には、セクションの `headers` も送ります。定義のバージョンを指定するヘッダーがありうるためです。キャッシュは `headers` の内容ごとに分かれます。キャッシュに入るのはドキュメントだけで、認証情報は含みません。ファイルのモードは 600 です。

<p align="center">
  <img src="docs/assets/kurama-explorer.png" alt="Swagger Petstore を開いた OpenAPI エクスプローラー。左に 19 個のオペレーション、getPetById を選択中で、右にそのリクエスト、スコープ、パラメーター、レスポンスの形" width="100%">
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

定義ファイルは、設定がなくても開けます。API の名前の代わりにパスを指定してください。`/` を含む値か、`.json`、`.yaml`、`.yml` で終わる値がパスになります。同じ名前のセクションがあれば、そちらを優先します。

```bash
kurama api ./openapi.yaml                        # the explorer, on a terminal
kurama api ./openapi.yaml --ops pets
kurama api ./openapi.yaml getPet -P petId=7
kurama api ./openapi.yaml getPet -P petId=7 --base-url http://localhost:8080
```

- リクエストは、定義にある最初の絶対 URL（`http` か `https`）のサーバーか、`--base-url URL` に送ります。どちらもない場合、定義を読むだけの操作はすべて使えますが、送信は hint を出して拒否します（終了コード 2）。
- 設定にある認証情報や `[api.*]` のヘッダーは送りません。同じベース URL のセクションがあっても同じです。ヘッダーが必要なら `-H` で指定してください。
- エクスプローラーは履歴ファイルを作りません。`h` には、終了するまでに送ったものが並びます。
- エージェントの実行では、定義を読めますが、リクエストを送るには `[api.*]` セクションが必要です。`--confirm` を付けても変わりません。
- `--skill` にもセクションが必要です。エージェントに渡すスキルには、セクションの名前を書くためです。

TARGET が `operationId`、または定義のパステンプレートどおりに書いた `METHOD /path/{param}` の場合は、オペレーションの呼び出しになります。

- `-P name=value` で、パス、クエリ、ヘッダーのパラメーターを定義上の位置に埋めます。
- 値はパラメーターの型と enum で検査します。複数の型のどれかを取るパラメーターは検査しません。整数は桁数にかかわらず、入力したとおりに送ります。
- クエリパラメーターに JSON のオブジェクトやリストを渡すと、定義にある style の形で送ります。`-P 'created={"gte":1}'` は `created[gte]=1` か `gte=1`、`-P 'tags=["a","b"]'` は `tags=a&tags=b` になり、`-P` を 2 つ指定したときと同じです。入力する JSON の形は `--describe` に出ます。
- 同じ名前がパスとクエリの両方にある場合は、`-P` を 2 つ指定します。最初の値がパスに入ります。
- 必須のパラメーターやボディが足りなければ、何も送らずに止まり（終了コード 2）、足りない名前を一覧表示します。
- 未知のオペレーションには、候補を最大 3 つ示します。
- ボディ（`-d`）はオペレーションのメディアタイプで送ります。フォーム（`application/x-www-form-urlencoded`）のオペレーションでは、JSON のオブジェクトをフォームに書き換えて送ります。`-d '{"amount": 100}'` は `amount=100` になり、`-d 'amount=100'` はそのまま送られます。multipart のボディには境界の指定が必要です（`-H 'Content-Type: multipart/form-data; boundary=x'`）。

定義にない `METHOD /path` も、`-P` を指定しなければ通常のリクエストとして送ります。

呼び出しのコマンドに `--describe` か `--schema` を付け足すと、その呼び出しは行わず、オペレーションについて定義に書かれている内容を出力します。定義の読み込み方は `--ops` と同じで、API の認証情報を使うこともあります。`/user` のようなパスだけの指定は、その呼び出しが送るはずだったオペレーションを指します。つまり、そのパスの `GET`、`-X` があればそのメソッド、`-d` があれば `POST` です。

`--schema` は、エージェント向けにバージョン付きの JSON ドキュメントを 1 つ出力します。対象は直前に書いたオペレーションで、省略すると API 全体です。API の識別情報と定義の取得元、`kurama api` の全オプション、各オペレーションのパラメーター・リクエストボディ・レスポンスの完全な JSON Schema（パターン、範囲、長さの制約を含む）が入っています。さらに `limitations` として、ノーマライザーが簡略化した構成要素ごとに JSON ポインターと種類を列挙します。黙って落とすことはしません。たとえば最初の分岐だけに絞った `oneOf`、循環、外部の `$ref`、スキーマを読まないメディアタイプ、`formData` パラメーターなどです。`--schema` は `--ops` と同じように定義を読み込むだけで、オペレーションは呼びません。

`--skill` は、同じ契約を Agent Skill（`SKILL.md`）に変換します。スキルには、プロファイルとその認証方法、オペレーションの探し方・プレビューの仕方・呼び出し方、失敗の読み方が書かれ、オプションとオペレーションが一覧になります。詳しく説明するオペレーションは 25 個までで、それを超えると 1 つにつき 1 行、最大 200 個までです。出力は `~/.claude/skills/<name>/` に `SKILL.md` として保存してください。`<name>` は出力の `name:` 行の値です（`github` なら `kurama-api-github`）。プロファイル名が英小文字、数字、ハイフンだけでできていない場合は、ハッシュが付加されます。定義が変わったらスキルを生成し直してください。同じ定義からは常に同じバイト列が生成されます。

`--describe` が表示し、エクスプローラーが初期値に使うボディのひな形には、必須のプロパティだけが入ります。各プロパティには、ドキュメントにあれば example、default、enum の最初の値を入れます。任意のプロパティはひな形から外し、その下に名前だけを示します（`optional: labels, reviewer.email`）。これにより、任意プロパティの example の値をうっかり送ってしまうことはありません。

レスポンスの形には任意のフィールドも含まれ、サンプル値ではなくスカラー型の名前を示します。表示するレスポンスは、`200`、`201`、その他の 2xx、`default` の順で最初に見つかったものです。メディアタイプは `application/json`、なければ最初に列挙されたものを使います。スキーマのないレスポンスには形がありません。

ローカルの参照は 6 階層までたどります。1 つのスキーマの要素が 5000 を超える場合は、収まるところまで階層を減らします。循環は空のオブジェクトで打ち切り、`oneOf` / `anyOf` は最初の分岐だけを示します。分岐が値を挙げるだけの場合は、すべての値を示します。`formData` と `cookie` のパラメーター、および解決できない `$ref` には対応していません。該当するオペレーションにはその旨が表示され、呼び出しは拒否されます。

ホーム画面で `Ctrl-K`（または `:`）を押すと、名前の一部で検索できるパレットが開きます。単語の順序は問いません。検索対象は、リストのすべての行、接続できるもの（`connect aws`、`connect github`）、エクスプローラーの履歴にあるリクエスト、ディスク上にある定義（ファイル、または URL のキャッシュ。取得はしません）のオペレーションです。`console dev`、`readonly dev`、`login github`、`open app.sqlite`、`readonly mode` のように、キーで行う操作も見つかります。名前を最後まで入力すると、その名前のものが先頭に来ます。行に対する操作を名前なしで入力すると、選択中の行に対して行います。Enter を押すと、行末に表示されたキーを押したときと同じことをします。オペレーションやリクエストなら、そのフォームを開いた状態でエクスプローラーが開き、閉じるとホーム画面に戻ります。

何も入力しないうちは、最後に使ったものから順に並びます。今回の起動中に使ったもの、エクスプローラーの履歴、監査ログ（自分の呼び出しも記録する設定 `[audit] enabled = true` の場合）が対象で、このために新しく書き込むものはありません。パレットがキー入力ごとに順位付けするのは、最大 20000 件の候補のうち最大 200 件の一致です。

エクスプローラーは端末で開きます。エクスプローラーでは次の操作ができます。

- オペレーションを検索する（`/`）
- 選択中のオペレーションのパラメーター、スコープ、ドキュメントへのリンクを読む（`o` でリンクを開く）
- Enter でフォームを開いて値を入力する（Tab でフィールド間を移動、F1 でヘルプ）
- ボディの行で `e` か `Ctrl-E` を押し、`$EDITOR` でボディを編集する
- Enter でリクエストを送る（CLI と同じコードパスを通る）
- `j` で結果に jq フィルターを適用し、`h` でヘッダーを表示する
- `c`（フォームでは `Ctrl-Y`）で、同じ呼び出しを再現する `kurama api ...` コマンドをコピーする

定義のうち表現できなかったものは、エクスプローラーを閉じた後に `# warning:` 行として表示されます。どの画面も 80x24 以上で動作します。

エクスプローラーは操作名とフィルターを通ったパラメーターの値を `~/.local/state/kurama/history/<api>.jsonl` に追記します（作成時のモードは 600）。`h` で最近のリクエストとお気に入りを表示し、`s` で選択した項目に名前を付けて保存できます。Enter で保存済みのパラメーターと新しい本文テンプレートが入ったフォームを開きます。開くだけでは送信されません。履歴とお気に入りにはリクエストやレスポンスの本文を保存しません。パラメーターは `Authorization`、`X-Api-Key`、`token`、`password` などの名前で判定します。ほかのパラメーターやお気に入りの名前に機密情報を入れないでください。

ある API の履歴を破棄するには、kurama を終了し、その JSONL ファイルを削除してください。その API のお気に入りも削除されます。

JSON の結果では、`t` でツリー表示に切り替わります。矢印キーで移動し、Right と Left でノードを開閉します（配列とオブジェクトにはサイズが表示されます）。`y` で選択中のノードの jq パス（`.items[3].name`）をコピーし、`j` でそのパスを入れた jq 入力を開きます。ツリーがたどるのは開いているノードだけです。1 ノードあたりの子は最大 500 件、全体で最大 2000 行まで表示し、jq のプレビューと同じく 1 MiB を超えるレスポンスでは使えません。数値はパースした値で表示します（`10.00` は `10.0` になります）。テキスト表示ではサーバーが送った桁のままです。

検索、パラメーター、jq の各入力欄では、Left/Right、Home/End（`Ctrl-A/E`）、Backspace/Delete、`Ctrl-U`（カーソルより前を消去）、`Ctrl-W`（直前の単語を消去）が使えます。長い入力でも、全角文字を含めてカーソルが見える位置に保たれます。

jq の入力欄では、Tab で実際のレスポンスからフィールド名を補完します。ネストしたオブジェクトや配列の要素も対象です。Enter を押すと、フィルターを適用する前に選択中の候補を挿入します。F1 で実行可能な例を開けます。選択肢の一覧が開いていないときは、Up/Down でこのセッションで適用したフィルターを呼び出せます。Esc はパネルを 1 つずつ閉じます。ライブプレビューには、CLI と同じ jq エンジンで最初のいくつかの出力か、インラインのエラーが表示されます。1 MiB を超えるレスポンスや JSON でないレスポンスにはプレビューが出ませんが、Enter でフィルターを適用することはできます。コピーされる CLI コマンドには、補完後のフィルターが入ります。

## ファイルの分析
<!-- en: c571a7c6d64e -->

`kurama data` は、ローカルまたは S3 上の CSV、JSONL/NDJSON（gzip を含む）、Parquet のファイルを、組み込みの DuckDB でクエリします。スキーマの確認、行のプレビュー、列の要約、JOIN を含む読み取り専用 SQL の実行、ローカルの CSV や Parquet への結果のエクスポートができます。S3 へのアクセスには既存の AWS プロファイルを使い、kurama のほかの機能と同じ AssumeRole の流れを通ります。DuckDB の CLI や拡張機能をインストールする必要はありません。

```bash
kurama data ./events.jsonl
kurama data 'https://my-bucket.s3.amazonaws.com/orders.parquet' --aws-profile ops
kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --jq '.rows'
kurama data --from ./orders.csv --describe data --json
kurama data --from ./events.jsonl --query 'SELECT count(*) FROM data' --json
kurama data --from './orders/*.parquet' --query 'SELECT sum(amount) FROM data' --json
kurama data --from 's3://my-bucket/orders.parquet' --aws-profile ops --region ap-northeast-1 --preview data --json
kurama data --from ./orders.csv --query 'SELECT * FROM data' --export ./orders.parquet
kurama agent data --json
```

1 つのファイルはテーブル `data` であり、ファイル自身の名前でも同じテーブルとして読めます。`events.jsonl` なら `FROM events`、`order.2026-08.csv` なら `FROM "order.2026-08"` です。`--tables` は両方の名前を一覧にします。`./orders/*.parquet` のような複数のファイルは、テーブル `data` だけになります。

JSON の数値は、どれだけ長くてもすべての桁を保った数値です。そのため `--jq '[.rows[] | select(.[1] > 500)]'` は値の大小で比較します。フィルターの中では、小数部のある数値は約 15 桁までで比較されるため、それより長いものは SQL の中で比較してください。JSON に対応する数値がない `NaN` と無限大は文字列です。リストや構造体はその JSON を文字列にしたもので、`fromjson` で中の値を取り出せます。

S3 のオブジェクトはバケット自身のリージョンで読みます。AWS プロファイルにそのリージョンを書いておく必要はなく、`--region` で固定することもできます。AssumeRole はプロファイルのリージョンで実行します。

名前付きの `[data.*]` ワークスペースで複数のソースを結合できます。`status --kind data --json` は、接続せずにワークスペースを一覧表示します。コマンドラインで指定した入力は、既定でプレビューされます。ソースが 1 つだけなら、`--describe`、`--preview`、`--summary` にテーブル名は要りません。`--jq` は結果を 1 件 1 行で出し（`.rows[] | @tsv` など）、失敗時の終了コードはそのまま保ちます。

結果には行数とバイト数の上限が明示されており、切り詰められた結果は終了コード 1 で終わります。Parquet では、`--describe` で行グループ、各列の圧縮後サイズ、min/max 統計の有無も表示するので、クエリを書く前に重い列を見つけられます。入力バイト数の上限は、オペレーションが最初から最後まで読む量だけを制限します。そのため、上限より大きいオブジェクトでもメタデータの読み取りは拒否されません。

S3 からの読み取りでは、発行したリクエストと転送したバイト数を報告します。端末では、エンジンの実行中に経過秒数を表示し、タイムアウト時にはクエリが参照していた列を示します。エクスポートは結果をすべて書き出し、既存のファイルの上書きは拒否します。

CSV の先頭にある、列に合わない行 (ヘッダーの上の表題など) は読まれません。結果には、その行数が示されます。

```text
# 1 leading line of data not read: the rows that fit the columns start below. --header or --delimiter (header or delimiter in [data.*]) makes this an error.
```

`--json` では、`meta.sources` の各ソースの `skipped_lines` がその行数です。glob では最初のファイルの行数だけを示します。その場合は、ほかのファイルでも行が読まれていない可能性があることを併せて表示します。

DuckDB は `#` をコメントの始まりと見なすことがあります。そのときは、`a # b` が `a ` と読まれ、`#` で始まる行は読まれません。結果にはその旨が示されます (`meta.sources` の各ソースの `guessed_comment`)。

```text
# "#" begins a comment in data: rows can be missing and values cut. --comment '' reads them; naming the character keeps it and ends this note (comment in [data.*]).
```

`--comment '#'` はコメントとして扱うこと、`--comment ''` はコメントのないファイルであることを指定します。`--comment ''` では、行の形になっていない行があるとクエリが失敗します。

`01/02/2024` は 2 月 1 日とも 1 月 2 日とも読めます。DuckDB はファイルの先頭部分を見て順序を 1 つに決めます (多くの場合は日が先)。先頭部分の日付が別の順序でも読めるときは、どの順序で読んだかが結果に示されます (`meta.sources` の各ソースの `guessed_date_format` または `guessed_timestamp_format`)。

```text
# the dates of data are read as %d/%m/%Y, and could be in another order. --date-format, or --timestamp-format for one with a time, decides it and ends this note (date_format in [data.*]).
```

実在するパスは、`*`、`?`、`[` を含んでいてもそのファイルを指します (`kurama data 'report[1].csv'`。この場合のテーブル名は `data` だけです)。これらに加えて `\` も含むパスは拒否されるので、名前を変えてください。それ以外で `*`、`?`、`[` を含むパスはパターンです。S3 の URL も同じで、これらの文字を含むキーは読めません。

実行できない SELECT は、行を読む前に、何がどこで間違っているかを示して終わります。

```text
error[DATA_INVALID]: no column "amout" here (line 1, column 8); the tables read have "id", "amount"; did you mean "amount"?
```

示す名前は最大 10 個です。存在しないテーブル（テーブルの一覧を示します）、構文エラー、1 つの SELECT ではない文にも、それぞれ別のメッセージがあります。メッセージに入るのは、文字、数字、`_`、`-`、`.`、空白だけでできた名前に限られるため、引用符で囲んだ URL は出ません。ヘッダーのない CSV の列名は、`--describe` が示すとおり先頭行の値です。

端末で `kurama data <WORKSPACE>` を実行すると、データエクスプローラーが開きます。パスや S3 の URL では `--explore` を付けます。

```bash
kurama data lake                         # the sources of [data.lake]
kurama data ./orders.csv --explore       # one file, starting on its first rows
```

操作はデータベースエクスプローラーと同じです。Enter でソースの列、`p` で先頭の行を表示し、`s` で読み取り専用の SELECT を 1 つ入力して Enter で実行します。`/` は結果の列を名前の一部で探し、`n` で次の列に移ります。`v` で画面にある行をグラフに、もう一度押すと列ごとの要約にします。ソースは読み直しません。`y` でセル、`Y` で行、`c` で表示中の内容を出力する `kurama data` コマンドをコピーします。実行できない文は入力したまま残り、その下に理由が出て、カーソルが間違いのある位置に移ります。`Esc` で実行中のスキャンを止めます。どのリクエストにもコマンドラインと同じ上限があり、上限で切り詰めた結果にはその旨が出ます。

ホーム画面では Data の行で Enter を押すとエクスプローラーが開きます。S3 エクスプローラーでは、`d` でオブジェクトを開くリクエストを表示します。詳しくは [configuration, limits and verification](docs/development/data.md) を参照してください。

## S3 の閲覧
<!-- en: 1daa55c61f05 -->

`kurama s3 <S3>` は、`[s3.*]` 接続のロールでバケットをたどります。

- `--list`: 1 階層分（共通プレフィックスとオブジェクト）を表示します。`--recursive` を付けると、プレフィックス以下のすべてのキーを表示します。
- `--search TEXT`: TEXT を含むキーだけを残します（大文字と小文字を区別し、パターンではありません）。
- `--buckets`: バケットを一覧表示します。

1 回の実行で調べるエントリは最大 `--max-objects` 件で、`complete` かどうかを報告します。`--cursor` で止まったところから続けられます。キーは書かれたとおりに読みます。`--head` は 1 つのオブジェクトのメタデータを、`--preview` は内容の一定範囲を、`--search-content` はプレフィックス以下のオブジェクトからテキストを含む行を読みます。内容がディスクに書かれることはありません。

```toml
[s3.assets]
aws_profile = "dev"
bucket = "example-assets"
prefix = "reports/"
```

```bash
kurama s3 assets --list
kurama s3 assets s3://example-assets/reports/ --search invoice --json
kurama s3 assets                  # the S3 explorer, on a terminal
kurama s3 --aws-profile dev       # the same without an [s3.*] section
kurama agent s3 --json     # operations and default bounds, no config read
kurama status --kind s3 --json    # the [s3.*] connections, nothing reached
```

`--aws-profile PROFILE` をセクションの代わりに使えるので、設定ファイルがなくても動きます。バケット一覧、または続けて書いた TARGET から始まります。kurama がプロファイルを推測して選ぶことはありません。エージェントの実行にはセクションが必要です。

端末でオペレーションを付けずに `kurama s3 <S3>` を実行すると、S3 エクスプローラーが開きます。ホーム画面では、AWS プロファイルの行で `s` を押すとそのプロファイルで、S3 の行で Enter を押すとその接続で開きます。S3 の行には、その接続の AWS プロファイルの MFA セッションが表示されます。エクスプローラーはバケット一覧、または `[s3.*]` のバケットとプレフィックスから始まり、1 階層ずつ 1 ページ単位で一覧表示します。オブジェクトは先頭 64 KiB をプレビューし、`n` で次の範囲を読みます。

- `/`: 一覧済みの行を絞り込みます。
- `b`: 名前を指定してバケットやプレフィックスへ移動します。バケットを一覧する権限がロールにない場合は、エクスプローラーが名前を尋ねます。
- `s`: プレフィックス以下のすべてのキーを検索します。`g`: オブジェクトの行を検索します。どちらもプレフィックスと上限を示したフォームから始まり、結果を届いた順に表示します。`Esc` で止めても、見つかった結果は残ります。
- `d`: CSV、JSONL、Parquet のオブジェクトで、そのオブジェクトを開く `kurama data` のリクエスト（`--head --json` が返すのと同じ `next_actions`）を表示します。`y` でそのコマンドをコピーします。実行はしません。

ロールは画面を開く前に引き受け、認証情報の残り時間が 1 分を切ったときだけ引き受け直します。
## データベース
<!-- en: b8d6847ade15 -->

`kurama db` は、設定したデータベースか、パスで指定した SQLite ファイルを読みます。DSN を組み立てたり、パスワードを探したり、`mysql` のコマンドラインを手で書いたりする必要はありません。

```bash
kurama db app --tables --json
kurama db app --describe public.orders
kurama db app --preview orders --columns id --columns status --max-rows 20
kurama db app --query 'SELECT status, count(*) FROM orders GROUP BY status' --jq '.rows'
kurama db app --query 'SELECT * FROM orders WHERE id = ?' --param 42 --json
kurama db ./fixtures/app.sqlite3 --preview orders
kurama db app                     # the database explorer, on a terminal
```

ターミナル上で操作を指定せずに `kurama db <DB>` を実行すると、データベースエクスプローラーが開きます。

- 左ペインにはテーブルとビューが 1 ページずつ並びます。`/` で取得済みの項目を絞り込めます。
- 右ペインには、カラム（`Enter`）、先頭の行（`p`）、`s` の後に入力した 1 文の結果（`e` で `$EDITOR` を開いて編集することもできます）を表示します。
- 結果はセル単位でスクロールします。`Enter` でセルを枠の中に表示し、値が収まらないときは最後の行でそう伝えます。`y` / `Y` でセル全体または行をコピーします。`/` は列を名前の一部で探し、`n` で次の列に移ります。
- `v` で、画面にある行をグラフにします。日付に対する数値は折れ線、名前ごとの数値は棒、繰り返し現れるテキストは値ごとの件数です。選択中の列で描くものが決まり、`←→` でグラフのある次の列に移ります。数値の列が 1 つだけのときとバイナリの列には、グラフがありません。もう一度 `v` を押すと列ごとの要約（NULL の数、異なる値の数、最小値、最大値、分布）になり、さらに押すと行の表示に戻ります。異なる値の数は、照合順序にかかわらず、表示が異なるものを別の値として数えます。テキストは文字の順に、SQLite の列は保存されている値の種類に従って並べます。期間、配列、enum や、SQLite で数値とテキストが混ざった列のように、並び順がわからない列では、最小値と最大値が `-` になります。リクエストは送りません。途中で切り詰めた結果のグラフには、何行から描いたかが出ます。
- `c` で、表示中の内容を出力する `kurama db` コマンドをコピーします。

シークレット、トンネル、接続は画面が表示される前に一度だけ開き、画面を閉じるまで保持します。リクエストはそれぞれ独立した読み取り専用トランザクションで、`query_timeout_secs` の制限のもとで実行します。`Esc` を押すと実行中の文を止めますが、SQL と直前の結果は残ります。ターミナルがない場合、同じ呼び出しは終了コード 2（`DB_INVALID`）で終わります。

<p align="center">
  <img src="docs/assets/kurama-db.png" alt="SQLite ファイルを開いたデータベースエクスプローラー。左に 3 つのテーブルとビュー、右に customers のプレビュー、ヘッダーに READ ONLY の表示" width="100%">
</p>

```toml
[db.app]
engine = "sqlite"
path = "/absolute/path/app.sqlite3"

[db.orders]
engine = "postgresql"          # or "mysql"
host = "db.internal.example.com"
database = "app"
username = "app_reader"
password = "op://Agent/<item-id>/password"   # a reference, never the password
tls = "verify-full"            # the default; "verify-ca" does not check the host

[db.managed]                   # the two fields of one RDS managed secret
engine = "postgresql"
host = "orders.abc123.ap-northeast-1.rds.amazonaws.com"
database = "app"
username = "aws-secrets://dev/rds!cluster-abc123#username"
password = "aws-secrets://dev/rds!cluster-abc123#password"

[db.orders-dev]
engine = "mysql"
host = "rds.internal.example.com"
database = "app"
username = "op://Agent/<item-id>/username"
password = "op://Agent/<item-id>/password"
allow_write = false

[db.orders-dev.tunnel]            # reached only through a bastion
kind = "ssm"
aws_profile = "dev"
instance_name = "orders-bastion"

[db.ledger]                    # RDS, Aurora or Aurora DSQL with IAM authentication
engine = "postgresql"
host = "<cluster-id>.dsql.ap-northeast-1.on.aws"
database = "postgres"
username = "admin"

[db.ledger.iam]                # in place of password
aws_profile = "dev"
```

読み取りで書き込みは起きず、1 つの文が 2 つに化けることもありません。SQLite ファイルは読み取り専用で開き、SQLite がどの文も実行する前に文の数を数えるので、`SELECT 1; DROP TABLE t` が実行されることはありません。サーバーでは、文を読み取り専用トランザクションの中で実行します。パラメーターはバインドするため、値が SQL として解釈されることはありません。JSON の数値はデータベースのすべての桁を保った数値なので、`--jq` は値の大小で比較します。PostgreSQL の真偽値は `true` か `false` で、それ以外の値は文字列か `null` です。SQLite ファイルにないテーブルを指定すると、エラーがあるテーブルの一覧を示します。`--schemas` と `--tables` はページ単位で返します（`--limit` と、次のページ用のカーソル）。`--query` には行数とバイト数の上限があり、途中で止めた場合はそう伝えます。タイムアウトしたときは、接続をただ切るのではなく、2 本目の接続から文をキャンセルします。サーバーが応答しなくなっても実行は終わります。キャンセルから `connect_timeout_secs` が過ぎるか、もう一度 Ctrl-C を押すと待つのをやめます。

踏み台からしか届かないデータベースには、AWS Systems Manager（SSM）でトンネルを張ります。kurama は踏み台を `Name` タグで探し（`instance_id` を指定することもできます）、SSM エージェントがオンラインでない踏み台は使いません。Session Manager プラグインにはセッショントークンをコマンドラインではなく環境変数で渡し、呼び出しがどう終わってもセッションとプラグインを終了させます。接続先はローカルのポートですが、サーバーの証明書には、直接接続するときと同じく、設定した `host` が載っている必要があります。載っていない場合（CNAME、別名、IP アドレスなど）、kurama はユーザー名を送る前に止まり、期待したホスト名をエラーに示します。`host` を証明書に載っている名前にしてください。別の名前で知っているサーバーなら、`tls = "verify-ca"` で名前の確認を省けます。その場合は、信頼する認証局が署名していれば、どのホストの証明書でも通ります。公開の Web 認証局は常に信頼され、`ca_file` はそこに追加されます。これらを決めるのはセクションだけです。`PGHOSTADDR` や `PGSSLROOTCERT` など `psql` 用の環境変数は接続に影響しません。`kurama exec` で起動するコマンドには、これまでどおり渡ります。

IAM で認証するユーザーには、保存しておくパスワードが要りません。`[db.<name>.iam]` に AWS プロファイルを指定すると、そのプロファイルのロールが 15 分間有効なトークンに署名します。RDS、Aurora、Aurora DSQL はこのトークンをパスワードとして受け付けます。トークンはローカルで作られ、送り先はデータベースだけです。ロールには、データベースユーザーに対する `rds-db:connect`（RDS、Aurora）か `dsql:DbConnect` / `dsql:DbConnectAdmin`（Aurora DSQL）の権限が必要です。権限がない場合、ログインを拒否するのは AWS ではなくデータベースです。

書き込みには `--execute` を使います。接続を開く前に 2 つのチェックがあり、どちらかを満たさなければ拒否します。セクションに `allow_write = true` があること、そして呼び出しに `--rollback` か `--commit` が付いていることです。確認のプロンプトは出ません。`--rollback` はすべての文を実行したうえで何も残さないので、変更を加える前にその影響を測れます。`COMMIT` のように自分でトランザクションを終える文は拒否します。`CREATE TABLE` のように MySQL が自動でコミットする文も、`--rollback` では拒否します。`--max-affected-rows` は、想定より多くの行を変更した文を、コミットの後ではなく前の段階でロールバックします。変更が失敗したときも、何が残ったかを stdout の JSON の `meta.transaction.outcome` で示します。値は `committed`、`rolled_back`、`not_committed`（コミットはされていないが、データベースがロールバックを確認しなかった）、`unknown`（COMMIT を送ったが、結果が届く前に接続が切れた）のいずれかです。詳しくは [ガード、上限、未検証の事項](docs/development/database.md) を参照してください。

## MFA セッションキャッシュ
<!-- en: 20c3f2b08bbc -->

macOS では、kurama は `GetSessionToken` で得た認証情報をログインキーチェーンのサービス `kurama-session` に、MFA デバイスの ARN をキーにして保存します。同じデバイスを使うプロファイルはどれも、`AssumeRole` を呼ぶときにこのセッションを使い回すので、TOTP を改めて取得することはありません。セッションの有効期間は既定で 12 時間で、残りが 1 分以下になると更新します。JSON 出力やシェルの export スクリプトに出てくるのは、最終的なロールの認証情報だけです。

MFA デバイスは IAM ユーザーのもので、AWS はロールには MFA セッションを発行しません。そのため、`mfa_serial` のあるプロファイルにロールが署名する場合（`source_profile` が SSO プロファイルや、アクセスキーのないロールの場合）、kurama はキャッシュを読む前に止まり、直すべき設定を示します。`mfa_serial` を削除するか、そのユーザーのアクセスキーを持つプロファイルを `source_profile` に指定してください。AWS のファイルにも 1Password にもそのプロファイルのキーがない場合も、キャッシュしたセッションは使いません。別のツールが AWS のファイルに書いた一時的なキーは、ユーザーのキーと区別しません。AWS は新しいセッションを発行しませんが、キャッシュしたセッションは使われます。

新しいセッションのコードは 1Password のアイテムから取得します。コードを持つアイテムがない場合は、端末で実行したコマンドがコードを尋ねます。

```text
$ kurama exec dev -- aws s3 ls
MFA code for arn:aws:iam::123456789012:mfa/me: 123 456
```

質問は stderr に出し、読むのはその 1 行だけです。そのため `eval "$(kurama env dev)"` はそのまま使え、`exec` が起動するコマンドは stdin の続きを受け取ります。空行か `Ctrl-C` で終了します。AWS のキーを先に読み、取得できない場合（キーがアイテムにあり、`op` が入っていないときなど）は尋ねずに終了します。`kurama api` が尋ねるのはコマンドラインで指定したリクエストのときで、エクスプローラーはロールなしで開きます。stdin か stderr が端末でないとき、エージェントの実行のとき、エクスプローラーを開いたあとは何も尋ねず、そのリクエストは `MFA_TOKEN_UNAVAILABLE`（終了コード 3）で終わります。

```bash
# Get the session up front, for example before starting an agent that runs
# `kurama exec` without a terminal. Nothing is requested while it is valid.
kurama login ops

# Remove cached sessions for every distinct MFA device in the AWS profiles.
# This also works when session_cache.enabled is false.
kurama logout --all
```

`kurama logout --all` は、設定にある OAuth ソースのトークンもローカルから削除します。ログアウトしても、シェルに設定済みの環境変数や実行中の子プロセスは変わりません。zsh 連携を使っている場合は、認証情報を展開した各シェルで `kurama unset` を実行してください。1 コマンドだけなら、作業に必要な権限に絞ったロールで `kurama exec` を使います。子プロセスには認証情報が渡るため、信頼できるコマンドだけを実行してください。

<details>
<summary><strong>キャッシュの動作、有効期間、リトライ</strong></summary>

毎回 MFA 付きで直接 AssumeRole を呼ぶには、`[aws.session_cache] enabled = false` を設定します。この場合、保存先がないので `kurama login` はエラーになります。エントリがない場合やキーチェーンのエラーが起きた場合は新しい MFA セッションを取得し、キャッシュへの書き込みに失敗してもロールの引き受けは止まりません。Linux でセッションがキャッシュされるのは、[動作環境](#動作環境)の `KURAMA_SESSION_STORE` を設定した場合だけです。

キャッシュしたセッションを STS が無効とした場合は、一度だけ更新します。そのセッションでのロールの引き受けを AWS が拒否した場合も、新しいセッションで一度だけ試します（最近の MFA を求めるロールがあるためです）。それまでのセッションは、新しいものに置き換わるまでほかのロールのために残り、コードがなければ拒否の内容をそのままエラーとして返します。どちらの経路でも STS が 1Password のコードを拒否した場合、kurama は次の 30 秒の区切り（に 1 秒の余裕を足した時点）まで待ち、新しいコードを取得して一度だけリトライします。同時に始めたコマンドは同じコードを読み、AWS はそれを一度しか受け付けません。残りのコマンドは待った後にキャッシュを読み直し、最初のコマンドが保存したセッションを使います（`kurama login --force` は使いません）。入力したコードが拒否された場合は、AWS が受け付けなかったことを質問に添えて、待たずに尋ね直します（全部で 3 回まで）。AWS は同じコードを一度しか受け付けないので、まだ使っていないコードを入力してください。キャッシュヒットや待機のメッセージは stderr に出るので、stdout の JSON は汚れません。

キャッシュされる認証情報は、MFA 認証済みの IAM ユーザーの認証情報です。そのため、そのユーザーが引き受けられるロールならどれでも引き受けられます。有効期間はロールのセッション期間とは別です。キーチェーンのエントリを消しても消えるのはローカルのコピーだけで、AWS が発行済みのセッションは失効しません。

</details>

<details>
<summary><strong>キーチェーンのプロンプトと無人実行</strong></summary>

macOS は、あるバイナリが初めてエントリを読むときにキーチェーンへのアクセス許可を求めます。**常に許可** を選んでください。セッションとトークンについては、拒否しても問題はありません。キーチェーンはキャッシュにすぎず、読めなかったものは取得し直します。貼り付けたキーはキャッシュではありません。読めない場合は `SECRET_UNAVAILABLE`（終了コード 3）で止まり、kurama がキーを置き換えることはありません。ターミナルで kurama を許可するか、`kurama login <source> --force` で新しいキーを貼り付けてください。リリースバイナリはアドホック署名なので、アップグレードのたびにエントリごとにもう一度確認されます。ソースからビルドして `cargo xtask install-signed` でインストールした場合は、ローカルのコード署名 ID で署名されます。証明書の準備は一度だけで、手順は [セットアップガイド](docs/development/setup.md#keychain-prompts) にあります。`cargo install` を使うと、この署名は上書きされます。

ヘッドレス実行では、キャッシュを読む間キーチェーンの対話を無効にします。そのため、キーチェーンがロックされている場合や、承認が必要なエントリの場合は、ダイアログを待たずにエラーを返します。無人で使う前に、キーチェーンのロックを解除し、対話的にバイナリを許可しておいてください。キーチェーンアダプターは、Keychain Services を通してログインキーチェーンの汎用パスワードを読み書きします。

</details>

## プロキシ経由の STS
<!-- en: 496c242b2f50 -->

IAM ポリシーによっては、許可された IP アドレス（`aws:SourceIp`）以外から来たリクエストについて、ソースのキーのあらゆる操作を拒否します。そのアドレスから外に出るプロキシを指定すると、kurama 自身が送る STS リクエストはすべてそのプロキシを通ります。

```toml
[aws]
sts_proxy = "socks5h://proxy.example.com:1080"   # or "http://127.0.0.1:8118"
```

- 対象のリクエスト: GetSessionToken と、長期キーと MFA セッションのどちらで署名した AssumeRole も含みます。その後ロールの認証情報で行う操作は、こうしたポリシーの制限を受けません。kurama はこれ以外のものをプロキシに通しません。S3、Systems Manager、Secrets Manager、コンソールのフェデレーション、OAuth、`[api.*]`、1Password、データベースはこれまでどおり接続し、`kurama exec` が起動するコマンドにもプロキシの環境変数は渡りません。
- AWS SDK が送るリクエストは対象外です。`web_identity_token_file` か `credential_source` のあるプロファイルのロールと、`~/.aws/credentials` だけに書かれたロールは SDK が自分で引き受け、このマシン自身のアドレスからリクエストを送ります。そのため、プロキシのアドレスだけを許可する信頼ポリシーには拒否されます。SSO プロファイルのロールを IAM Identity Center に求めるリクエストも直接送ります。
- スキーム: `http://` と `https://` は HTTP プロキシを指し、kurama は CONNECT を依頼します。`socks5h://` は STS のホスト名をプロキシ側で名前解決する SOCKS5 プロキシ、`socks5://` は kurama が名前解決したアドレスを渡す SOCKS5 プロキシです。ポートを書かない SOCKS の URL は 1080 番を使います。
- どのスキームでも、プロキシのホスト名にはパーセントエンコードと国際化ドメイン名（IDNA）を使えます。
- 値は config.toml を読むときに検証します。ホストと省略可能なポートだけからなる URL で、ポートの後ろには末尾の `/` 以外に何も続かず、ユーザー名やパスワードを含まないことが条件です。秘密情報はこのファイルに置かず、kurama はプロキシの認証情報を送りません。埋め忘れた `{host}` のようにアドレスとして使えないホスト名を含め、それ以外の値はその行を示す `CONFIG_INVALID`（終了コード 2）になり、`kurama config check` にも表示されます。検証の時点ではプロキシに接続しません。
- kurama がプロキシに接続できない場合は `STS_SERVICE_ERROR`（終了コード 1）で失敗し、メッセージに `[aws] sts_proxy` とプロキシを示します。
- このキーがなければ、STS はこれまでどおり呼び出されます。kurama が `HTTPS_PROXY` や `ALL_PROXY` から値を補うことはありません。

## Kurama の目指すもの
<!-- en: ed9fe92e6325 -->

<p align="center">
  <img src="docs/assets/kurama-logo.png" alt="Kurama のロゴ。白い狐、山、赤い太陽、鳥居" width="220">
</p>

プロジェクト名の **Kurama（鞍馬）** は京都の北にある鞍馬山に由来します。コマンド名は小文字の `kurama` です。

目指しているのは、開発者が対象のアカウントと操作を確認し、調査に必要な情報だけをエージェントに渡せる環境です。現在の機能は[使い方](#使い方)に、今後試したいことは[ビジョン](VISION.md)、[設計原則](PRINCIPLES.md)、[ロードマップ](ROADMAP.md)にまとめています。

## 開発
<!-- en: eb3a85cfd523 -->

<p align="center">
  <a href="https://github.com/ynishimura/kurama/actions/workflows/pr.yml"><img src="https://img.shields.io/github/actions/workflow/status/ynishimura/kurama/pr.yml?branch=main&amp;label=PR%20checks&amp;style=flat-square&amp;logo=githubactions&amp;logoColor=38a1db&amp;labelColor=222d3d&amp;color=384557" alt="main の PR チェック"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/ynishimura/kurama"><img src="https://img.shields.io/ossf-scorecard/github.com/ynishimura/kurama?label=OpenSSF%20Scorecard&amp;style=flat-square&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Scorecard"></a>
  <a href="https://www.bestpractices.dev/projects/15111"><img src="https://img.shields.io/cii/level/15111?style=flat-square&amp;label=OpenSSF%20Best%20Practices&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Best Practices: passing"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.95.0%2B-384557?style=flat-square&amp;logo=rust&amp;logoColor=38a1db&amp;labelColor=222d3d" alt="Rust 1.95.0 以降"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-384557?style=flat-square&amp;labelColor=222d3d" alt="ライセンス: MIT"></a>
</p>

コントリビューションを歓迎します。クローンからプルリクエストまでの流れは [CONTRIBUTING.md](CONTRIBUTING.md) に、脆弱性を非公開で報告する方法は [SECURITY.md](SECURITY.md) にあります。ユーザーから見える変更は [CHANGELOG.md](CHANGELOG.md) にまとめています。ビルドに何が含まれ、どのライセンスのもとにあるかは [docs/development/licenses.md](docs/development/licenses.md) に、リリースのビルド・署名・公開の手順は [docs/development/releasing.md](docs/development/releasing.md) にあります。

開発の流れ（ビルド、テスト、開発版ビルドを自分のシェルで試す方法、キーチェーンのプロンプト）は [docs/development/setup.md](docs/development/setup.md) で説明しています。アーキテクチャのメモは [docs/development/fp-architecture.md](docs/development/fp-architecture.md) にあります。

クローンしたら、一度だけ `mise trust` と `mise run setup` を実行して、開発ツールと Git フックをインストールします。push のたびに Lefthook が `cargo xtask branch-check --quick`（`main` では `cargo xtask check`）を実行し、チェックが失敗すると push を止めます。`--quick` を付けなければ、変更に関係するシナリオも実行します。プルリクエストを出す前に実行してください。GitHub では、すべてのプルリクエストで Ubuntu 上でフォーマット、clippy、ユニットテスト、アーキテクチャ規則の検査と、一部のシナリオが動き、いずれもマージの必須条件です。ゲート全体は手動実行で動き、実行時に Ubuntu、macOS、またはその両方を選び、必要ならカバレッジも選べます。詳しくは [セットアップガイド](docs/development/setup.md#local-checks-before-push) を参照してください。

```bash
cargo xtask doctor          # toolchain and fake environment are ready
cargo xtask map             # where each feature lives and how it is verified
cargo xtask conflicts 12 34 # whether issues 12 and 34 can be implemented at the same time
cargo test --features test-fakes # unit, integration, architecture and scenario tests
cargo xtask verify all      # run the binary against fake STS, OAuth, API and 1Password
cargo xtask tui-check       # TUI: render snapshots, PTY scenarios, screen artifacts
cargo xtask check           # the gate: fmt, clippy -D warnings, every test; then caps target/ at 12GB
mise run sweep              # drop incremental caches, then the oldest artifacts, until target/ is under 12GB
```

対話型の TUI は、非対話のプロファイルコマンドと同じ TEA ランタイムと AssumeRole 実行器を使います。画面は 2 つの方法で検証しています。1 つ目として、すべての状態を 80x24、100x30、120x40、160x50 で描画し、`tests/tui_snapshots/` と比べます。2 つ目として、`tui_*` シナリオが疑似端末上で実際のバイナリを操作し、`target/agent/tui/` の下に `screen.txt`、`screen.ansi`、`screen.png` を書き出します。[docs/development/tui-testing.md](docs/development/tui-testing.md) を参照してください。

この README のスクリーンショットと GIF は [VHS](https://github.com/charmbracelet/vhs)（0.12.1 以降。0.12.0 はファイルを書き出しません）で録画しています。録画は架空のプロファイルを入れたサンドボックスで行うので、実在のアカウントは映りません。撮り直すには、`docs/assets/demo/setup.sh` を実行してから、リポジトリのルートで `vhs docs/assets/demo/<name>.tape` を実行します。`<name>` は `tui`、`explorer`、`first-run` のいずれかです。

### AI エージェントと開発する
<!-- en: 9cd245578a5a -->

コーディングエージェント（Claude Code、Codex、Cursor など）の入口は [AGENTS.md](AGENTS.md) です。上に挙げたコマンド、レイヤーのルール、不変条件、完了の定義をまとめています。`.agent/features/` は機能ごとに、そのファイル、テスト、実行時シナリオを対応づけています。`cargo xtask verify` は、プルリクエストに載せる検証レポートを作ります。

## ライセンス
<!-- en: 2fbb52fc0150 -->

MIT ライセンスです。詳しくは [LICENSE](LICENSE) ファイルを参照してください。

## 謝辞
<!-- en: 9655618c25f9 -->

- [awsume](https://awsu.me/) に着想を得ました
- TUI は [Ratatui](https://github.com/ratatui-org/ratatui) で構築しています
- [AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust) を使っています

<p align="center">
  <sub>京都に着想を得て、ターミナルのために作りました。</sub>
</p>
