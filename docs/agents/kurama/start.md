# kurama for agents and scripts

kurama keeps credentials away from you and uses them for you. It calls HTTP APIs, runs
a command with a key or an AWS role in its environment, and reads databases, S3 and
local data files. You name a source; you never see, ask for or write a secret.

## What holds for every command

- stdout is data only. Errors and progress are on stderr.
- `--json` prints one JSON document. `--jq FILTER` filters it, prints a string without
  quotes, and implies `--json`. You need no `jq` and no `python` after it.
- A failure is `error[CODE]: message` and a `hint:`; do what the hint says. Exit code
  1: a tool failed. 2: your arguments or config.toml are wrong. 3: a person must act,
  so give them the hint and stop. 4: the other side refused the request.
- Reading is free. For a call that writes, macOS asks the person with Touch ID and shows
  them the call. Say what you are about to do and run it; do not ask in the chat first.
  Where they did not agree it is `AGENT_POLICY_DENIED`: do not repeat it.
- Never print a key. `kurama exec` and `kurama api` use it without showing it.

## See what is there

```sh
kurama status --json                       # every profile, key and API: its name and kind
kurama status --ready --json               # which of them work now, and what a person runs for the rest
```

## Call an API

```sh
kurama api pets --ops                      # its operations; `--ops add` finds the ones that match
kurama api pets getPet --describe          # what one takes and answers, with an example
kurama api pets getPet -P petId=7 --jq .name
kurama api pets listPets -P status=sold --jq '.[] | [.id, .name] | @tsv'
kurama api pets /pets/7                    # or a path as `--ops` writes it, added to base_url
kurama api pets listPets --pages 20 --jq length                   # up to 20 pages as one list
kurama api pets listOrders --pages 20 --jq '[.[].items[]] | length' # where each page is {"items": [...]}
kurama api pets addPet -d '{"name":"Taro"}' --dry-run             # sends nothing, shows the request
```

## Connect an API

`kurama preset` lists the providers kurama knows (GitHub, Linear, Google and others) and
what each one needs; `kurama preset setup <ID>` connects one. For any other one, write the
sections to a file:

```toml
[auth.pets]
kind = "token"
token = "op://Agent/pets/credential"       # where the key is; also aws-ssm://, aws-secrets://
header = "X-Api-Key"                       # holds the key; left out, `Authorization: Bearer <key>`

[api.pets]
base_url = "https://pets.example.com/v1"
auth = "pets"                              # leave out, and [auth.pets] too, for an API without a key
openapi = "https://pets.example.com/v1/openapi.json"              # makes --ops and --describe work
```

```sh
kurama config add --file pets.toml         # `--file -` reads stdin; checked before it is saved
kurama api pets --ops
```

A key that is in no store yet is `token = "keychain://pets"`: the person then runs
`kurama login pets` in a terminal and pastes it there.

## Give a key to a command

```sh
kurama exec pets --env-var PET_KEY -- ./report.sh                 # in the variable the command reads
kurama exec github -- gh api /user         # without --env-var, in the `env_var` of its section
kurama exec dev -- aws s3 ls               # an AWS profile; read only in your run
```

## Ask a database, a file or S3

```sh
kurama db shop.db --tables                 # a SQLite file, or the name of a [db.*] section
kurama db shop.db --describe orders
kurama db shop.db --query 'SELECT city, count(*) FROM customers GROUP BY city' --jq '.rows[] | @csv'
kurama data events.csv --query 'SELECT kind, avg(ms) FROM events GROUP BY kind' --json
kurama data events.csv shop.db --query 'SELECT c.city, count(*) FROM events e JOIN shop.customers c ON c.id = e.customer_id GROUP BY c.city' --json
kurama s3 logs --list                      # the name of an [s3.*] section
```

One file is a table of its own name, and `data` as well. CSV, JSON lines and Parquet
work, also as `s3://bucket/key`. Name several to join them; a table of a SQLite file is
`shop.customers` there. A number in `rows` is a number, so
`--jq '.rows[] | select(.[1] > 500)'` compares it as one.

## Change the configuration

```sh
kurama config show api.pets
kurama config set api.pets.description The-pets-of-the-shop       # quotes only as your shell needs them
kurama config set api.pets.description 'The pets of the shop'
kurama config remove api.pets auth.pets
kurama config check                        # after an edit by hand: every problem at once
```

## See what failed

```sh
kurama audit --since 1h --jq '.entries[] | select(.error_code) | [.command, .target, .error_code] | @tsv'
```

## More about one of them

`kurama <command> --help` lists the options. `kurama agent <TOPIC>` prints a chapter:

| Topic | What it holds |
| --- | --- |
| `commands` | every command, what it prints and when to use it; IAM users and SSO profiles |
| `status` | the fields of `kurama status`, and the states of a source |
| `api` | targets, parameters, bodies, output, paging, dry runs, errors |
| `data` | files, workspaces, limits, exports; `kurama agent data --json` is the schema of a request |
| `db` | databases, writing, limits, tunnels; `kurama agent db --json` is the schema of a request |
| `s3` | listing, searching and reading objects |
| `setup` | sources, secret references, presets, editing and checking config.toml |
| `rules` | the `[agent]` policy, what a person is asked, prompts, keychains, the audit log |
| `exit-codes` | each exit code and what to do |
| `recipes` | why a Lambda function fails, step by step |
| `mcp` | kurama as an MCP server |
| `diagnose` | why a Step Functions execution failed |
| `obsidian` | searching and reading a vault |
| `shell-completion` | what the zsh completion offers |

`kurama agent all` prints them all, and `kurama agent --json` is a catalog of every
command, option and exit code.
