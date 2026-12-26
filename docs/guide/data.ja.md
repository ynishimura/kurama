# ファイルと S3
<!-- en: 869fb44203c9 -->

[ガイド](README.ja.md) · [English](data.md)

## ファイルの分析
<!-- en: 51607856b0e8 -->

<p align="center">
  <img src="../assets/kurama-chart.webp" alt="orders.csv を開いたデータエクスプローラー。SQL の結果である 5 人の顧客と金額を棒グラフで表示" width="100%">
</p>

`kurama data` は、ローカルまたは S3 上の CSV、JSONL/NDJSON（gzip を含む）、Parquet のファイルと、ローカルの SQLite ファイルを、組み込みの DuckDB でクエリします。スキーマの確認、行のプレビュー、列の要約、JOIN を含む読み取り専用 SQL の実行、ローカルの CSV や Parquet への結果のエクスポートができます。S3 へのアクセスには既存の AWS プロファイルを使い、kurama のほかの機能と同じ AssumeRole の流れを通ります。DuckDB の CLI や拡張機能をインストールする必要はありません。

```bash
kurama data ./events.jsonl
kurama data 'https://my-bucket.s3.amazonaws.com/orders.parquet' --aws-profile ops
kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --jq '.rows'
kurama data --from ./orders.csv --describe data --json
kurama data events.csv shop.db --query 'SELECT c.name, count(*) AS n FROM events e JOIN shop.customers c ON c.id = e.customer_id WHERE e.kind = $$error$$ GROUP BY c.name ORDER BY n DESC LIMIT 3'
kurama data --from ./events.jsonl --query 'SELECT count(*) FROM data' --json
kurama data --from './orders/*.parquet' --query 'SELECT sum(amount) FROM data' --json
kurama data --from 's3://my-bucket/orders.parquet' --aws-profile ops --region ap-northeast-1 --preview data --json
kurama data --from ./orders.csv --query 'SELECT * FROM data' --export ./orders.parquet
kurama agent data --json
```

1 つのファイルはテーブル `data` であり、ファイル自身の名前でも同じテーブルとして読めます。`events.jsonl` なら `FROM events`、`order.2026-08.csv` なら `FROM "order.2026-08"` です。`--tables` は両方の名前を一覧にします。`./orders/*.parquet` のような複数のファイルは、テーブル `data` だけになります。

入力を複数書くと、JOIN できます。このときの各ファイルは、ファイル自身の名前のテーブルだけになります。SQLite ファイル（`.db`、`.sqlite`、`.sqlite3`）のテーブルは、ファイル名を前に付けて指定します。`shop.db` なら `shop.customers` で、入力が 1 つだけのときも同じです。kurama は、リクエストが指定したテーブルの行だけを 1 つの読み取りトランザクションで DuckDB のセッションにコピーし、元のファイルは変更しません。WAL モードのファイルには、その間もほかのプログラムが書き込めます。SQLite の既定であるロールバックジャーナルのファイルでは、書き込みはコピーが終わるまで待たされ、書き込む側の待ち時間の設定がそれより短いと `database is locked` で失敗します。PostgreSQL と MySQL のデータベースには [`kurama db`](databases.ja.md) を使います。

SQLite の型は、列ではなく値ごとに決まります。整数だけの列は BIGINT、数値だけの列は DOUBLE、文字列だけの列は VARCHAR になります。複数の型の値が入っている列は文字列として読み、結果にその旨を示します（`meta.sources` の各ソースの `mixed_columns`）。日付は、ファイルに入っている文字列のままです。

```text
# shop.orders.amount holds values of several types and is read as text. TRY_CAST makes it a number, and NULL of what is none.
```

JSON の数値は、どれだけ長くてもすべての桁を保った数値です。そのため `--jq '[.rows[] | select(.[1] > 500)]'` は値の大小で比較します。フィルターの中では、小数部のある数値は約 15 桁までで比較されるため、それより長いものは SQL の中で比較してください。JSON に対応する数値がない `NaN` と無限大は文字列です。リストや構造体はその JSON を文字列にしたもので、`fromjson` で中の値を取り出せます。

S3 のオブジェクトはバケット自身のリージョンで読みます。AWS プロファイルにそのリージョンを書いておく必要はなく、`--region` で固定することもできます。AssumeRole はプロファイルのリージョンで実行します。

名前付きの `[data.*]` ワークスペースで複数のソースを結合できます。`status --kind data --json` は、接続せずにワークスペースを一覧表示します。コマンドラインで指定した入力は、既定でプレビューされます。テーブルが 1 つだけなら、`--describe`、`--preview`、`--summary` にテーブル名は要りません。`--type` や `--delimiter` のような CSV 用のオプションは、1 つの CSV のためのものです。CSV が複数あるときは、ワークスペースでそれぞれに指定します。`--jq` は結果を 1 件 1 行で出し（`.rows[] | @tsv` など）、失敗時の終了コードはそのまま保ちます。

結果には行数とバイト数の上限が明示されており、切り詰められた結果は終了コード 1 で終わります。Parquet では、`--describe` で行グループ、各列の圧縮後サイズ、min/max 統計の有無も表示するので、クエリを書く前に重い列を見つけられます。入力バイト数の上限は、オペレーションが最初から最後まで読む量だけを制限します。そのため、上限より大きいオブジェクトでもメタデータの読み取りは拒否されません。SQLite ファイルは、どのテーブルを読むかにかかわらず、ファイル全体のサイズで数えます。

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

操作はデータベースエクスプローラーと同じです。Enter でソースの列、`p` で先頭の行を表示し、`s` で読み取り専用の SELECT を 1 つ入力して Enter で実行します。`a` でテーブルとカラムの名前と型を付けた質問を AI 向けにコピーし、答えを貼り付けるとそれが文になります（[ターミナル画面](tui.ja.md) を参照）。`/` は結果の列を名前の一部で探し、`n` で次の列に移ります。`v` で画面にある行をグラフに、もう一度押すと列ごとの要約にします。ソースは読み直しません。`y` でセル、`Y` で行、`c` で表示中の内容を出力する `kurama data` コマンドをコピーします。実行できない文は入力したまま残り、その下に理由が出て、カーソルが間違いのある位置に移ります。`Esc` で実行中のスキャンを止めます。どのリクエストにもコマンドラインと同じ上限があり、上限で切り詰めた結果にはその旨が出ます。

ホーム画面では Data の行で Enter を押すとエクスプローラーが開きます。S3 エクスプローラーでは、`d` でオブジェクトを開くリクエストを表示します。詳しくは [configuration, limits and verification](../development/data.md) を参照してください。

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
