#!/bin/bash
# Tests of scripts/test_changed.py, with no network: each case makes a temporary git repository with a small cargo
# workspace, changes files in it and reads the output of `--dry-run`. No test is built or run.
#
#   bash ci/test_changed_test.sh      # exit 0: every case passed
#
# Needs git, cargo and python3. This file is bash 3.2 (macOS).
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT="$HERE/../scripts/test_changed.py"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/test_changed_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

# the user's git config and a git hook around this test must not reach the temporary repositories
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

FAILED=0
PASSED=0

# --- a case --------------------------------------------------------------------------------------------------------
# plain_tests <prefix> <count>: that many plain tests
plain_tests() {
    local i
    for i in $(seq 1 "$2"); do
        printf '#[test]\nfn %s_%s() {}\n' "$1" "$i"
    done
}

# table_test <name> <count>: one rstest with that many cases
table_test() {
    local i
    echo '#[rstest]'
    for i in $(seq 1 "$2"); do
        echo "#[case($i)]"
    done
    printf 'fn %s(#[case] n: u32) {}\n' "$1"
}

# new_case <name>: a repository with 30 tests, all in crates/demo and committed on main; one of 10 is 3 tests
new_case() {
    NAME=$1
    REPO="$WORK/$NAME"
    BAD=0
    DEMO="$REPO/crates/demo"
    mkdir -p "$DEMO/src/parse" "$DEMO/tests"
    printf '[workspace]\nresolver = "2"\nmembers = ["crates/demo"]\n' >"$REPO/Cargo.toml"
    printf '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n' >"$DEMO/Cargo.toml"
    printf 'mod parse;\n' >"$DEMO/src/lib.rs"
    printf '#[cfg(test)]\nmod tests;\n' >"$DEMO/src/parse.rs"
    table_test parses 6 >"$DEMO/src/parse/tests.rs"
    table_test table 8 >"$DEMO/tests/table.rs"
    plain_tests other 16 >"$DEMO/tests/other.rs"
    (cd "$REPO" && git init -q -b main && git add . &&
        git -c user.name=t -c user.email=t@example.com commit -qm start) || fail "no repository"
}

# run_from <folder of the repository> [argument...]: sets OUT and CODE
run_from() {
    local folder=$1
    shift
    OUT=$(cd "$REPO/$folder" && python3 "$SCRIPT" --dry-run "$@" 2>&1)
    CODE=$?
}

fail() {
    BAD=1
    echo "FAIL $NAME: $1"
}

# expect_everywhere <output> [argument...]: exactly this output from the root and from subfolders
expect_everywhere() {
    local want=$1 folder
    shift
    for folder in . crates crates/demo crates/demo/src/parse; do
        run_from "$folder" "$@"
        [ "$CODE" = 0 ] || fail "exit $CODE from $folder"
        [ "$OUT" = "$want" ] || fail "from $folder
--- wanted
$want
--- got
$OUT"
    done
}

end_case() {
    if [ "$BAD" = 0 ]; then
        PASSED=$((PASSED + 1))
        echo "ok   $NAME"
    else
        FAILED=$((FAILED + 1))
    fi
}

# --- the cases -----------------------------------------------------------------------------------------------------
new_case untracked_test_file
plain_tests fresh 2 >"$DEMO/tests/fresh.rs"
echo '// changed' >>"$DEMO/tests/other.rs"
# both fresh tests, then the last test of other.rs (its lines changed); 15 of other.rs do not fit, and by chance
# comes table.rs with its 8 cases
expect_everywhere "3 tests of 32 (at most one of 10); close to the change but over it: 23
  demo --test other: 1
  demo --test fresh: 2"
end_case

# a changed program with no picks comes back among the programs by chance; its cases count once
new_case changed_program_does_not_fit
echo '// changed' >>"$DEMO/tests/table.rs"
expect_everywhere "3 tests of 30 (at most one of 10); close to the change but over it: 21
  demo --test other: 3"
end_case

# a changed tests.rs is also beside the changed parse.rs; its cases count once
new_case changed_companion_does_not_fit
echo '// changed' >>"$DEMO/src/parse.rs"
echo '// changed' >>"$DEMO/src/parse/tests.rs"
rm "$DEMO/tests/table.rs" "$DEMO/tests/other.rs"
plain_tests more 24 >"$DEMO/src/more.rs"
expect_everywhere "3 tests of 30 (at most one of 10); close to the change but over it: 27
  demo --lib: 3"
end_case

new_case no_change
expect_everywhere "0 tests of 30 (at most one of 10); close to the change but over it: 0"
end_case

echo "test_changed_test: $PASSED passed, $FAILED failed"
[ "$FAILED" = 0 ]
