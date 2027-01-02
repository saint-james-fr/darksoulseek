#!/usr/bin/env bash
# The slskd contract suite against the pinned slskd in Docker, logged out (no Soulseek account): the same cases
# the fast suite runs against FakeSlskd. Run via `just test-contract` or `just verify-release`;
# not in `just check`.
#
# GUARDED. It pulls and runs a Docker image, so it is not something a stray recipe should start. Set
# DSS_ALLOW_NETWORK_TESTS=1 to run it deliberately; without that it refuses, which is the point — there was a window
# where the user had asked for no network tests at all and a gate could otherwise have started one.
#
# `test-contract.sh mock` runs the same cases against the mock slskd of the dev stack (`just test-mock`), plus the
# download one. No Docker and no network, so no guard.
set -euo pipefail

contract() { # <url> <key>
  DSS_SLSKD_CONTRACT_URL="$1" DSS_SLSKD_CONTRACT_KEY="$2" \
    cargo nextest run -p dss-core --test slskd_contract --run-ignored all --no-tests=fail
}

if [[ "${1:-}" == mock ]]; then
  cd "$(dirname "$0")/.."
  port="${DSS_SLSKD_CONTRACT_PORT:-5632}"
  files="$(mktemp -d)"
  MOCK_SLSKD_KEY=contract-mock node web/e2e/mock-services.ts \
    --port "$port" --downloads "$files/downloads" --cache "$files/audio" --logged-out &
  mock=$!
  trap 'kill "$mock" 2>/dev/null || true; rm -rf "$files"' EXIT
  curl --silent --fail --retry 50 --retry-connrefused --retry-delay 1 --output /dev/null "http://127.0.0.1:${port}/mock"
  export DSS_SLSKD_CONTRACT_PEER=mock-flac DSS_SLSKD_CONTRACT_FILE='Music\a.flac' DSS_SLSKD_CONTRACT_SIZE=1
  contract "http://127.0.0.1:${port}" contract-mock
  exit
fi

if [[ "${DSS_ALLOW_NETWORK_TESTS:-}" != "1" ]]; then
  echo "refused: this suite runs Docker and talks to an slskd." >&2
  echo "         set DSS_ALLOW_NETWORK_TESTS=1 to run it on purpose." >&2
  exit 3
fi

# One pin for the sidecar and the contract suite.
version=$(sed -n 's/^version="\(.*\)"$/\1/p' "$(dirname "$0")/../scripts/fetch-slskd.sh")
image="slskd/slskd:${version}"
name="dss-slskd-contract-$$"
port="${DSS_SLSKD_CONTRACT_PORT:-5631}"
key="contract-$(openssl rand -hex 16)"

docker pull --quiet "$image" >/dev/null
# The API inside the container listens on every interface; Docker publishes it on loopback only.
docker run --detach --rm --name "$name" \
  --publish "127.0.0.1:${port}:5030" \
  --env SLSKD_NO_HTTPS=true \
  --env SLSKD_API_KEY="$key" \
  --env SLSKD_NO_VERSION_CHECK=true \
  --env SLSKD_REMOTE_FILE_MANAGEMENT=false \
  "$image" >/dev/null
trap 'docker rm --force "$name" >/dev/null 2>&1 || true' EXIT

url="http://127.0.0.1:${port}"
for _ in $(seq 1 120); do
  if curl --silent --fail --output /dev/null --header "X-API-Key: ${key}" "${url}/api/v0/server"; then
    break
  fi
  sleep 0.5
done
curl --silent --fail --output /dev/null --header "X-API-Key: ${key}" "${url}/api/v0/server" || {
  echo "slskd ${version} did not answer on ${url}" >&2
  docker logs "$name" 2>&1 | tail -20 >&2
  exit 1
}

contract "$url" "$key"
