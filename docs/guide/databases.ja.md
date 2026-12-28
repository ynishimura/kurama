# データベース
<!-- en: 2028a6a2da91 -->

[ガイド](README.ja.md) · [English](databases.md)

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
- `a`（文を入力中なら `Ctrl-G`）で、文を AI に書いてもらえます。Ollama のモデル、Claude Code、Codex に直接尋ねるか、クリップボードを使ってほかの AI に尋ねます。質問にはテーブルとカラムの名前と型が入り、行は入りません。エラーも同じように戻せます。[ターミナル画面](tui.ja.md) を参照してください。
- 結果はセル単位でスクロールします。`Enter` でセルを枠の中に表示し、値が収まらないときは最後の行でそう伝えます。`y` / `Y` でセル全体または行をコピーします。`/` は列を名前の一部で探し、`n` で次の列に移ります。
- `v` で、画面にある行をグラフにします。日付に対する数値は折れ線、名前ごとの数値は棒、繰り返し現れるテキストは値ごとの件数です。選択中の列で描くものが決まり、`←→` でグラフのある次の列に移ります。数値の列が 1 つだけのときとバイナリの列には、グラフがありません。もう一度 `v` を押すと列ごとの要約（NULL の数、異なる値の数、最小値、最大値、分布）になり、さらに押すと行の表示に戻ります。異なる値の数は、照合順序にかかわらず、表示が異なるものを別の値として数えます。テキストは文字の順に、SQLite の列は保存されている値の種類に従って並べます。期間、配列、enum や、SQLite で数値とテキストが混ざった列のように、並び順がわからない列では、最小値と最大値が `-` になります。リクエストは送りません。途中で切り詰めた結果のグラフには、何行から描いたかが出ます。
- `c` で、表示中の内容を出力する `kurama db` コマンドをコピーします。

シークレット、トンネル、接続は画面が表示される前に一度だけ開き、画面を閉じるまで保持します。リクエストはそれぞれ独立した読み取り専用トランザクションで、`query_timeout_secs` の制限のもとで実行します。`Esc` を押すと実行中の文を止めますが、SQL と直前の結果は残ります。ターミナルがない場合、同じ呼び出しは終了コード 2（`DB_INVALID`）で終わります。

<p align="center">
  <img src="../assets/kurama-db.webp" alt="SQLite ファイルを開いたデータベースエクスプローラー。左に 3 つのテーブルとビュー、右に orders のプレビュー、ヘッダーに READ ONLY の表示" width="100%">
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

書き込みには `--execute` を使います。接続を開く前に 2 つのチェックがあり、どちらかを満たさなければ拒否します。セクションに `allow_write = true` があること、そして呼び出しに `--rollback` か `--commit` が付いていることです。確認のプロンプトは出ません。ただし、エージェントの実行での `--commit` は [Touch ID で確認します](agents.ja.md#確認の内容)。`--rollback` はすべての文を実行したうえで何も残さないので、変更を加える前にその影響を測れます。`COMMIT` のように自分でトランザクションを終える文は拒否します。`CREATE TABLE` のように MySQL が自動でコミットする文も、`--rollback` では拒否します。`--max-affected-rows` は、想定より多くの行を変更した文を、コミットの後ではなく前の段階でロールバックします。変更が失敗したときも、何が残ったかを stdout の JSON の `meta.transaction.outcome` で示します。値は `committed`、`rolled_back`、`not_committed`（コミットはされていないが、データベースがロールバックを確認しなかった）、`unknown`（COMMIT を送ったが、結果が届く前に接続が切れた）のいずれかです。詳しくは [ガード、上限、未検証の事項](../development/database.md) を参照してください。
