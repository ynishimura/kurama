# インストール
<!-- en: 3abd3049e0ed -->

[ガイド](README.ja.md) · [English](install.md)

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

開発時の既定の `cargo build` は DuckDB をコンパイルせず、`mise run setup` がダウンロードして検証した公式のビルド済みライブラリにリンクします。`--features bundled-duckdb` を付けると、リリースと同じく DuckDB をコンパイルします。`--no-default-features` は DuckDB と httpfs のダウンロードを省き、AWS、API、データベース、S3、TUI は引き続き使えます。詳しくは[開発用ビルド](../development/setup.md#development-builds)を参照してください。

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

## 最初の切り替え
<!-- en: c48fa9ba0af8 -->

```bash
kurama status                # See the profiles of ~/.aws/config and ~/.aws/credentials
kurama env dev               # Export temporary credentials into this shell
kurama unset                 # Clear the credentials when you are done
```

プロファイルがまだない場合や、一覧から選びたい場合は、ターミナルで `kurama` を実行してください。`aws` の行で Enter を押すと、会社の IAM Identity Center の開始 URL から[接続できます](tui.ja.md)。スクリプトやエージェントからは、まず `kurama exec dev -- <command>` を使います。

<p align="center">
  <img src="../assets/kurama-first-run.webp" alt="何も設定していない kurama: AWS とプロバイダーが接続先として並び、aws を選択中。右側に尋ねる内容と得られるもの" width="100%">
</p>

API は、そのまま呼び出してください。事前の設定は要りません。

```bash
kurama api github /user
```

初回は、トークンを作るページを示し、トークンを尋ねます。貼り付けたトークンは画面に表示しません。kurama は 1 回の読み取りでトークンを試し、ログインキーチェーンに保存して、config.toml にはその名前だけを書き、続けて呼び出しの結果を表示します。`elevenlabs`、`openai`、`slack`、`contentful`、`fireworks` も同じで、`kurama exec`、`env`、`token`、`login` でも同じように動きます。`linear` も同じですが、キーは試さずに保存し、最初に送るのは入力した呼び出しです。`jira` のようにキー以外の入力も必要なプロバイダーでは、残りを指定するコマンドをエラーが示します。端末に人がいない実行では何も尋ねず、エラーが実行すべきコマンドを示します。

`kurama preset setup github` は同じことを先に済ませ、Claude Code 用の kurama の Skill も追加し、どこで止まっても次に実行するコマンドを示します。トークンがすでに 1Password や AWS にある場合は、その[参照](configuration.ja.md#シークレットの参照)も指定できます（`--set secret=op://Agent/kurama-github/credential`）。

その後、`kurama agent recipes` がエージェント向けのレシピを出力します。たとえば、AWS Lambda 関数が失敗する原因を、ログとリポジトリの最近の変更から読み取りだけで調べる手順です。

## 動作環境
<!-- en: 4d4dc0d83751 -->

kurama は macOS と zsh（macOS の既定のシェル）を対象にしています。MFA セッションキャッシュ、OAuth トークン、貼り付けた API キーの保存先は、ログインキーチェーンです。

Linux（`x86_64` と `aarch64`、glibc）でもビルドと実行ができます。既定では MFA セッションと OAuth トークンを毎回取得します。`KURAMA_SESSION_STORE` で保存先を指定すると、次の実行でも使えます。

- `export KURAMA_SESSION_STORE=kernel`: Linux カーネルのメモリ（ユーザーごとの永続キーリング）に保存します。デスクトップもパッケージも不要で、SSH やエージェントからも使えます。同じユーザーのプログラムはどれも中身を読み取れます。MFA セッションとトークンは期限が来ると消えます。リフレッシュトークン付きのトークンは `kurama logout` まで残ります。再起動するか、kurama を 3 日間使わないとすべて消えます。Docker の既定の seccomp プロファイルでは使えません。コンテナに使用を許可すると、ホストや他のコンテナの同じユーザー ID とキーリングを共有します。
- `export KURAMA_SESSION_STORE=secret-service`: 信頼できるデスクトップのキーリングに保存します。`libsecret-tools` と GNU coreutils を導入し、Secret Service の既定のコレクションを解錠してください。同じコレクションにアクセスできる他のアプリからも読み取れる場合があります。SSH、エージェント、標準入力が端末でない場合には利用しません。Linux では、貼り付けたキーを保存できるのはここだけです。そのため、こうした実行では 1Password や AWS への[参照](configuration.ja.md#シークレットの参照)を使ってください。

`kurama login` が保存したものを `kurama logout` で削除できるように、シェルの設定ファイルに書いておきます。設定の解除だけでは削除されません。macOS ではこの変数は無視されます。

保存しない場合も、平文のキャッシュは作成しません。`kurama login` はログインできることを確認して終了コード 0 で終わり、セッションやトークンがそのコマンドの間だけ有効であること、その理由と対処を表示します。指定した保存先が使えない場合（ロック中、未導入、カーネルの拒否、容量不足、デスクトップで 8192 バイト、カーネルで 32767 バイトを超えるトークン）、`kurama login` は終了コード 3 で終わります。`kurama status` は同じ理由とともに `not kept` と表示します。また 1Password のサービスアカウントトークンは `OP_SERVICE_ACCOUNT_TOKEN` から渡す必要があります。

[Linux のスモークテスト](../../.github/workflows/linux-smoke.yml) はリリース処理の成功後または手動実行時に、両アーキテクチャの最新安定版でローカル SQL、エージェント用 JSON、端末なしの起動、zsh の補完登録を検証します。Bash、jq、coreutils、zsh がある Linux では、リポジトリのルートから `bash .github/scripts/linux-smoke.sh /path/to/kurama` で再現できます。

Alpine Linux（x86_64、aarch64）向けに [musl の動的リンクによるソースビルド](../development/setup.md#alpine-linux) を試験的に用意しています。musl 版バイナリは配布していません。Windows は未対応です。

必要なものは、つなぐ相手によって変わります。API キーには 1Password も AWS も要りません。kurama がキーを尋ね、保存します。

- AWS を使う場合: 会社の IAM Identity Center の開始 URL（start URL）。[ホーム画面](tui.ja.md)がサインインし、プロファイルを作ります。`~/.aws/config` にすでにあるものも使えます。ロールのプロファイルとその元になる認証情報へのアクセス、SSO プロファイル、自身のキーをそのまま認証情報とする IAM ユーザーのプロファイル（`role_arn` なし）のいずれでも構いません
- 任意: `op://` シークレットと、MFA コードの自動入力のための [1Password CLI](https://developer.1password.com/docs/cli/)（`op`）。アイテムの用意は[設定](configuration.ja.md)で説明します。アイテムがなければ、kurama が端末で[コードを尋ねます](aws.ja.md#mfa-セッションキャッシュ)

## アップデート
<!-- en: 050406b4b8c6 -->

```bash
brew upgrade kurama                          # a Homebrew install
cd kurama && git pull && cargo xtask install-signed   # a build from source
```

シェルインストーラーで入れた場合は、インストーラーをもう一度実行します。そのあと新しいシェルを開くか `eval` の行を実行し直し、ラッパーと補完を新しいバイナリのものにしてください。新しいバイナリは、キーチェーン項目ごとに一度アクセスの許可を求めることがあります。[キーチェーンのプロンプト](aws.ja.md#キーチェーンのプロンプトと無人実行)を参照してください。

この最初の許可はターミナルから行ってください。macOS はキーチェーンへのアクセスをバイナリの署名ごとに許可しますが、ターミナルがないと承認するプロンプトが出ません。その場合は読み取りが `macOS denied this build access to the keychain entry` で失敗し、`env` / `exec` はキャッシュを使わずに新しい MFA セッションを取得します。`kurama status` はセッションを `stored, macOS asks` と表示します。一覧は許可を求めないので、ターミナルで実行しても同じです。貼り付けたキーは取得し直せないため、それを使う実行は終了コード 3 で止まります。ターミナルで一度承認すれば解決します。`kurama login <source>` を実行すると確認が出ます。

## アンインストール
<!-- en: e455a1c96dfb -->

```bash
kurama logout --all      # remove the MFA sessions and OAuth tokens of what is configured; it names the keys you pasted
kurama logout <source>   # remove a key you pasted, once for each
brew uninstall kurama    # or: cargo uninstall kurama, or rm ~/.cargo/bin/kurama
```

ログアウトは、バイナリを削除する前に行ってください。キーチェーンに残ったものを消す手段が、ほかにないためです。`logout --all` は、MFA デバイスを `~/.aws/config` から、ソースを config.toml から読み取ります。セクションを消したソースのキーやトークンも `kurama logout <source>` で削除できます。キーチェーンアクセスでは、貼り付けたキーはサービス `kurama-secret` に、トークンは `kurama-token` にあります。

そのあと `~/.zshrc` から `eval "$(kurama init zsh)"` の行を削除します。設定は `~/.config/kurama/` に残ります。
