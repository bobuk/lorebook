#!/bin/bash
# Tests of scripts/homebrew.sh, with no network: each case builds a temporary copy of the files the script reads
# (Cargo.toml, packaging/homebrew/lorebook.rb.in) and puts a stub `gh` first in PATH. The stub logs its calls and
# answers from the case's scenario files: the GitHub release and the Homebrew tap.
#
#   bash ci/homebrew_test.sh      # exit 0: every case passed
#
# The script runs under /bin/bash (bash 3.2 on macOS); this file is bash 3.2 too.
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT="$HERE/../scripts/homebrew.sh"
TEMPLATE="$HERE/../packaging/homebrew/lorebook.rb.in"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/homebrew_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

V=1.2.3
TARGETS="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin"
TAP_ENDPOINT=repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb
OLD_SHA=5555555555555555555555555555555555555555
FAKE_GH_TOKEN=ghp_FAKEghTOKENvalue0001 # must never reach the output

FAILED=0
PASSED=0

# --- the stub ------------------------------------------------------------------------------------------------------
BIN="$WORK/bin"
mkdir -p "$BIN"

cat >"$BIN/gh" <<'EOF'
#!/bin/bash
S=$STUB_STATE
echo "gh $*" >>"$S/log"
case "$1 $2" in
    "release view")
        [ "$3" = "v$STUB_VERSION" ] && [ -f "$S/assets" ] || { echo "release not found" >&2; exit 1; }
        if [ -f "$S/draft" ]; then echo "draft=true prerelease=false"; else echo "draft=false prerelease=false"; fi
        cat "$S/assets" ;;
    "release download")
        # release download v<version> --repo <repo> --pattern <asset> --output -
        [ "$6 $8 $9" = "--pattern --output -" ] || exit 98
        grep -Fqx "$7" "$S/assets" || { echo "no assets match the file pattern" >&2; exit 1; }
        archive=${7%.sha256}
        printf '%s  %s\n' "$(printf '%s' "$archive" | shasum -a 256 | cut -c1-64)" "$archive" ;;
    "api repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb")
        [ -f "$S/tap_error" ] && { echo "gh: Server Error (HTTP 502)" >&2; exit 1; }
        [ -f "$S/tap_formula" ] || { echo '{"message":"Not Found","status":"404"}'; echo "gh: Not Found (HTTP 404)" >&2; exit 1; }
        case "$3" in
            --jq) cat "$S/tap_sha" ;;
            -H) cat "$S/tap_formula" ;;
            *) exit 98 ;;
        esac ;;
    "api -X")
        # api -X PUT <tap endpoint> -f message=... -f content=<base64> [-f sha=...] --jq .commit.sha
        [ "$3 $4" = "PUT repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb" ] || exit 98
        shift 4
        : >"$S/put"
        while [ $# -gt 0 ]; do
            case "$1" in
                -f) echo "$2" >>"$S/put"; shift 2 ;;
                *) shift ;;
            esac
        done
        sed -n 's/^content=//p' "$S/put" | base64 --decode >"$S/tap_formula"
        echo 3333333333333333333333333333333333333333 >"$S/tap_sha"
        echo 4444444444444444444444444444444444444444 ;;
    *) echo "stub gh: unexpected: $*" >&2; exit 99 ;;
esac
EOF
chmod +x "$BIN"/*

# --- a case --------------------------------------------------------------------------------------------------------

# new_case NAME: a fresh copy of the files and a published release of $V with its 4 archives and their .sha256
new_case() {
    CASE_NAME=$1
    CASE="$WORK/$1/repo"
    STATE="$WORK/$1/state"
    mkdir -p "$CASE/scripts" "$CASE/packaging/homebrew" "$STATE"
    cp "$SCRIPT" "$CASE/scripts/homebrew.sh"
    cp "$TEMPLATE" "$CASE/packaging/homebrew/lorebook.rb.in"
    cat >"$CASE/Cargo.toml" <<EOF
[workspace]
members = ["crates/lorebook-core", "crates/lorebook"]

[workspace.package]
version = "$V"
license = "MIT"
repository = "https://github.com/bobuk/lorebook"

[workspace.dependencies]
lorebook-core = { path = "crates/lorebook-core", version = "$V" }
EOF
    : >"$STATE/log"
    for t in $TARGETS; do
        echo "lb-v$V-$t.tar.gz"
        echo "lb-v$V-$t.tar.gz.sha256"
    done >"$STATE/assets"
}

# the formula of $V: the case's template with the version and the stub's sha256 of each archive
expected_formula() {
    local t sum
    set -- -e "s/@VERSION@/$V/g"
    for t in $TARGETS; do
        sum=$(printf '%s' "lb-v$V-$t.tar.gz" | shasum -a 256 | cut -c1-64)
        set -- "$@" -e "s/@SHA256_$(printf '%s' "$t" | tr 'a-z-' 'A-Z_')@/$sum/g"
    done
    sed "$@" "$CASE/packaging/homebrew/lorebook.rb.in"
}

current_formula() {
    expected_formula >"$STATE/tap_formula"
    echo "$OLD_SHA" >"$STATE/tap_sha"
}

stale_formula() {
    expected_formula | sed "s/v$V/v0.0.1/g" >"$STATE/tap_formula"
    echo "$OLD_SHA" >"$STATE/tap_sha"
}

# run the script in the case with arguments $@; sets OUT (stdout and stderr) and CODE
run_script() {
    OUT=$(cd "$CASE" && env -i PATH="$BIN:/usr/bin:/bin" HOME="$WORK/$CASE_NAME" TMPDIR="${TMPDIR:-/tmp}" \
        STUB_STATE="$STATE" STUB_VERSION="$V" GH_TOKEN="$FAKE_GH_TOKEN" \
        /bin/bash "$CASE/scripts/homebrew.sh" "$@" 2>&1)
    CODE=$?
}

CASE_OK=1
fail() {
    echo "  FAIL ($CASE_NAME): $*"
    CASE_OK=0
}
expect_code() { [ "$CODE" = "$1" ] || fail "exit $CODE, want $1"; }
expect_nonzero() { [ "$CODE" != 0 ] || fail "exit 0, want non-0"; }
expect_out() { echo "$OUT" | grep -Fq -- "$1" || fail "output lacks: $1"; }
expect_no_log() { ! grep -Fq -- "$1" "$STATE/log" || fail "unexpected call: $1"; }
puts() { grep -c "^gh api -X PUT $TAP_ENDPOINT" "$STATE/log"; }

# the tap got exactly the formula of $V, in one PUT with the commit message (and the sha of the file it replaced, $1)
expect_formula_written() {
    [ "$(puts)" = 1 ] || fail "want one PUT of the formula, got $(puts)"
    grep -Fqx "message=chore(lorebook): update formula to $V" "$STATE/put" 2>/dev/null || fail "PUT without the message"
    if [ -n "$1" ]; then
        grep -Fqx "sha=$1" "$STATE/put" || fail "PUT without sha=$1"
    else
        ! grep -q '^sha=' "$STATE/put" || fail "PUT of a new file with a sha"
    fi
    expected_formula >"$STATE/expected.rb"
    cmp -s "$STATE/expected.rb" "$STATE/tap_formula" || fail "the tap's formula is not the rendered one"
    grep -Fq "lorebook/releases/download/v$V/lb-v$V-aarch64-apple-darwin.tar.gz" "$STATE/tap_formula" ||
        fail "the formula lacks the url of the aarch64-apple-darwin archive"
    grep -Fq "sha256 \"$(printf '%s' "lb-v$V-aarch64-apple-darwin.tar.gz" | shasum -a 256 | cut -c1-64)\"" \
        "$STATE/tap_formula" || fail "the formula lacks the sha256 of the aarch64-apple-darwin archive"
    ! grep -q '@' "$STATE/tap_formula" || fail "a placeholder is left in the formula"
}

end_case() {
    echo "$OUT" | grep -Fq -- "$FAKE_GH_TOKEN" && fail "a secret value is in the output"
    if [ "$CASE_OK" = 1 ]; then
        PASSED=$((PASSED + 1))
        echo "ok   $CASE_NAME"
    else
        FAILED=$((FAILED + 1))
        echo "--- output of $CASE_NAME (exit $CODE):"
        echo "$OUT" | sed 's/^/  | /'
        echo "--- calls:"
        sed 's/^/  | /' "$STATE/log"
    fi
    CASE_OK=1
}

# --- the cases -----------------------------------------------------------------------------------------------------

new_case print
run_script
expect_code 0
[ "$OUT" = "$(expected_formula)" ] || fail "the printed formula is not the rendered one"
expect_no_log "contents/Formula"
end_case

# a stale formula is replaced in one PUT; a second run finds it current and writes nothing
new_case stale_then_current
stale_formula
run_script --check
expect_code 1
expect_out "Formula/lorebook.rb is stale"
run_script --publish
expect_code 0
expect_out "HOMEBREW_UPDATED bobuk-io/homebrew-tap Formula/lorebook.rb $V"
expect_formula_written "$OLD_SHA"
run_script --publish
expect_code 0
expect_out "Formula/lorebook.rb is current (v$V)"
[ "$(puts)" = 1 ] || fail "a second run wrote again"
run_script --check
expect_code 0
end_case

new_case already_current
current_formula
run_script --publish
expect_code 0
expect_out "Formula/lorebook.rb is current (v$V)"
expect_no_log "api -X PUT"
end_case

# the tap has no formula yet: the PUT creates it (no sha)
new_case missing_in_tap
run_script --check
expect_code 1
expect_out "has no Formula/lorebook.rb"
run_script --publish
expect_code 0
expect_formula_written ""
end_case

new_case missing_sha256
stale_formula
grep -Fvx "lb-v$V-x86_64-apple-darwin.tar.gz.sha256" "$STATE/assets" >"$STATE/assets.new"
mv "$STATE/assets.new" "$STATE/assets"
run_script --publish
expect_nonzero
expect_out "lacks: lb-v$V-x86_64-apple-darwin.tar.gz.sha256"
expect_no_log "release download"
expect_no_log "api -X PUT"
end_case

new_case missing_archive
stale_formula
grep -Fvx "lb-v$V-aarch64-unknown-linux-gnu.tar.gz" "$STATE/assets" >"$STATE/assets.new"
mv "$STATE/assets.new" "$STATE/assets"
run_script --publish
expect_nonzero
expect_out "lacks: lb-v$V-aarch64-unknown-linux-gnu.tar.gz"
expect_no_log "api -X PUT"
end_case

new_case draft_release
stale_formula
touch "$STATE/draft"
run_script --publish
expect_nonzero
expect_out "is a draft"
expect_no_log "api -X PUT"
end_case

new_case no_release
stale_formula
rm -f "$STATE/assets"
run_script --publish
expect_nonzero
expect_out "cannot read the GitHub release v$V"
expect_no_log "api -X PUT"
end_case

# an error reading the tap is not a missing formula: nothing is written
new_case tap_read_error
touch "$STATE/tap_error"
run_script --publish
expect_nonzero
expect_out "HTTP 502"
expect_no_log "api -X PUT"
end_case

new_case usage
run_script --bogus
expect_nonzero
expect_out "usage: scripts/homebrew.sh"
end_case

# the repository's own Cargo.toml and template render a formula of its version
SAVED_V=$V
V=$(awk '/^\[/ { on = ($0 == "[workspace.package]") } on && /^version/ { gsub(/[^0-9A-Za-z.+-]|version/, ""); print; exit }' \
    "$HERE/../Cargo.toml")
new_case repository_files
cp "$HERE/../Cargo.toml" "$CASE/"
for t in $TARGETS; do
    echo "lb-v$V-$t.tar.gz"
    echo "lb-v$V-$t.tar.gz.sha256"
done >"$STATE/assets"
run_script
expect_code 0
[ "$OUT" = "$(expected_formula)" ] || fail "the printed formula is not the rendered one"
echo "$OUT" | grep -Fq "lb-v$V-x86_64-unknown-linux-gnu.tar.gz" || fail "no url of version $V"
end_case
V=$SAVED_V

new_case no_secrets_in_script
grep -Eq '^[^#]*set -x|^[^#]*set -o xtrace' "$SCRIPT" && fail "the script turns tracing on"
grep -Eq '^[^#]*(credentials|printenv|declare -p|export -p)' "$SCRIPT" &&
    fail "the script reads credentials or prints the environment"
CODE=0
OUT=""
end_case

echo "homebrew_test: $PASSED passed, $FAILED failed"
[ "$FAILED" = 0 ]
