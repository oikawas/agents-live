# agents-live

[English](README.md) | 日本語

Claude Code / CodexをCLIベースで使う人のためのツールです。
ローカルで動いている **Codex** と **Claude Code** のセッションと、それらが起動したサブエージェントの状態を、ターミナルに表示し続ける読み取り専用のダッシュボードです。
Google の **Antigravity CLI** の会話も、同じ画面に表示できます。
Childの状況や、Weekly limitを常時簡単に把握することが目的です。SSDへの負担を考慮して、ディスクへの書き込みは最小になるようにしています。

```text
AGENTS LIVE  09:22:11  Codex🔄: 2d14h03m  Claude🔄: 0d05h41m
────────────────────────────────────────────────────────────────────────────────────────────────
CODEX  Weekly 86%  8.2B $4,321   2 running · 1 subagents · 1 processes
╭─ CODEX  PID 10261  my-project  01a06f14  2 running
│ ● RUN   ◆    MAIN     exec      2m37s     gpt-6-sol medium  12.4M tok  Refactor the parser
│ ● RUN   └─   Herschel exec      1m40s     gpt-6-sol xhigh   3.1M tok   Review the new tests
╰───────────────────────────────────────────────────────────────────────────────────────────────
CLAUDE  Weekly 94%  5h 88%  1.2B $512   1 running · 1 subagents · 1 processes
╭─ CLAUDE  PID 55116  web-app  1c564b8e  2 running
│ ● RUN   ◆    MAIN     Bash      4m12s     claude-opus-5-5 high  4.2M tok  Add a login form
│ ● RUN   └─   bash     running   3m05s     --              --    -- tok    Run the test suite
╰───────────────────────────────────────────────────────────────────────────────────────────────
q / Esc / Ctrl-C to stop
```

## 特徴

- **Codex と Claude Code を1画面に表示**します。セッションごとにまとめ、メインのスレッドの下にサブエージェントを子行として並べます。Claude Code / Codexどちらか一方だけを表示することもできます。
- **サブエージェントとバックグラウンドの作業も追跡**します。Claude Code・Antigravity CLI・Codex のサブエージェントに加え、各セッションで実行中のシェル／コマンド（Claude・Antigravity の子プロセス、Codex の `command_sessions`）も子行として `RUN` 表示します。
- **Antigravity CLI の会話も表示**します。会話が起動したエージェントは子行として並べます。Antigravity CLI のデータディレクトリ（`~/.gemini/antigravity-cli`）が無いときは、何も表示しません。
- **週次制限と5時間制限の残り**、**リセットからの経過時間**を表示します。
- **直近30日のトークン数と、API料金に換算した概算コスト**を表示します。あくまでお遊びの参考値として見てください。
- **読み取り専用**です。Codex、Claude Code、Antigravity の状態を変更せず、ネットワーク接続もしません。安全かつプライバシーを保って利用できます。

## 動作環境

- macOS（x86） で開発・確認しています。他の Unix 系 OS は未検証で、Windows には対応していません。
- Rust（stable）のツールチェーンが必要です。依存するクレートは、ビルド時に `cargo` が自動で取得します。
- C コンパイラが必要です。SQLite をソースから組み込んでビルドするためで、macOS では Xcode Command Line Tools（`xcode-select --install`）で入ります。
- Codex と Antigravity では `lsof` コマンドを使います。
- Antigravity は、Antigravity CLI 1.5.14 で確認しています。デスクトップ版（IDE）の Antigravity には対応していません。

## インストール

```sh
git clone https://github.com/oikawas/agents-live.git
cd agents-live
cargo install --path rust
```

`~/.cargo/bin/agents-live` にインストールされます。

## 使い方

```sh
agents-live                        # Codex、Claude Code、Antigravity を表示
agents-live --claude off           # Codex だけを表示
agents-live --codex off            # Claude Code だけを表示
agents-live --antigravity off      # Antigravity を表示しない
agents-live --once --color never   # 1回だけ表示して終了（診断用）
```

`q`、`Esc`、`Ctrl-C` のいずれかで終了します（Enter は不要です）。ターミナルの高さが足りないときは、ヘッダーを残したまま、下の行を `… N more rows omitted` に置き換えます。

## 画面の見方

### 最上部の行

時刻と、由来（Codex / Claude / Antigravity）ごとの週次制限のリセットからの経過時間（`DdHHhMMm`）を表示します。リセット時刻がまだ分からない由来は `-d--h--m` と表示します。並び順は `--group-order` のグループ順と同じです。この行は、どのテーマでも白で表示します。

### 由来ごとの集計行

各由来の最初の PID グループの上に、次の形の行を1回だけ表示します。

```text
CODEX   Weekly 86%  8.2B $4,321   2 running · 1 subagents · 1 processes
CLAUDE  Weekly 94%  5h 88%  1.2B $512   1 running · 1 subagents · 1 processes
```

| 項目 | 意味 |
|---|---|
| `Weekly nn%` | 週次制限の残り |
| `5h nn%` | 5時間制限の残り。Claude と Antigravity では常に表示します。Codex では、5時間の枠が報告されたときだけ表示します |
| `8.2B $4,321` | 直近30日のトークン数と概算コスト（後述） |
| `cr $57 rem $120` | 直近30日に Codex のクレジットで実際に支払った額と、最新のクレジット残額（後述）。クレジットの残高が報告されたときだけ表示します |
| `running` / `subagents` / `processes` | 実行中の行数、サブエージェント数、プロセス数 |

由来ごとの数値は、それぞれ別に集計します。互いに合算はしません。

Antigravity の `Weekly` と `5h` は、Gemini の枠（`gemini-weekly`・`gemini-5h`）を表示します（`3p` などの枠は含めません）。値を表示するには、後述の設定が必要です。

週次制限の残りが95%以上になると、リセットを知らせるために集計行を緑で表示します。5%未満になると、数値だけを赤で強調します。

### スレッドの行

各行には、状態、名前、現在の活動、経過時間、モデル、reasoning effort、累積トークン数、作業名を表示します。取得できない値は `--` と表示します。

| 記号 | 状態 |
|---|---|
| `●` RUN | 実行中 |
| `◌` IDLE | メインが次の入力を待っている |
| `✓` DONE | サブエージェントが完了した |
| `◐` START | 初期化中 |
| `!` STOP | 中断または停止した |

- `◆` はメインのスレッド、`└─` はサブエージェントを表します。
- カラー表示では、`RUN` の行を画面幅いっぱいに反転表示します。
- 高速モードのセッションは、モデル名の前に `⚡`（`fast` / `priority`）または `⚡⚡`（`ultrafast`）を付けます。
- reasoning effort のうち、`high` は水色、`xhigh` は黄色、`ultra` は赤の背景で表示します。
- Claude Code のセッションは、モデルは待機中でもバックグラウンドのシェルが生きているとき、`IDLE` のまま活動欄に `bg shell` と表示します。
- Claude の行は暖色系で、Codex の行は別の寒色系の配色で表示します。Antigravity の行は青系です。
- Codex の `/rename` で付けた名前は、次の更新で反映されます。

### 全セッション待機バナー

表示中のセッションがすべて待機中で、サブエージェントもすべて完了すると、最上部の行が画面幅いっぱいのバナー（`████  ALL AGENTS IDLE  ████`）になります。1つの由来だけを表示しているときは `ALL CODEX SESSIONS IDLE`、`ALL CLAUDE SESSIONS IDLE`、`ALL ANTIGRAVITY SESSIONS IDLE` のいずれかを表示します。オプションで on / off可能です。

## オプション

| オプション | 説明 | 既定値 |
|---|---|---|
| `--codex on\|off` | Codex を表示するか | `on` |
| `--claude on\|off` | Claude Code を表示するか | `on` |
| `--codex-home PATH` | Codex のデータディレクトリ | `~/.codex` |
| `--claude-home PATH` | Claude Code のデータディレクトリ | `~/.claude` |
| `--antigravity on\|off` | Antigravity CLI を表示するか | `on` |
| `--antigravity-home PATH` | Antigravity CLI のデータディレクトリ | `~/.gemini/antigravity-cli` |
| `--once` | 1回だけ表示して終了する | |
| `--interval SEC` | 更新間隔（秒） | `0.7` |
| `--process PID` | 指定した Codex の PID だけを表示する | |
| `--hide-done` | 完了したサブエージェントを隠す（別名 `--hide-done-children`） | |
| `--show-guardians` | Codex 内部の guardian スレッドも表示する | |
| `--shells on\|off` | シェル／コマンド実行の子行（`bash`・`zsh`・Codex のコマンドセッション等）を表示するか | `off` |
| `--group-order codex-first\|claude-first` | Codex と Claude のどちらのグループを上に置くか。Antigravity は常に最後 | `codex-first` |
| `--group-sort created\|session-name` | 各由来の中での PID グループの並び順 | `created` |
| `--compact-groups on\|off` | グループの間の空行を省くか | `on` |
| `--tokens on\|off` | 行ごとの累積トークン数を表示するか | `on` |
| `--no-wrap` | 幅が狭いときも、モデルなどの折り返し行を出さない | |
| `--theme cool\|codex\|cyberpunk` | Codex の行の配色 | `cool` |
| `--color auto\|always\|never` | ANSI カラーを使うか | `auto` |
| `--weekly-reverse` | `Weekly nn%` の数値を反転表示する | |
| `--all-idle-banner on\|off` | 全セッション待機バナーを表示するか | `on` |
| `--all-idle-bgcolor COLOR` | バナーの背景色（black / red / green / yellow / blue / magenta / cyan / white） | `blue` |
| `--all-idle-red-screen` | 全セッション待機時に、画面全体をバナーの色で塗る | |
| `--version`、`-V` | バージョンを表示する | |

## Claude の週次制限と5時間制限の表示（任意）

Claude Code は、週次制限と5時間制限の残りをローカルのファイルに書き出しません。ステータスライン用のコマンドに、描画のたびに標準入力で渡すだけです。そのため、何もしなければ Claude の値は `Weekly --`、`5h --` と表示されます。それ以外の機能は、この設定をしなくても同じように動きます。

表示したい場合は、次を一度だけ実行します。

```sh
agents-live install-statusline
```

このコマンドは `~/.claude/settings.json` の `statusLine` を書き換え、先に `agents-live statusline` を実行するようにします。`agents-live statusline` は制限の値をセッションごとに `~/.claude/agents-live-statusline-cache/` へ保存し、同じ入力を元のステータスラインのコマンドへそのまま渡します。そのため、Claude Code のステータスラインの見た目は変わりません。

- 書き換える前に、元の `settings.json` を同じ場所へバックアップします（`settings.json.agents-live-statusline-backup-<日時>`）。
- 何度実行しても結果は同じです。`agents-live` を再起動する必要もありません。
- 設定には、実行した `agents-live` の場所を書き込みます。別の場所にインストールし直したら、もう一度実行してください。
- `agents-live install-statusline --uninstall` で、元のステータスラインの設定に戻せます。

## Antigravity の週次制限と5時間制限の表示（任意）

Antigravity CLI も、利用制限の残りをローカルのファイルに書き出さず、ステータスライン用のコマンドに標準入力で渡すだけです。そのため、何もしなければ Antigravity の値は `Weekly --`、`5h --` と表示されます。

表示したい場合は、次を一度だけ実行します。

```sh
agents-live install-statusline --antigravity
```

このコマンドは `~/.gemini/antigravity-cli/settings.json` の `statusLine` を書き換え、Claude と同じ `agents-live statusline` を実行するようにします。制限の値は会話ごとに `~/.gemini/antigravity-cli/agents-live-statusline-cache/` へ保存します。

- 元のステータスラインのコマンドがあれば、同じ入力でそのまま実行します。無ければ `stack_with_default` を有効にして、Antigravity の既定のステータスラインを残します。
- バックアップ、何度実行しても同じこと、インストールし直したときの扱いは、Claude の場合と同じです。
- `agents-live install-statusline --antigravity --uninstall` で、元の設定に戻せます。

このツールで設定ファイルを書き換えるのは、これらの任意の手順だけです。自動で実行されることはありません。

## 30日間のトークン数と概算コスト

集計行のトークン数と金額は、直近30日のローカルのセッション記録から計算した、**API料金に換算した概算**です。Codex や Claude Code のサブスクリプションの請求額ではありません。

- Codex は、OpenAI の標準API料金（input、cached input、cache write、output、長文脈の割増）で計算します。
- Claude Code は、Anthropic の標準API料金（input、モデル別の cache read、cache write、output）で計算します。サブエージェントのトランスクリプトも含めます。
- Antigravity は、Google の Gemini API の標準料金（input、キャッシュ、output。output は思考トークンを含む）で計算します。Antigravity から Claude のモデルを使ったときは、Anthropic の料金で計算します。
- ツール呼び出しの料金と、サービスティアによる料金差は含めません。
- 単価表に無いモデルのトークンは、トークン数と金額の両方から除きます。そうしたトークンが直近30日の1%以上を占めると、金額の後ろに `+?` を付けます（例：`$1,838+?`）。新しいモデルが出たときは、単価表（`rust/src/model.rs`）への追加が必要です。
- Codex のクレジット（上限を超えた後の追加購入分）を使ったときは、金額の後ろに、直近30日のクレジットの消費額と最新のクレジット残額を `cr $57 rem $120` の形で出します。セッション記録に残るクレジットの残高の推移から、消費額（購入による増加を足し戻した値）と最新の残高を求め、どちらも 25クレジット＝$1 で換算します。この換算率は、OpenAI の Codex の料金表として引用されている値で、公式のページでは確かめられていない暫定値です。Claude の追加利用は、ローカルに記録が残らないため対象外です。
- 起動直後は、最初の集計が終わるまで `--B $--` と表示します。`--once` は集計の完了を待ってから表示します。

## 仕組み

`agents-live` はローカルのファイルを読むだけで、Codex、Claude Code、Antigravity の状態は変更しません。

- **Codex**：`lsof` で実行中の Codex プロセスが保持しているロックを調べます。スレッドの情報は `~/.codex/state_5.sqlite` から読みます。各スレッドのロールアウト（JSONL）は、追記された分だけを読みます。
  - Codex 0.157 以降は、すべてのセッションのロックを1つのデーモン（`codex app-server`）が保持します。そのため、セッション（最上位のスレッド）ごとに分けて表示し、見出しに `app-server <PID>` と表示します。
  - Codex 0.157 のデーモンは、ターミナルを閉じた後もセッションのスレッドを保持し続けることがあります。その間、終了したセッションが `IDLE` や `DONE` として表示されます。Codex 側の問題のため、Codex の修正を待っています。
- **Claude Code**：`~/.claude/sessions/<pid>.json` から、プロセスが生きているセッションとその状態を読みます。`busy` だけを `RUN` とします。モデル、トークン数、サブエージェントの情報は、`~/.claude/projects/` のトランスクリプト（JSONL）から、追記された分だけを読みます。
- **Antigravity**：`lsof` で、実行中の Antigravity CLI のプロセスが開いている `~/.gemini/antigravity-cli/presence/<会話ID>.lock` を調べます。会話の状態とタイトルは `conversation_summaries.db` から読み、`RUNNING`・`BUSY`・`CANCELING` または `conversations/<会話ID>.db` に未完了のターンがある会話を `RUN` とします。モデルとトークン数は、`conversations/<会話ID>.db` に protobuf で記録された呼び出しごとの使用量から読みます。
- 30日間の集計は、バックグラウンドで最大60秒に1回更新します。前回からサイズか inode が変わったファイルだけを読み直します。集計結果はメモリにだけ保持し、ディスクには書きません。

これらは Codex、Claude Code、Antigravity の内部のファイル形式に依存しています。いずれかの更新で形式が変わると、表示が崩れたり、値が取れなくなったりすることがあります。

## 開発

```sh
cd rust
cargo test                 # テスト
cargo run -- --once        # 1回だけ表示
```

README は日本語版（このファイル）が正本で、英語版の [README.md](README.md) はその翻訳です。

## 変更履歴

[CHANGELOG.ja.md](CHANGELOG.ja.md) を参照してください。

## 注意

このツールは非公式のものです。OpenAI、Anthropic、Google のいずれとも関係ありません。Codex は OpenAI の、Claude と Claude Code は Anthropic の、Antigravity と Gemini は Google の製品です。

## ライセンス

[MIT](LICENSE)
