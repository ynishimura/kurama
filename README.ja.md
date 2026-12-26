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
    <img src="docs/assets/kurama-tour.ja.webp" width="100%" alt="ターミナルで動く kurama。AWS のロール、API、データベース、CSV が並ぶ一覧から Ctrl K でデータベースを開き、GitHub API を検索して呼び出し、CSV を SQL で集計して棒グラフにするまで。">
  </picture>
</a>

*実際の kurama の画面を、架空のアカウントとデータで記録したものです。[サイトでは 1 手ずつ動かせます](https://ynishimura.github.io/kurama/?lang=ja#watch)。*

## できること
<!-- en: ae4b6fda7cb2 -->

| やりたいこと | コマンド | 詳しく |
| --- | --- | --- |
| 使えるものと、いま使えるかどうかを一覧する | `kurama` | [ターミナル画面](docs/guide/tui.ja.md) |
| AWS のロールでコマンドを実行する | `kurama exec dev -- aws s3 ls` | [コマンド](docs/guide/usage.ja.md) |
| いまのシェルのロールを切り替える | `kurama env dev` | [シェルの設定](docs/guide/install.ja.md) |
| ロールで AWS コンソールを開く | `kurama console dev` | [AWS コンソール](docs/guide/usage.ja.md#aws-コンソール) |
| API を呼び出し、応答から 1 項目だけ取り出す | `kurama api github /user --jq .login` | [API と OAuth](docs/guide/api.ja.md) |
| API の操作を探し、フォームに入力して送信する | `kurama api github` | [OpenAPI エクスプローラー](docs/guide/openapi.ja.md) |
| CSV、JSONL、Parquet を SQL で調べる（S3 上でも） | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [ファイルと S3](docs/guide/data.ja.md) |
| PostgreSQL、MySQL、Aurora DSQL、SQLite の中を見る | `kurama db app` | [データベース](docs/guide/databases.ja.md) |
| エージェントが何をしたかを見る | `kurama audit --watch` | [監査ログ](docs/guide/agents.ja.md#監査ログkurama-audit) |

`dev` と `app` は自分の設定にある名前に置き換えてください。`kurama status` で一覧できます。GitHub、Google Sheets / Docs / Drive、Slack、Linear、Jira、Zendesk、Backlog、Contentful、OpenAI、ElevenLabs、Fireworks は設定が付属しています。ほかの API も数行で追加でき、OpenAPI の定義か GraphQL があればさらに便利です。

## 1 分ではじめる
<!-- en: 1f0fcda1a2d7 -->

**1. つなぐ。** `kurama` を開き、AWS かプロバイダーを選んで Enter を押します。必要なことを一度だけ尋ね、書き込む内容を見せてから書き込みます。先に API を呼び出しても、その場で尋ねます。

```sh
kurama api github /user
```

トークンはログインキーチェーンに保存します。1Password、AWS Secrets Manager、Parameter Store にすでにあるなら、代わりに[参照](docs/guide/configuration.ja.md#シークレットの参照)を渡せます。

**2. エージェントに教える。** Kurama のコマンドと、つないだ API の使い方を Claude Code に覚えさせます。

```sh
kurama agent install
```

**3. 普段の言葉で頼む。** 「自分に割り当てられた GitHub の issue を一覧にして」「昨夜の取り込みが失敗した理由を調べて」「8 月に発送した注文は何件？」

エージェントやアカウントがなくても、ファイルならすぐに試せます: `kurama data orders.csv --query 'SELECT * FROM orders LIMIT 5'`

## 鍵は、門の内側に
<!-- en: 933124f75534 -->

<p align="center">
  <img src="docs/assets/kurama-gate.ja.webp" alt="エージェントは kurama api github /user --jq .login を実行し、akari という答えだけを見る。鳥居の中の狐として描いた Kurama が、鍵、エージェント向けの決まり、呼び出しの記録を預かる。GitHub には、いつもどおりの認証済みリクエストが届く。" width="100%">
</p>

Kurama は、Claude Code や Codex などのエージェントから実行されたことを見分け、設定なしで制限を強めます。

- **`kurama api` が送れるのは GET と HEAD だけ。** ほかのメソッドは止め、あなたに確認するようエージェントに伝えます。
- **`kurama exec` は AWS のロールを読み取り専用に。** セッションに `ReadOnlyAccess` ポリシーを付けます。
- **`kurama db` が書き込みを確定するのは、人が確認したあとだけ。**
- **返事を待って止まり続けることはありません。** 人の操作が必要なら終了コード 3 で終わり、実行してほしいコマンドを示します。
- **すべての呼び出しを監査ログに。** 秘密の値、ヘッダー、本文は記録しません。

この決まりが防ぐのは、うっかりです。[内容は変更できます](docs/guide/agents.ja.md#エージェント向けのガードレールagent)。確実に止めたい操作は、エージェントに渡すトークンやロールの権限で絞ってください。また、応答そのものに機密が含まれることもあるので、`--jq` で必要な項目だけを選んでください。`kurama exec` で起動したコマンドは渡された認証情報を読めるので、信頼できるプログラムだけに使ってください。

ターミナルの外にいるアシスタントは、[MCP サーバー](docs/guide/mcp.ja.md)を通して同じ API とデータを使えます。

## ガイド
<!-- en: de99c8d108dc -->

| ページ | 内容 |
| --- | --- |
| [インストール](docs/guide/install.ja.md) | Homebrew、インストールスクリプト、ソースからのビルド、シェルの設定、Linux、アップデート |
| [コマンド](docs/guide/usage.ja.md) | すべてのコマンドの例、終了コード |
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
