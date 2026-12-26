#!/usr/bin/env bash
# Build the sandbox that docs/assets/demo/record.py records in: a HOME with
# made-up AWS profiles, a kurama config, a CSV and a SQLite file, and an empty
# one beside it, so a screen shows no real account, profile or key.
#
#   cargo build --features test-fakes    # the keychain is a file, GitHub a stand-in
#   docs/assets/demo/setup.sh [ROOT]     # default /tmp/kurama-demo, a path the screens show
#   uv run docs/assets/demo/record.py [ROOT]
set -euo pipefail

root="${1:-/tmp/kurama-demo}"
repo="$(cd "$(dirname "$0")/../../.." && pwd)"
home="$root/home"

rm -rf "$root"
mkdir -p "$home/.aws" "$home/.config/kurama" "$home/work" "$root/bin" "$root/new"
ln -s "$repo/target/debug/kurama" "$root/bin/kurama"
ln -s "$(command -v aws)" "$root/bin/aws"

cat > "$home/.zshrc" <<'EOF'
setopt interactive_comments
unsetopt prompt_sp
autoload -Uz compinit && compinit -u
eval "$(kurama init zsh)"
PROMPT='%F{#ff714c}$%f '
zle_highlight=(default:bold)
EOF

cat > "$home/.aws/config" <<'EOF'
[default]
region = ap-northeast-1

[profile ops-mfa]
region = ap-northeast-1
mfa_serial = arn:aws:iam::111122223333:mfa/alice

[profile dev]
role_arn = arn:aws:iam::123456789012:role/Dev
source_profile = ops-mfa
region = ap-northeast-1

[profile stg]
role_arn = arn:aws:iam::234567890123:role/Dev
source_profile = ops-mfa
region = ap-northeast-1

[profile prod]
role_arn = arn:aws:iam::345678901234:role/ReadOnly
source_profile = ops-mfa
region = ap-northeast-1

[sso-session example]
sso_start_url = https://example.awsapps.com/start
sso_region = ap-northeast-1
sso_registration_scopes = sso:account:access

[profile analytics]
sso_session = example
sso_account_id = 456789012345
sso_role_name = Analyst
region = ap-northeast-1
EOF

# The example keys of the AWS documentation, which open nothing.
cat > "$home/.aws/credentials" <<'EOF'
[default]
aws_access_key_id = AKIAIOSFODNN7EXAMPLE
aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY

[ops-mfa]
aws_access_key_id = AKIAI44QH8DHBEXAMPLE
aws_secret_access_key = je7MtGbClwBF/2Zp9Utk/h3yCo8nvbEXAMPLEKEY
EOF

cat > "$home/.config/kurama/config.toml" <<EOF
[auth.github]
kind = "token"
token = "keychain://github"
env_var = "GITHUB_TOKEN"

[api.github]
description = "GitHub REST API"
base_url = "https://api.github.com"
openapi = "https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.2026-03-10.json"

[api.members]
description = "Member API behind API Gateway"
base_url = "https://abc123.execute-api.ap-northeast-1.amazonaws.com/dev"
aws_profile = "dev"

[db.app]
engine = "sqlite"
path = "$home/work/app.sqlite3"

[s3.reports]
aws_profile = "analytics"
bucket = "example-reports"
prefix = "2026/"
EOF
echo '{"github":{"key":"github_pat_ExampleThatOpensNothing"}}' > "$home/keys.json"

cat > "$home/work/orders.csv" <<'EOF'
id,customer,status,amount,ordered_at
1,Aoi,shipped,4200,2026-08-01
2,Haru,pending,1800,2026-08-02
3,Ren,shipped,9600,2026-08-03
4,Sora,cancelled,3000,2026-08-05
5,Yui,shipped,5400,2026-08-08
6,Kai,pending,2500,2026-08-11
7,Mio,shipped,7300,2026-08-15
8,Riku,shipped,6100,2026-08-21
EOF

sqlite3 "$home/work/app.sqlite3" <<'EOF'
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, plan TEXT NOT NULL, created_at TEXT);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers(id), status TEXT, amount INTEGER, ordered_at TEXT);
CREATE VIEW shipped_orders AS SELECT * FROM orders WHERE status = 'shipped';
INSERT INTO customers VALUES
  (1, 'Aoi', 'pro', '2026-01-10'), (2, 'Haru', 'free', '2026-02-03'),
  (3, 'Ren', 'team', '2026-03-22'), (4, 'Sora', 'pro', '2026-05-14');
INSERT INTO orders VALUES
  (1, 1, 'shipped', 4200, '2026-08-01'), (2, 2, 'pending', 1800, '2026-08-02'),
  (3, 3, 'shipped', 9600, '2026-08-03'), (4, 4, 'cancelled', 3000, '2026-08-05'),
  (5, 1, 'shipped', 5400, '2026-08-08');
EOF

echo "sandbox: $root"
