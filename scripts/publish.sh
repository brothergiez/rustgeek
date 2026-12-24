#!/usr/bin/env bash
# Publishes the RustGeek crates to crates.io, one at a time, in dependency order.
#
# crates.io accepts a burst of 5 new crates and then one new crate every 10
# minutes, and `cargo publish --workspace` stops at the first 429. This script
# waits out that limit, skips versions that are already published, and can be
# run again after an interruption.
#
#   scripts/publish.sh --dry-run   # check every crate, upload nothing
#   scripts/publish.sh             # publish
set -euo pipefail

dry_run=false
if [[ "${1:-}" == "--dry-run" ]]; then
  dry_run=true
elif [[ $# -gt 0 ]]; then
  echo "usage: scripts/publish.sh [--dry-run]" >&2
  exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

user_agent="rustgeek-publish (https://github.com/brothergiez/rustgeek)"

if [[ -n $(git status --porcelain) ]]; then
  echo "the working tree has uncommitted changes" >&2
  exit 1
fi

order=()
while IFS= read -r crate; do
  order+=("$crate")
done < <(python3 - <<'PY'
import json, subprocess

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"], text=True
))
packages = {
    package["name"]: package
    for package in meta["packages"]
    if package["name"] == "rustgeek" or package["name"].startswith("rustgeek-")
}
pending = set(packages)
ordered = []
while pending:
    ready = sorted(
        name for name in pending
        if all(
            dep["name"] not in pending
            for dep in packages[name]["dependencies"]
            if dep["name"] in packages and dep["kind"] != "dev"
        )
    )
    if not ready:
        raise SystemExit("cycle among: " + ", ".join(sorted(pending)))
    ordered.extend(ready)
    pending.difference_update(ready)
for name in ordered:
    print(name)
PY
)

if [[ ${#order[@]} -eq 0 ]]; then
  echo "no rustgeek crates found" >&2
  exit 1
fi

version=$(python3 - <<'PY'
import json, subprocess
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"], text=True
))
print(next(p["version"] for p in meta["packages"] if p["name"] == "rustgeek"))
PY
)

echo "publishing ${#order[@]} crates at version $version"
# 0 when the URL returns 200, 1 when it returns 404, and retries other failures.
registry_has() {
  local url=$1
  local code=""
  local attempt
  for attempt in 1 2 3 4 5 6; do
    code=$(curl -sS -o /dev/null -w '%{http_code}' -A "$user_agent" "$url" || true)
    if [[ $code == 200 ]]; then
      return 0
    fi
    if [[ $code == 404 ]]; then
      return 1
    fi
    echo "crates.io returned ${code:-nothing} for $url; retrying" >&2
    sleep 10
  done
  echo "could not ask crates.io about $url" >&2
  exit 1
}

published() {
  registry_has "https://crates.io/api/v1/crates/${1}/${version}"
}

crate_exists() {
  registry_has "https://crates.io/api/v1/crates/${1}"
}

if $dry_run; then
  echo "dry run: nothing will be uploaded"
  # `cargo publish --workspace` resolves dependencies on crates.io, so a crate
  # cannot be packaged while a workspace crate it needs is still unpublished.
  for name in "${order[@]}"; do
    blocked=""
    while IFS= read -r dep; do
      if ! published "$dep"; then
        blocked=$dep
        break
      fi
    done < <(python3 - "$name" <<'PY'
import json, subprocess, sys
name = sys.argv[1]
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"], text=True
))
packages = {
    package["name"]
    for package in meta["packages"]
    if package["name"] == "rustgeek" or package["name"].startswith("rustgeek-")
}
package = next(item for item in meta["packages"] if item["name"] == name)
for dep in package["dependencies"]:
    if dep["name"] in packages and dep["kind"] != "dev":
        print(dep["name"])
PY
)
    if [[ -n $blocked ]]; then
      echo "skip $name: $blocked $version is not on crates.io yet"
      continue
    fi
    echo "package $name $version"
    cargo publish -p "$name" --dry-run --locked
  done
  exit 0
fi

# Seconds to wait after a 429. The response names the time to try again.
retry_after() {
  python3 - "$1" <<'PY'
import datetime, email.utils, re, sys
text = sys.argv[1]
match = re.search(r"try again after ([^.]+(?:GMT|UTC)?)", text)
if not match:
    print(600)
    raise SystemExit
when = email.utils.parsedate_to_datetime(match.group(1).strip())
if when.tzinfo is None:
    when = when.replace(tzinfo=datetime.timezone.utc)
delay = int((when - datetime.datetime.now(datetime.timezone.utc)).total_seconds()) + 15
print(max(delay, 30))
PY
}

new_published=0
for name in "${order[@]}"; do
  if published "$name"; then
    echo "skip $name $version: already on crates.io"
    continue
  fi

  is_new=false
  if ! crate_exists "$name"; then
    is_new=true
  fi

  echo "publish $name $version"
  while true; do
    set +e
    output=$(cargo publish -p "$name" --locked 2>&1)
    status=$?
    set -e
    printf '%s\n' "$output"
    if [[ $status -eq 0 ]]; then
      break
    fi
    if grep -qiE 'already (uploaded|exists)|crate version .* is already uploaded' <<<"$output"; then
      echo "$name $version is already uploaded"
      break
    fi
    if grep -qiE '429|Too Many Requests|rate limit' <<<"$output"; then
      delay=$(retry_after "$output")
      echo "rate limited; waiting ${delay}s before retrying $name"
      sleep "$delay"
      continue
    fi
    if grep -qiE 'Could not resolve host|Couldn.t resolve host|failed to fetch|network|timed out|connection reset|error sending request' <<<"$output"; then
      echo "network error; waiting 30s before retrying $name"
      sleep 30
      continue
    fi
    echo "publishing $name failed" >&2
    exit "$status"
  done

  # The index must list the crate before a dependent crate can be published.
  for _ in $(seq 1 30); do
    published "$name" && break
    sleep 10
  done
  if ! published "$name"; then
    echo "$name $version did not appear on crates.io" >&2
    exit 1
  fi

  if $is_new; then
    new_published=$((new_published + 1))
  fi
done

echo "published $version"
