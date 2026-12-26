<!-- en: 6f230cee5114 -->
<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/?lang=ja"><img src="docs/assets/kurama-cover.ja.webp" alt="Kurama 鞍馬: エージェントに、鍵は渡さず使わせる。赤い月の下、山の尾根に立つ白い狐。" width="100%"></a>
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
```

<a href="https://ynishimura.github.io/kurama/?lang=ja#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.ja.webp">
    <img src="docs/assets/kurama-tour.ja.webp" width="100%" alt="kurama の画面の記録。エージェントが GitHub の issue を一覧にして CSV を集計し、人の許可を得て issue を閉じ、リポジトリの削除は断られる。続いて GitHub API を検索して呼び出し、CSV に SQL で問い合わせて結果を棒グラフにする。">
  </picture>
</a>

*実際の kurama の画面を、架空のアカウントとデータで記録したものです。[サイトでは 1 手ずつ動かせます](https://ynishimura.github.io/kurama/?lang=ja#watch)。*

## 何が便利か
<!-- en: 9b943752b51a -->

- **`kurama api` と `kurama db` では、エージェントに鍵が渡りません。** 鍵の読み出しからリクエストの送信まで Kurama が行い、応答だけを返します。AWS CLI などを動かす `kurama exec` は、`aws-vault exec` や `op run` と同じく、起動したコマンドに認証情報を渡します。
- **書き込みには Touch ID での許可が必要です。** エージェントが何を送ろうとしているかを macOS が表示し、あなたが指紋かパスワードで許可したときだけ実行します。Claude Code で `gh` をまとめて許可すると、書き込みも確認なしで通ります。`kurama` なら、まとめて許可しても、書き込みのたびに確認が入ります。
- **いろいろなサービスを 1 つの CLI で使えます。** GitHub や Slack の API、PostgreSQL、S3 上のファイルなどに対応しています。エージェントが何を呼び出したかは、`kurama audit` で見られます。

Kurama は手元のマシンで動きます。Kurama 自身のサーバーはなく、利用状況も送信しません。

## はじめかた
<!-- en: 124e0983a0f3 -->

**1. API を呼び出す。** 初回は、GitHub のトークンを作るページを表示し、トークンを尋ねます。macOS では、トークンをログインキーチェーンに保存します。トークンが 1Password や AWS にあるなら、設定に `op://Private/GitHub/token` のような[参照](docs/guide/configuration.ja.md#シークレットの参照)を書けば使えます。Linux では、エージェントがデスクトップのキーリングを読めないので、この方法を使ってください。

```sh
kurama api github /user
```

ほかのサービスをつなぐには、`kurama` を実行して一覧から選びます。`~/.aws/config` のプロファイルは、はじめから一覧に出ます。

> [!IMPORTANT]
> この一覧で AWS のロールを選んで Enter を押すと、いまのシェルがそのロールに切り替わります（`kurama env` も同じです）。使う前に、zsh では `eval "$(kurama init zsh)"` を `~/.zshrc` に、Bash では `eval "$(kurama init bash)"` を `~/.bashrc` に追加してください。追加しないと、シェルは切り替わらず、認証情報が画面に表示されます。

**2. エージェントに使い方を教える。** 次のコマンドで、Claude Code にスキルを追加します。Codex では、`AGENTS.md` に「kurama を使う前に `kurama agent` を実行し、表示される使い方を読む」と書いてください。

```sh
kurama agent install
```

**3. 頼む。** たとえば「自分に割り当てられた GitHub の issue を一覧にして」と頼みます。

## できること
<!-- en: e518b5849a97 -->

| やりたいこと | コマンド |
| --- | --- |
| 使えるものを一覧にし、いま使えるかを確かめる | [`kurama`](docs/guide/tui.ja.md) |
| API を呼び出し、応答から 1 項目だけ取り出す | [`kurama api github /user --jq .login`](docs/guide/api.ja.md) |
| API の操作を探し、フォームに入力して送信する | [`kurama api github`](docs/guide/openapi.ja.md) |
| AWS のロールでコマンドを実行する | [`kurama exec dev -- aws s3 ls`](docs/guide/usage.ja.md) |
| いまのシェルの AWS のロールを切り替える | [`kurama env dev`](docs/guide/install.ja.md) |
| ロールで AWS コンソールを開く | [`kurama console dev`](docs/guide/usage.ja.md#aws-コンソール) |
| CSV、JSONL、Parquet を SQL で調べる（S3 上でも） | [`kurama data orders.csv --query 'SELECT count(*) FROM orders'`](docs/guide/data.ja.md) |
| PostgreSQL、MySQL、Aurora DSQL、SQLite の中を見る | [`kurama db app`](docs/guide/databases.ja.md) |
| エージェントが何をしたかを見る | [`kurama audit --watch`](docs/guide/agents.ja.md#監査ログkurama-audit) |

`dev` は AWS のプロファイル、`app` は設定に書いたデータベースの名前の例です。

**すぐにつなげるサービス:** GitHub、Google Sheets / Docs / Drive、Slack、Linear、Jira、Zendesk、Backlog、Contentful、OpenAI、ElevenLabs、Fireworks。ほかの API も、鍵、OAuth 2.0、AWS 署名のどれかで呼び出せるものなら、[数行の設定](docs/guide/configuration.ja.md)で追加できます。

## エージェントにできること
<!-- en: db81e8f1b108 -->

<p align="center">
  <img src="docs/assets/kurama-request.ja.webp" alt="エージェントは kurama api github /user --jq .login を実行し、akari を受け取る。手元のマシンで動く Kurama は、エージェントの制限を確認し、鍵を読み出し、鍵を付けて送り、応答を絞り込み、呼び出しをログに残す。GitHub にはトークンの付いたリクエストが届く。" width="100%">
</p>

Kurama は、Claude Code と Codex からの実行を自動で判別し、できることを制限します。設定は要りません。

| コマンド | 確認なしでできること | Touch ID で許可するとできること |
| --- | --- | --- |
| `kurama api` | GET と HEAD | ほかのメソッド |
| `kurama db` | 読み取り | 書き込み（設定で許可したデータベースだけ） |
| `kurama exec`、`kurama env`（AssumeRole で使うロール） | 読み取り | ロール本来の権限で実行 |
| `kurama exec`、`kurama env`（SSO のプロファイル、IAM ユーザー） | なし（読み取り専用に絞れないため） | 本来の権限で実行 |
| `kurama console` | 読み取り（`--readonly` を付けたとき） | ロール本来の権限で開く |

右の列の操作では、エージェントが何をしようとしているかを macOS が表示し、Touch ID かログインパスワードを求めます。エージェントが代わりに答えることはできません。1 回の許可で通るのは 1 回の呼び出しだけです。断ったとき、60 秒以内に答えなかったとき、Mac の前にいないとき（画面のロック中、SSH）は拒否します。Linux と MCP サーバー経由では、常に拒否します。

Kurama を避けようとするプログラムは、この確認では止められません。あなたのユーザーで動いているので、Kurama の設定ファイルを直接書き換えたり、別の設定ファイルを使わせたり、エージェントであることを隠したりできるからです。**絶対にさせたくない操作は、渡すトークンやロールの権限で禁止してください。**

`kurama exec`（コマンドに渡す）、`kurama env`（シェルに設定する）、`kurama token`（トークンを表示する）は認証情報を渡すコマンドなので、エージェントが実行すれば、エージェントもその値を読めます。`kurama exec github -- <コマンド>` のように API のトークンも渡せますが、トークンの権限は絞られません。なお、Kurama に貼り付けて登録した鍵は、`env` と `token` ではエージェントに表示しません。

Linear のような GraphQL の API は、読み取りも書き込みも POST で送るので、毎回確認が入ります。[設定で POST を許可](docs/guide/agents.ja.md#エージェント向けのガードレールagent)すれば確認を省けますが、書き込みも確認なしで通るようになります。

すべての制限と変更のしかた、Claude Code と Codex 以外のエージェントの設定は、[コーディングエージェント](docs/guide/agents.ja.md)にあります。ターミナルで動かないアシスタントは、[MCP サーバー](docs/guide/mcp.ja.md)を通して使えます。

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
<!-- en: ccf77d1c14c3 -->

<p align="center">
  <a href="https://github.com/ynishimura/kurama/actions/workflows/pr.yml"><img src="https://img.shields.io/github/actions/workflow/status/ynishimura/kurama/pr.yml?branch=main&amp;label=PR%20checks&amp;style=flat-square&amp;logo=githubactions&amp;logoColor=38a1db&amp;labelColor=222d3d&amp;color=384557" alt="main の PR チェック"></a>
  <a href="https://www.bestpractices.dev/projects/15111"><img src="https://img.shields.io/cii/level/15111?style=flat-square&amp;label=OpenSSF%20Best%20Practices&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Best Practices: passing"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.95.0%2B-384557?style=flat-square&amp;logo=rust&amp;logoColor=38a1db&amp;labelColor=222d3d" alt="Rust 1.95.0 以降"></a>
</p>

クローンからプルリクエストまでの流れは [CONTRIBUTING.md](CONTRIBUTING.md)、ビルド、テスト、キーチェーンのプロンプトは[セットアップガイド](docs/development/setup.md)にあります。コーディングエージェントの入口は [AGENTS.md](AGENTS.md) です。脆弱性は [SECURITY.md](SECURITY.md) の手順で非公開で報告してください。これから目指すことは [vision](VISION.md)、[principles](PRINCIPLES.md)、[roadmap](ROADMAP.md) に書いています。

## 名前とライセンス
<!-- en: 221544723628 -->

**Kurama（鞍馬）** は京都の北にある山の名前です。コマンドは小文字の `kurama` です。[MIT License](LICENSE) で公開しています。ビルドに含まれるものとそのライセンスは [licenses.md](docs/development/licenses.md) にあります。[awsume](https://awsu.me/) に着想を得て、[Ratatui](https://github.com/ratatui/ratatui)、[DuckDB](https://duckdb.org)、[AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust) で作っています。
