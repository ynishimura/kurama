<!-- en: 76ef0882d09a -->
<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/?lang=ja"><img src="docs/assets/kurama-cover.ja.webp" alt="Kurama 鞍馬: 鍵は渡さず、使わせる。赤い月の下、山の尾根に立つ白い狐。" width="100%"></a>
</h1>

<p align="center">
  <strong>AWS のロール、API、データベース、ファイルを、ひとつのコマンドで。あなたにも、エージェントにも。</strong><br>
  サインインは Kurama が引き受けるので、鍵をチャットに貼る必要はありません。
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
  <a href="https://ynishimura.github.io/kurama/commands.html">コマンド一覧</a> ·
  <a href="CHANGELOG.md">変更履歴</a>
</p>

```sh
brew install ynishimura/tap/kurama
kurama
```

<a href="https://ynishimura.github.io/kurama/?lang=ja#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.ja.webp">
    <img src="docs/assets/kurama-tour.ja.webp" width="100%" alt="ターミナルで動く kurama。AWS のロール、API、データベース、CSV が並ぶ一覧から Ctrl K でデータベースを開き、GitHub API を検索して呼び出し、CSV に SQL で問い合わせ、結果を棒グラフにするまで。">
  </picture>
</a>

*実際の kurama の画面を、架空のアカウントとデータで記録したものです。[サイトでは 1 手ずつ動かせます](https://ynishimura.github.io/kurama/?lang=ja#watch)。*

## できること
<!-- en: 162f76978540 -->

| やりたいこと | コマンド | 詳しく |
| --- | --- | --- |
| 使えるものを一覧し、いま使えるかを確かめる | `kurama` | [ターミナル画面](docs/guide/tui.ja.md) |
| AWS のロールでコマンドを実行する | `kurama exec dev -- aws s3 ls` | [コマンド](docs/guide/usage.ja.md) |
| いまのシェルのロールを切り替える | `kurama env dev` | [シェルの設定](docs/guide/install.ja.md) |
| ロールで AWS コンソールを開く | `kurama console dev` | [AWS コンソール](docs/guide/usage.ja.md#aws-コンソール) |
| API を呼び出し、応答から 1 項目だけ取り出す | `kurama api github /user --jq .login` | [API と OAuth](docs/guide/api.ja.md) |
| API の操作を探し、フォームに入力して送信する | `kurama api github` | [OpenAPI エクスプローラー](docs/guide/openapi.ja.md) |
| CSV、JSONL、Parquet を SQL で調べる（S3 上でも） | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [ファイルと S3](docs/guide/data.ja.md) |
| PostgreSQL、MySQL、Aurora DSQL、SQLite の中を見る | `kurama db app` | [データベース](docs/guide/databases.ja.md) |
| エージェントが何をしたかを見る | `kurama audit --watch` | [監査ログ](docs/guide/agents.ja.md#監査ログkurama-audit) |

`dev` と `app` は自分の設定にある名前に置き換えてください。`kurama status` で一覧できます（データベースは `--kind db`）。

GitHub、Google Sheets / Docs / Drive、Slack、Linear、Jira、Zendesk、Backlog、Contentful、OpenAI、ElevenLabs、Fireworks は設定が付属しています。ほかの API も、鍵、OAuth 2.0、AWS 署名のどれかで呼べるものなら数行で追加できます。OpenAPI の定義か GraphQL があればさらに便利です。

## 1 分ではじめる
<!-- en: 62aa4c42976f -->

**1. つなぐ。** `kurama` を開き、AWS かプロバイダーを選んで Enter を押します。必要なことを尋ね、書き込む内容を見せてから書き込みます。先に API を呼び出しても、その場でトークンを尋ねます。

```sh
kurama api github /user
```

macOS では、トークンをログインキーチェーンに保存します。1Password、AWS Secrets Manager、Parameter Store にすでにあるなら、代わりに[参照](docs/guide/configuration.ja.md#シークレットの参照)を渡せます。Linux のエージェントは[デスクトップのキーリング](docs/guide/install.ja.md#動作環境)を読めないので、この場合も参照を使ってください。

いまのシェルでロールを切り替えるには、`~/.zshrc` に `eval "$(kurama init zsh)"` を追加します（Bash は `kurama init bash`）。追加していないと、`kurama env` やロールでの Enter は認証情報を画面に表示します。

**2. エージェントに教える。** Kurama のコマンドと、つないだ API のうち定義のあるものの使い方を Claude Code に覚えさせます。

```sh
kurama agent install
```

Codex などには、最初に `kurama agent` を実行するよう `AGENTS.md` に書いておきます。

**3. 普段の言葉で頼む。** 「自分に割り当てられた GitHub の issue を一覧にして」「昨夜の取り込みが失敗した理由を調べて」「8 月に発送した注文は何件？」

エージェントやアカウントがなくても、ファイルならすぐに試せます: `kurama data orders.csv --query 'SELECT * FROM orders LIMIT 5'`

## 鍵は、門の内側に
<!-- en: 52a107f59d07 -->

<p align="center">
  <img src="docs/assets/kurama-gate.ja.webp" alt="エージェントは kurama api github /user --jq .login を実行し、akari という答えだけを見る。鳥居の中の狐として描いた Kurama が、鍵、エージェント向けの決まり、呼び出しの記録を預かる。GitHub には、いつもどおりの認証済みリクエストが届く。" width="100%">
</p>

Kurama は、Claude Code と Codex から実行されたことを設定なしで見分け、制限を強めます。ほかのエージェントでは、そのエージェントの設定で `KURAMA_AGENT=1` を指定してください。指定するまでは、人の操作として扱います。

- **`kurama api` が送れるのは GET と HEAD だけ。** ほかのメソッドは止め、あなたに確認するようエージェントに伝えます。GraphQL は読み取りも POST なので、Linear などの API には[許可の設定](docs/guide/agents.ja.md#エージェント向けのガードレールagent)が必要です。
- **`kurama exec` は AWS のロールを読み取り専用に。** `ReadOnlyAccess` ポリシーを付けて実行します。IAM Identity Center のプロファイルと IAM ユーザーは権限を絞れないので、あなたが認めるまで拒否します。
- **`kurama db` は読み取りだけ。** 書き込むには、データベースの設定に `allow_write = true`、呼び出しに `--confirm` が必要です。
- **人の操作が必要なら、そこで終わります。** 終了コードは 3 で、実行してほしいコマンドを示します。
- **呼び出しは監査ログに。** 対象は `api`、`exec`、`env`、`token`、`db`、`data`、`s3` で、秘密の値、ヘッダー、本文は記録しません。

この決まりが防ぐのは、うっかりミスです。意図して回避しようとするエージェントは止められません。`--confirm` を付けるのは、了承を得たエージェント自身です。`kurama exec` で起動したコマンドは渡された認証情報を読めますし、`kurama token` は、貼り付けたものを除き、トークンを表示します。確実に止めたい操作は、渡すトークンやロールの権限で絞ってください。応答に機密が含まれることもあるので、`--jq` で必要な項目だけを取り出してください。

ターミナルで動かないアシスタントも、[MCP サーバー](docs/guide/mcp.ja.md)を通して同じ API とデータを使えます。

## ガイド
<!-- en: b1e9e96eba86 -->

| ページ | 内容 |
| --- | --- |
| [インストール](docs/guide/install.ja.md) | Homebrew、インストールスクリプト、ソースからのビルド、シェルの設定、Linux、アップデート |
| [コマンド](docs/guide/usage.ja.md) | シェル、AWS、API、設定のコマンド例、終了コード |
| [ターミナル画面](docs/guide/tui.ja.md) | ホーム画面、AWS とプロバイダーの接続、キー操作 |
| [設定](docs/guide/configuration.ja.md) | `config.toml` と、シークレットの取得元 |
| [AWS のセッション](docs/guide/aws.ja.md) | MFA、セッションの有効期間、STS 用のプロキシ |
| [API と OAuth](docs/guide/api.ja.md) · [OpenAPI エクスプローラー](docs/guide/openapi.ja.md) | トークンの取得元、リクエスト、SigV4、オペレーション |
| [ファイルと S3](docs/guide/data.ja.md) · [データベース](docs/guide/databases.ja.md) | ファイルやバケットへの SQL、データベース接続 |
| [コーディングエージェント](docs/guide/agents.ja.md) · [MCP サーバー](docs/guide/mcp.ja.md) | スキル、決まり、監査ログ、リモートクライアント |

`kurama agent` は、手元のバージョンのエージェント向けガイドをネットワークなしで表示します。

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
