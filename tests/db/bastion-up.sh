#!/usr/bin/env bash
# Create the throwaway SSM bastion of bastion.yaml and return when it can
# actually answer a statement. One stack, so `bastion-down.sh` removes all of
# it.
#
#   AWS_PROFILE=<a sandbox> tests/db/bastion-up.sh
#
# It costs about $0.012 an hour: a t4g.nano, its 8GiB volume and one public
# IPv4. Session Manager itself is free. Delete it when the check is done.
#
# Every wait says what it is waiting for, how long it has waited and when it
# will give up: a script that prints nothing for four minutes is a script
# nobody lets finish.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
stack=${KURAMA_BASTION_STACK:-kurama-tunnel-test}
# `mysql` is what tests/db/delete-account.sh talks to; `postgresql` is the default because
# the tunnel test reads it.
engine=${KURAMA_BASTION_ENGINE:-postgresql}
# The database is installed at first boot, which is a minute or two of package
# downloads on the smallest Arm instance.
agent_deadline=${KURAMA_BASTION_AGENT_SECONDS:-300}
database_deadline=${KURAMA_BASTION_DATABASE_SECONDS:-600}

started=$(date +%s)
say() { printf '[%3ds] %s\n' "$(($(date +%s) - started))" "$*"; }

say "resolving the current Amazon Linux 2023 image"
# The public SSM parameter that names it is blocked in some accounts, so the
# image is looked up the way every account can.
image=$(aws ec2 describe-images --owners amazon \
  --filters 'Name=name,Values=al2023-ami-2023.*-kernel-6.1-arm64' \
            'Name=state,Values=available' \
  --query 'reverse(sort_by(Images,&CreationDate))[0].ImageId' --output text)
[ -n "$image" ] && [ "$image" != "None" ] || { echo "no Amazon Linux 2023 image" >&2; exit 1; }

say "creating the stack with $engine (about a minute)"
aws cloudformation deploy \
  --stack-name "$stack" \
  --template-file "$here/bastion.yaml" \
  --parameter-overrides "Image=$image" "Engine=$engine" \
  --capabilities CAPABILITY_IAM \
  --no-fail-on-empty-changeset

instance=$(aws cloudformation describe-stacks --stack-name "$stack" \
  --query 'Stacks[0].Outputs[?OutputKey==`InstanceId`].OutputValue' --output text)
say "instance $instance"

# There is no waiter for "the agent registered", so this is a poll; it prints
# its own clock so the wait is visibly bounded.
say "waiting for the SSM agent (up to ${agent_deadline}s)"
until [ "$(aws ssm describe-instance-information \
  --filters "Key=InstanceIds,Values=$instance" \
  --query 'InstanceInformationList[0].PingStatus' --output text 2>/dev/null)" = "Online" ]; do
  if [ $(($(date +%s) - started)) -gt "$agent_deadline" ]; then
    say "the agent never registered; check that the subnet still reaches the internet"
    exit 1
  fi
  sleep 5
done
say "the agent is online"

# The database is waited for *on the instance*, which gives up by itself and
# ends with the log: one command instead of one per attempt.
say "waiting for the database (up to ${database_deadline}s)"
if [ "$engine" = mysql ]; then
  service=mysqld
  count="mysql -ukurama -pfake-client-secret -N -e 'SELECT count(*) FROM app.orders' 2>/dev/null"
else
  service=postgresql
  count="psql -U postgres -h 127.0.0.1 -tAc 'SELECT count(*) FROM orders'"
fi
# It answers before the seed of bastion.yaml has written its rows.
ask="systemctl is-active --quiet $service && rows=\$($count) && [ \"\$rows\" = 4 ]"
parameters=$(mktemp)
trap 'rm -f "$parameters"' EXIT
python3 - "$ask" "$database_deadline" "$parameters" <<'BUILD'
import json, sys
ask, deadline, parameters = sys.argv[1:]
wait = f"""
deadline=$(($(date +%s) + {deadline}))
until {ask}; do
  if [ "$(date +%s)" -ge "$deadline" ]; then
    echo "the database never had its rows; the end of cloud-init:"
    tail -20 /var/log/cloud-init-output.log
    exit 1
  fi
  sleep 5
done
echo "$rows"
"""
json.dump({"commands": [wait]}, open(parameters, "w"))
BUILD
command=$(aws ssm send-command --instance-ids "$instance" \
  --document-name AWS-RunShellScript \
  --parameters "file://$parameters" \
  --query Command.CommandId --output text)
invocation() {
  aws ssm get-command-invocation --command-id "$command" --instance-id "$instance" \
    --query "$1" --output text
}
# `aws ssm wait command-executed` gives up after 100 seconds, whatever the
# command does. A minute more than the command takes is for Systems Manager.
give_up=$(($(date +%s) + database_deadline + 60))
while :; do
  # The invocation is not known in the first moment.
  status=$(invocation Status 2>/dev/null || echo Pending)
  case "$status" in
    Pending | InProgress | Delayed) ;;
    *) break ;;
  esac
  [ "$(date +%s)" -lt "$give_up" ] || break
  sleep 5
done
output=$(invocation StandardOutputContent)
if [ "$status" != Success ]; then
  say "the database did not come up ($status):"
  printf '%s\n' "$output"
  exit 1
fi
say "the database answers: $output rows in orders"

cat <<EOF

the bastion is up. Run the check against it with:

  AWS_PROFILE=<the profile this ran with> \\
  KURAMA_TEST_BASTION=$stack \\
    cargo test --features test-fakes --test real_db db_real_a_tunnel_through

or point a [db.*] section at it:

  [db.sandbox]
  engine = "postgresql"
  host = "localhost"          # as the bastion reaches it
  database = "postgres"
  username = "postgres"
  password = "op://<vault>/<item>/password"   # unread: localhost is trusted
  tls = "disable"

  [db.sandbox.tunnel]
  kind = "ssm"
  aws_profile = "<the profile this ran with>"
  instance_name = "$stack"

then delete it:  tests/db/bastion-down.sh
EOF
