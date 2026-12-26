<!-- en: 623fe79807b8 -->
<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/?lang=ja"><img src="docs/assets/kurama-cover.ja.webp" alt="Kurama 鞍馬: 鍵は渡さず、使わせる。赤い月の下、山の尾根に立つ白い狐。" width="100%"></a>
</h1>

<p align="center">
  Claude Code や Codex に GitHub などの API、AWS、データベースを使わせるための CLI です。<br>
  認証は Kurama が行うので、鍵をチャットや設定ファイルに貼る必要はありません。<br>
  自分でターミナルから使うこともできます。
</p>

<p align="center">
  <a href="https://github.com/ynishimura/kurama/releases/latest"><img src="https://img.shields.io/github/v/release/ynishimura/kurama?style=flat-square&amp;labelColor=222d3d&amp;color=ff603b" alt="最新リリース"></a>
  <a href="docs/guide/install.ja.md#動作環境"><img src="https://img.shields.io/badge/macOS%20%7C%20Linux-384557?style=flat-square" alt="macOS と Linux に対応"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-384557?style=flat-square&amp;labelColor=222d3d" alt="ライセンス: MIT"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/ynishimura/kurama"><img src="https://img.shields.io/ossf-scorecard/github.com/ynishimura/kurama?label=OpenSSF%20Scorecard&amp;style=flat-square&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Scorecard"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="https://ynishimura.github.io/kurama/?lang=ja#watch">画面を触ってみる</a> ·
  <a href="docs/guide/README.ja.md">ガイド</a> ·
  <a href="https://ynishimura.github.io/kurama/commands.html">コマンド一覧（英語）</a> ·
  <a href="CHANGELOG.md">変更履歴</a>
</p>

```sh
brew install ynishimura/tap/kurama
kurama
```

<a href="https://ynishimura.github.io/kurama/?lang=ja#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.ja.webp">
    <img src="docs/assets/kurama-tour.ja.webp" width="100%" alt="kurama の画面の記録。エージェントが GitHub の issue を一覧にして CSV を集計し、issue を閉じようとして拒否され、許可を得て閉じる。続いて GitHub API を検索して呼び出し、CSV に SQL で問い合わせて結果を棒グラフにする。">
  </picture>
</a>

*実際の kurama の画面を、架空のアカウントとデータで記録したものです。[サイトでは 1 手ずつ動かせます](https://ynishimura.github.io/kurama/?lang=ja#watch)。*

## できること
<!-- en: de6eb396e543 -->

| やりたいこと | コマンド | 詳しく |
| --- | --- | --- |
| 使えるものを一覧にし、いま使えるかを確かめる | `kurama` | [ターミナル画面](docs/guide/tui.ja.md) |
| AWS のロールでコマンドを実行する | `kurama exec dev -- aws s3 ls` | [コマンド](docs/guide/usage.ja.md) |
| いまのシェルのロールを切り替える | `kurama env dev` | [シェルの設定](docs/guide/install.ja.md) |
| ロールで AWS コンソールを開く | `kurama console dev` | [AWS コンソール](docs/guide/usage.ja.md#aws-コンソール) |
| API を呼び出し、応答から 1 項目だけ取り出す | `kurama api github /user --jq .login` | [API と OAuth](docs/guide/api.ja.md) |
| API の操作を探し、フォームに入力して送信する | `kurama api github` | [OpenAPI エクスプローラー](docs/guide/openapi.ja.md) |
| CSV、JSONL、Parquet を SQL で調べる（S3 上でも） | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [ファイルと S3](docs/guide/data.ja.md) |
| PostgreSQL、MySQL、Aurora DSQL、SQLite の中を見る | `kurama db app` | [データベース](docs/guide/databases.ja.md) |
| エージェントが何をしたかを見る | `kurama audit --watch` | [監査ログ](docs/guide/agents.ja.md#監査ログkurama-audit) |

`dev` と `app` は、設定にある名前の例です。`~/.aws/config` のプロファイルは、そのまま一覧に出ます。使える名前は `kurama status`、データベースは `kurama status --kind db` で一覧できます。

GitHub、Google Sheets / Docs / Drive、Slack、Linear、Jira、Zendesk、Backlog、Contentful、OpenAI、ElevenLabs、Fireworks は設定が付属しています。ほかの API も、鍵、OAuth 2.0、AWS 署名のどれかで呼び出せるものなら、数行の設定で追加できます。OpenAPI の定義か GraphQL があれば、操作を一覧から選んで呼び出せます。

## aws-vault や op run との違い
<!-- en: 73e4d1c3b884 -->

`aws-vault exec` や `op run` は、起動したコマンドに認証情報を環境変数で渡します。`kurama exec` も同じです。`kurama api` と `kurama db` は、Kurama が自分でリクエストを送り、応答だけを返します。そのため、実行したエージェントに鍵は渡りません。`gh` のような CLI がある API でも、エージェントの書き込みをいったん止め、呼び出しを記録できます。

Kurama は手元のマシンで動く CLI で、Kurama 自身のサーバーはありません。通信する相手は、利用するサービスと、その認証や API の定義の取得先だけです。利用状況も送信しません。

## はじめかた
<!-- en: 09950ed4a848 -->

**1. サービスをつなぐ。** `kurama` を実行し、AWS などの接続先を選んで Enter を押します。設定ファイルに書き込む内容は、書き込む前に表示します。AWS のロールで Enter を押す前に、手順 2 を済ませてください。先に API を呼び出してもかまいません。その場でトークンを尋ねます。

```sh
kurama api github /user
```

macOS では、トークンをログインキーチェーンに保存します。1Password、AWS Secrets Manager、Parameter Store にすでにあるなら、代わりに `op://Private/GitHub/token` のような[参照](docs/guide/configuration.ja.md#シークレットの参照)を使えます。

Linux でも参照を使ってください。[デスクトップのキーリング](docs/guide/install.ja.md#動作環境)は、エージェントからは読めません。

**2. シェルで AWS のロールを切り替えるなら、シェルを設定する。** `~/.zshrc` に次の行を追加します（Bash では `~/.bashrc` に `kurama init bash`）。追加しないと、`kurama env` を実行したときや、ロールで Enter を押したときに、認証情報が画面に表示されます。

```sh
eval "$(kurama init zsh)"
```

**3. エージェントに使い方を教える。** Claude Code に、Kurama のスキルと、つないだ API のうち OpenAPI の定義があるもののスキルを追加します。

```sh
kurama agent install
```

Codex などでは、最初に `kurama agent` を実行するよう `AGENTS.md` に書いてください。

**4. 頼む。** たとえば「自分に割り当てられた GitHub の issue を一覧にして」「orders.csv で 8 月に発送した注文は何件？」のように頼めます。

アカウントなしで試すなら、手元の CSV に問い合わせてみてください: `kurama data orders.csv --query 'SELECT * FROM orders LIMIT 5'`

## エージェントが実行したときの制限
<!-- en: fd0f3cbe69f4 -->

<p align="center">
  <img src="docs/assets/kurama-request.ja.webp" alt="エージェントは kurama api github /user --jq .login を実行し、akari を受け取る。手元のマシンで動く Kurama は、エージェントの制限を確認し、鍵を読み出し、鍵を付けて送り、応答を絞り込み、呼び出しをログに残す。GitHub にはトークンの付いたリクエストが届く。" width="100%">
</p>

Claude Code と Codex からの実行は自動で判別し、次の制限をかけます。ほかのエージェントでは、そのエージェントの設定で `KURAMA_AGENT=1` を指定してください。指定しないと、人の操作として扱います。

- **`kurama api` は、GET と HEAD 以外を拒否し、** 人に確認するようエージェントに返します。チャットで許可すると、エージェントが `--confirm` を付けて実行し直します。GraphQL は読み取りも POST なので、Linear などは[設定で許可](docs/guide/agents.ja.md#エージェント向けのガードレールagent)しておきます。
- **`kurama exec` は、AWS のロールを読み取り専用にして実行します。** `ReadOnlyAccess` ポリシーを付けます。SSO（IAM Identity Center）のプロファイルと IAM ユーザーは権限を絞れないので拒否します。許可すると、本来の権限で動きます。
- **`kurama db` は読み取り専用です。** 書き込むには、設定の `allow_write = true` と、呼び出しごとの `--confirm` が必要です。
- **人の操作が必要なときは、終了コード 3 で止まり、** 実行してほしいコマンドを表示します。
- **呼び出しを監査ログに記録します。** 対象は `api`、`exec`、`env`、`token`、`db`、`data`、`s3` で、秘密の値、ヘッダー、本文は記録しません。`kurama audit --watch` で見られます。

この制限は、うっかりミスを防ぐためのものです。エージェントが意図して回避することは防げません。**絶対にさせたくない操作は、渡すトークンやロールの権限で禁止してください。**

- `--confirm` を付けるのは、エージェント自身です。
- `kurama exec`、`env`、`token` は認証情報を渡すコマンドで、実行したエージェントも読めます。貼り付けて登録した鍵だけは、`env` と `token` でエージェントに表示しません。
- 応答に機密が含まれることもあります。`--jq` で必要な項目だけを取り出してください。

ターミナルで動かないアシスタントも、[MCP サーバー](docs/guide/mcp.ja.md)を通して同じ API とデータを使えます。

## ガイド
<!-- en: 72ae9c8394d8 -->

| ページ | 内容 |
| --- | --- |
| [インストール](docs/guide/install.ja.md) | Homebrew、インストールスクリプト、ソースからのビルド、シェルの設定、Linux、アップデート |
| [コマンド](docs/guide/usage.ja.md) | シェル、AWS、API、設定のコマンド例、終了コード |
| [ターミナル画面](docs/guide/tui.ja.md) | ホーム画面、AWS とプロバイダーの接続、キー操作 |
| [設定](docs/guide/configuration.ja.md) | `config.toml` と、シークレットの取得元 |
| [AWS のセッション](docs/guide/aws.ja.md) | MFA、セッションの有効期間、STS 用のプロキシ |
| [API と OAuth](docs/guide/api.ja.md) · [OpenAPI エクスプローラー](docs/guide/openapi.ja.md) | トークンの取得元、リクエスト、SigV4、オペレーション |
| [ファイルと S3](docs/guide/data.ja.md) · [データベース](docs/guide/databases.ja.md) | ファイルやバケットへの SQL、データベース接続 |
| [コーディングエージェント](docs/guide/agents.ja.md) · [MCP サーバー](docs/guide/mcp.ja.md) | スキル、制限、監査ログ、リモートクライアント |

`kurama agent` は、インストール済みのバージョンに合ったエージェント向けガイドを、オフラインで表示します。

## 開発
<!-- en: 209ad15c5674 -->

<p align="center">
  <a href="https://github.com/ynishimura/kurama/actions/workflows/pr.yml"><img src="https://img.shields.io/github/actions/workflow/status/ynishimura/kurama/pr.yml?branch=main&amp;label=PR%20checks&amp;style=flat-square&amp;logo=githubactions&amp;logoColor=38a1db&amp;labelColor=222d3d&amp;color=384557" alt="main の PR チェック"></a>
  <a href="https://www.bestpractices.dev/projects/15111"><img src="https://img.shields.io/cii/level/15111?style=flat-square&amp;label=OpenSSF%20Best%20Practices&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Best Practices: passing"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.95.0%2B-384557?style=flat-square&amp;logo=rust&amp;logoColor=38a1db&amp;labelColor=222d3d" alt="Rust 1.95.0 以降"></a>
</p>

```sh
mise trust && mise run setup      # tools and Git hooks, once
cargo xtask map                   # where each feature lives and how it is verified
cargo xtask branch-check          # the gate before a pull request
```

クローンからプルリクエストまでの流れは [CONTRIBUTING.md](CONTRIBUTING.md)、ビルド、テスト、キーチェーンのプロンプトは[セットアップガイド](docs/development/setup.md)にあります。コーディングエージェントの入口は [AGENTS.md](AGENTS.md) です。脆弱性は [SECURITY.md](SECURITY.md) の手順で非公開で報告してください。これから目指すことは [vision](VISION.md)、[principles](PRINCIPLES.md)、[roadmap](ROADMAP.md) に書いています。

## 名前とライセンス
<!-- en: 221544723628 -->

**Kurama（鞍馬）** は京都の北にある山の名前です。コマンドは小文字の `kurama` です。[MIT License](LICENSE) で公開しています。ビルドに含まれるものとそのライセンスは [licenses.md](docs/development/licenses.md) にあります。[awsume](https://awsu.me/) に着想を得て、[Ratatui](https://github.com/ratatui/ratatui)、[DuckDB](https://duckdb.org)、[AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust) で作っています。
