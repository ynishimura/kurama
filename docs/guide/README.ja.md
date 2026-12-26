# ガイド
<!-- en: 35b3f572ba41 -->

[Kurama](../../README.ja.md) · [English](README.md)

はじめての方は、[インストール](install.ja.md)して `kurama` を開き、つなぐ相手を選んでください。[サイトの画面](https://ynishimura.github.io/kurama/?lang=ja#watch)で雰囲気をつかめます。

| ページ | こんなときに |
| --- | --- |
| [インストール](install.ja.md) | インストールやアップデート、シェルとタブ補完の設定、最初の切り替え、Linux での利用、アンインストール |
| [コマンド](usage.ja.md) | 例からコマンドを探す、`env` と `exec` が設定する変数を知る、終了コードを読む |
| [ターミナル画面](tui.ja.md) | ファイルを編集せずに AWS やプロバイダーをつなぐ、キー操作を調べる |
| [設定](configuration.ja.md) | `config.toml` を書く、鍵を 1Password、AWS、キーチェーンから取得する |
| [AWS のセッション](aws.ja.md) | MFA コードとセッションのしくみを知る、STS をプロキシ経由にする |
| [API と OAuth](api.ja.md) | OAuth ソースを追加する、API を呼び出す、AWS の API へのリクエストに署名する |
| [OpenAPI エクスプローラー](openapi.ja.md) | API の操作を一覧して呼び出す、Skill にする |
| [ファイルと S3](data.ja.md) | CSV、JSONL、Parquet、SQLite のファイルを SQL で調べる、バケットを見る |
| [データベース](databases.ja.md) | PostgreSQL、MySQL、Aurora DSQL、SQLite につなぐ（SSM 経由も） |
| [コーディングエージェント](agents.ja.md) | エージェントにコマンドを教える、許可する操作を変える、監査ログを読む |
| [MCP サーバー](mcp.ja.md) | 同じ API とデータを、手元やリモートの MCP クライアントから使う |

すべてのコマンドとオプションは、[コマンド一覧](https://ynishimura.github.io/kurama/commands.html)と `kurama <command> --help` にあります。エージェント向けには[専用のガイド](../agents/kurama/start.md)があり、`kurama agent` で表示できます。
