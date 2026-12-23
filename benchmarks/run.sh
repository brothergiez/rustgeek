#!/usr/bin/env bash
# Load comparison of ForgeApi, Axum, Actix Web, Fastify and ASP.NET Core.
#
# Needs cargo, oha (`cargo install oha`), Node.js and the .NET 9 SDK.
# Writes one line per server and scenario, tab separated:
# server, scenario, requests per second, p50 ms, p99 ms, success rate.
#
#   benchmarks/run.sh > results.tsv
set -euo pipefail
cd "$(dirname "$0")"

DURATION=${DURATION:-15s}
WARMUP=${WARMUP:-5s}
CONNECTIONS=${CONNECTIONS:-128}
ROUNDS=${ROUNDS:-3}
OHA=${OHA:-oha}
SERVERS=${SERVERS:-"forgeapi axum actix fastify aspnet"}

echo "building servers" >&2
(cd rust && cargo build --release -q)
(cd fastify && npm install --silent --no-fund --no-audit)
(cd aspnet && dotnet build -c Release --nologo -v quiet >&2)

items=$(node -e 'console.log(JSON.stringify(Array.from({length: 20}, (_, id) => ({id, name: "item-" + id, active: true}))))')

start() {
  case $1 in
    forgeapi) rust/target/release/forgeapi >&2 & port=18080 ;;
    axum) rust/target/release/axum >&2 & port=18081 ;;
    actix) rust/target/release/actix >&2 & port=18082 ;;
    fastify) node fastify/server.js >&2 & port=18083 ;;
    aspnet) dotnet aspnet/bin/Release/net9.0/aspnet.dll >&2 & port=18084 ;;
  esac
  pid=$!
  for _ in $(seq 100); do
    curl -sf "http://127.0.0.1:$port/plaintext" >/dev/null && return
    sleep 0.1
  done
  echo "$1 did not start" >&2
  exit 1
}

stop() {
  # Node's workers are children of the process started here.
  pkill -P "$pid" 2>/dev/null || true
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}
trap stop EXIT

load() {
  local scenario=$1 duration=$2
  local url="http://127.0.0.1:$port"
  case $scenario in
    plaintext | json) set -- "$url/$scenario" ;;
    path) set -- "$url/users/12345" ;;
    post-json) set -- -m POST -H "content-type: application/json" -d "$items" "$url/items" ;;
  esac
  "$OHA" --no-tui --output-format json -z "$duration" -c "$CONNECTIONS" "$@"
}

# Servers alternate within each round, so that drift in the machine's load
# affects them all alike.
for round in $(seq "$ROUNDS"); do
  for server in $SERVERS; do
    start "$server"
    for scenario in plaintext json path post-json; do
      load "$scenario" "$WARMUP" >/dev/null
      load "$scenario" "$DURATION" | node -e '
        const r = JSON.parse(require("fs").readFileSync(0, "utf8"))
        const [server, scenario] = process.argv.slice(1)
        const ms = (s) => (s * 1000).toFixed(2)
        console.log([server, scenario, r.summary.requestsPerSec.toFixed(0),
          ms(r.latencyPercentiles.p50), ms(r.latencyPercentiles.p99),
          r.summary.successRate.toFixed(4)].join("\t"))
      ' "$server" "$scenario"
    done
    stop
  done
  echo "round $round done" >&2
done
