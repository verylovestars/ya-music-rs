#!/usr/bin/env bash
# Run the live tests against the real service, asking for the access token.
#
#   scripts/live-test.sh                 every live test
#   scripts/live-test.sh live_catalog    only these test files
#
# The token is not shown, not saved, and not put on a command line. A YM_TOKEN that is
# already set is used without asking.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

if [[ $# -eq 0 ]]; then
    set -- live_catalog live_stream live_likes live_ynison
fi

targets=()
for name in "$@"; do
    if [[ ! -f "tests/$name.rs" ]]; then
        echo "no such test file: tests/$name.rs" >&2
        exit 2
    fi
    targets+=(--test "$name")
done

echo "live_catalog and live_likes write to the account, and undo what they did."

if [[ -z "${YM_TOKEN:-}" ]]; then
    if [[ ! -t 0 ]]; then
        echo "YM_TOKEN is not set, and there is no terminal to ask on" >&2
        exit 2
    fi
    read -rsp "YM_TOKEN (hidden): " YM_TOKEN
    echo
fi

# A pasted token can bring spaces or a carriage return along.
YM_TOKEN="${YM_TOKEN//[[:space:]]/}"
if [[ -z "$YM_TOKEN" ]]; then
    echo "the token is empty" >&2
    exit 2
fi
export YM_TOKEN

exec cargo test --features ynison --no-fail-fast "${targets[@]}" -- --ignored --nocapture
