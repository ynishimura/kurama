# Terminal UI

[Guide](README.md) · [日本語](tui.ja.md)

`kurama` without a command opens the home screen. It shows:

- a header with the mode badges;
- one list. First comes what you can use, whatever its kind: AWS profiles, APIs,
  databases, data, S3 connections and the files found here. Each row says whether
  you can use it now: `ready`, with the time left where a login ends, or what it
  needs first, such as `needs login`, `needs a key` or `needs an MFA code`.
  `stored, macOS asks` is a login that is there, and Enter brings the
  [dialog of macOS](aws.md#keychain-prompts-and-unattended-use) for it; the list brings
  none. It says
  nothing where kurama does not know, such as for a key it reads from 1Password on
  each use. A `*` marks what this shell holds. What you can connect follows, marked
  `+`;
- a detail pane for the selected row, on terminals at least 100 columns wide, with
  its session or token as `kurama status` reports it;
- one row of key hints, which names what Enter does to the selected row.

Enter leads to the use of the row:

- on an AWS profile, it exports the credentials of its role, like `kurama env`, or
  the profile's own access keys when it has no role.
  When no 1Password item has the MFA code, a dialog asks for it. Where the login of an
  SSO profile is missing or has ended, the browser opens for it first. The header shows how
  long the selected profile's MFA session has left, with a warning under 15 minutes;
- on an API, a database, a Data workspace or an S3 connection, it opens that
  explorer, and quitting the explorer returns to the row. When an API's login is
  missing or has ended, `kurama login` runs first, which also asks for a pasted key
  that is not kept here. For an API without a description it says how to call it;
- on an Auth source, it runs `kurama login`;
- on a file found here, it opens the database explorer for SQLite, the OpenAPI
  explorer for an API description, and the data explorer on the first rows of the
  others;
- on what is marked `+`, it connects it, as described below. `aws` is there while you
  have no profile. `claude-code` is there once a profile or an API is connected, while
  Claude Code is used on this machine (`~/.claude`) and does not have kurama's Skill:
  Enter runs `kurama agent install --offline`.

Tabs under the header narrow the list to AWS, Auth, API, DB, Data or S3 (keys
`1`-`6`, or `Tab`), and `0` shows all of it again. An Auth source that an API uses is
listed on the Auth tab only: the API's row shows the same login. Showing the list
and switching tabs call nothing.

Nothing has to be configured first: the SQLite, CSV, JSONL and Parquet files of the
current directory are listed, and its `openapi.*` and `swagger.*` files (JSON or
YAML), marked `found here`. Only their names and sizes are read, subdirectories are
not searched, and at most 1,000 files of a kind are listed.

To connect AWS, you need the start URL of your company's IAM Identity Center, which is
the page where you choose an AWS account. No AWS CLI is needed and no file is edited by
hand:

1. Paste the start URL. Where it does not say the region, such as
   `https://<company>.awsapps.com/start`, kurama asks for it and says where it is shown.
   A region that is not the one of the Identity Center brings the question back.
2. Approve the sign-in in the browser. Where none opens, there is a page and a code to
   use on another machine.
3. Mark the roles you use with <kbd>Tab</kbd>, and type to find one; <kbd>Enter</kbd>
   goes on. With one role in all there is nothing to choose. <kbd>Ctrl-R</kbd> logs in
   again, for when the browser was signed in as somebody else, or the login ended and
   the screen says how many accounts could not be read.
4. <kbd>Ctrl-S</kbd> adds the lines on the screen to `~/.aws/config` (or
   `AWS_CONFIG_FILE`): the `[sso-session]`, unless it is there already, and a profile for
   each role, named after its account and the role, such as `acme-prod-reader`. Its
   region is that of your `[default]` profile, or else that of the Identity Center. They
   are the lines `aws configure sso` writes, and what the file had stays as it is. The
   first new profile is then selected, and <kbd>Enter</kbd> gives its credentials.

With access keys in place of Identity Center, the same dialog says what to run, and the
list is read again once you close it. In the China regions, run `aws configure sso`.
`a` and `connect aws` in the palette connect more roles, or another Identity Center,
later.

The providers to connect are the ones `kurama preset` ships sections for. One that
has an API is not listed any more; `a` offers all of them in the palette, for a second
account, where each is `connect github`. Enter on one writes the sections
`kurama preset setup` writes, without the options. It stops there: it does not
install the Agent Skill for Claude Code.

1. It asks for what the preset needs, one question at a time, with the
   provider's page to create a token or an OAuth client. Paste the token or client
   secret there: the screen shows dots. Or type the reference of one that 1Password
   or AWS has, with an example for each this machine can read. Where nothing would
   keep a key, only a reference is taken. When the API's name is taken, it asks for
   another one first, which also names a credential of its own for the second account.
2. It shows the TOML it would add, and the scopes an `[auth.*]` it signs in with
   would get. Nothing is sent, kept or written until you press <kbd>Ctrl-S</kbd>; Enter
   does nothing there. <kbd>Esc</kbd> goes one step back, and out of the
   first one without a change.
3. It tries a pasted token with one read of the provider. A token the provider refuses
   is asked for again, and nothing is kept; the screen names the command that keeps
   one untried. Otherwise it keeps the token in the login keychain, writes the sections
   and selects the API's new row, where Enter signs in if that is needed and opens the
   explorer. For an API without a description it says how to call it.

A command that fails leaves its error and hint on the screen, and dismissing
them returns to the row, search and modes you left. So does `Ctrl-C` while a login
waits for the browser or a command asks for a key or an MFA code: it gives that up,
not kurama.

An AI can write the SQL or the jq for you. In the explorers of a database, of data files
and of an API response:

1. Press `a` and type what you want to know, in your own words and language. Where
   letters are typed, on the SQL tab and in the jq box, the key is `Ctrl-G`.
2. The box names the AI that Enter asks, says whether the question leaves this computer,
   and how much goes with it (`5 tables, 17 columns, no rows`). It says too which columns
   could not be read and why. `Tab` names the next AI. Enter asks, and `Esc` stops it;
   after 60 seconds kurama does.
3. The statement or filter is taken out of the answer and shown from its first line. Look
   at it, and Enter runs it. The AI has seen no value, so it is asked to name one that it
   had to guess, such as `status = 'paid'`, in a comment on the first line: check that
   first. Up and Down go through a long one, which says how many lines are above and below.

kurama looks for the AIs when the box opens, and Enter works once it has looked:

| AI | Where the question goes |
| --- | --- |
| Each model in [Ollama](https://ollama.com) that writes text | It stays on this computer, but where `OLLAMA_HOST` names another one, or Ollama runs the model in its cloud. The box names that place |
| Claude Code (`claude` on `PATH`), with its model Sonnet | To Anthropic, with the login of Claude Code |
| Codex (`codex` on `PATH`) | To OpenAI, with the login of Codex |

For any other AI, `Ctrl-Y` copies the question, and so does Enter where kurama finds none.
Paste it into the AI and copy its answer: all of it, with the sentences around the code,
or only the code. Then paste that into kurama, over the box, the list of tables, a result
or the response. A paste without a statement or filter in it changes nothing, and kurama
says so.

An answer without a statement or filter, such as a question of the AI, is shown in the box,
and so is the reason why a tool failed. Your question stays there for the next try.

A statement or a filter that failed goes back with its error: `a` on the error (or
`Ctrl-G`) and Enter, without a word. No statement of an AI runs before Enter, answered or
pasted. The jq box shows the first outputs of its filter at once, as it does while you
type: a filter only reads the response that is on the screen. `Ctrl-Z` brings back what
the answer replaced, and with another press the answer.

A piece of a statement or a filter, such as `LIMIT 5`, goes where the cursor is, and
`Ctrl-Z` takes it out. So does a whole one without a code block while you are changing the
text; once that has run or you have asked about it, the next one is the answer again.

No question goes to an AI or to the clipboard before you press Enter or `Ctrl-Y`. When the
box opens, kurama asks Ollama for the list of its models, and starts no program.

The question has names and types, and no host, user, path of a file or credential. No
value of a row or of a response is in it, but where a value is a name: the columns of a
CSV without a header are named by its first row, and the field names of a response or of a
JSONL file can be IDs. So an object of a response with more than 50 keys, of which nine in ten have the
same type of value, goes as one path (`.users[]`) with the number of its keys, and none of
them is named. Nor are the fields of a column with more than 50. The columns themselves
are always named, and a JSONL file has one for each key of its objects.

The statement or the filter that failed goes as it is. Its error goes without what it can
repeat of a row or of your login: of a PostgreSQL or MySQL error whose `SQLSTATE` does not
begin with 42 only the code goes, and of the other ones only the words that an error has
anyway or that are in your statement.

With more than 40 tables, the selected one and the ones that a filter (`/`) shows have
their columns, up to 40, and the others are named. A model of Ollama can have room for
less: kurama then leaves out more columns, and the box says so.

Claude Code and Codex are started for one answer, without tools that run a command or read
a file, without MCP servers and without your settings of them, and they keep no session.
Codex alone still reads its own `~/.codex/AGENTS.md`. Each runs in an empty directory that
is removed afterwards. Of your environment it gets `PATH`, `HOME`, `USER`, `LANG`, `TERM`,
`TMPDIR`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and the proxy variables, and nothing else: an
API key in a variable does not reach it, so log in with the tool itself.

`[tui] ask` in config.toml says who is asked first:

```toml
[tui]
ask = "claude"
```

- `"ollama"`, `"claude"` or `"codex"`: this one, where it is there. `Tab` still names the
  others.
- a list of words, such as `["llm", "-m", "gpt-5"]`: a command of your own, and no other AI.
  It reads the question on stdin and prints the answer, in the same empty directory and
  with the same variables.
- `"copy"`: nobody. kurama looks for no AI, and Enter copies.

An agent that changes this key with `kurama config` [asks you first](agents.md#what-you-are-asked).

The mouse works in every screen. The wheel moves the list, the result or the
text under the pointer, and a click selects a row, a cell or a tab. A click
never starts anything: Enter does. To select text with the mouse, hold Shift while you drag (Option in
iTerm2, Fn in Terminal.app), or leave the mouse to the terminal:

```toml
[tui]
mouse = false
```

Set `NO_COLOR=1` to use the home screen and the explorers without colors.
Selections and enabled badges stay bold. An empty `NO_COLOR` keeps the normal
palette. With `TERM=dumb`, or in an agent's run, every TUI entry point
exits 2 with a hint before it takes over the terminal. In that environment,
use `kurama status`, `kurama env <profile>`, `kurama api <API> --ops` or
`kurama db <DB> --tables` instead.

<p align="center">
  <img src="../assets/kurama-home.webp" alt="The kurama home screen: one list of six AWS profiles, two APIs, a database, a bucket and a CSV file with the state of each, then the providers to connect; dev selected in lapis, its role and region on the right, key hints below" width="100%">
</p>

The screens use 24-bit color from a traditional Japanese palette: lapis
(ruri) for the title and the selection, dayflower blue (tsuyukusa) frames,
pale green-blue (asagi) keys and titles, and young bamboo, kerria and crimson
for states. On a light background they use darker shades of the same colors:
kurama asks the terminal for its background as the first screen opens, and a
terminal that does not answer gets the colors for a dark one.

| Key | Action |
| --- | --- |
| <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>j</kbd> <kbd>k</kbd> | Move; <kbd>Home</kbd> <kbd>End</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> jump |
| <kbd>/</kbd> | Search the list by kind and name, and a provider to connect by its description too, in any order. Type to filter, Backspace to edit, Esc to clear. <kbd>Enter</kbd> selects the row it found and keeps the filter: <kbd>/</kbd> edits it again and <kbd>Esc</kbd> clears it |
| <kbd>0</kbd>-<kbd>6</kbd> / <kbd>Tab</kbd> | Show all of the list, or its AWS, Auth, API, DB, Data or S3 rows alone |
| <kbd>Ctrl-K</kbd> / <kbd>:</kbd> | Go to any profile, source, API, operation, database or bucket, or run an action by name: `console dev`, `login github`, `connect linear` |
| <kbd>a</kbd> | Connect AWS or a provider, or more of one that is connected |
| <kbd>Enter</kbd> | Use the selected row, or connect it |
| <kbd>r</kbd> | On an AWS profile: toggle read-only mode |
| <kbd>Esc</kbd> | Stop a role that is being assumed or a console that is opening. Nothing of it reaches the shell |
| <kbd>o</kbd> | On an AWS profile: open the role’s AWS Console and keep browsing profiles. Select another role and press <kbd>o</kbd> again to open it too. A role in another AWS account opens only when multi-session support is turned on in the AWS Console. |
| <kbd>c</kbd> | On an AWS profile: toggle opening the console when <kbd>Enter</kbd> assumes a role for the shell |
| <kbd>?</kbd> / <kbd>F1</kbd> | Show help |
| <kbd>q</kbd> / <kbd>Ctrl-C</kbd> | Quit; over the help or an error, <kbd>q</kbd> closes it |
