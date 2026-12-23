#!/bin/bash
# Tests of scripts/release_next.sh, with no network: each case builds a temporary copy of the files the script and
# scripts/homebrew.sh read (Cargo.toml, Cargo.lock, CHANGELOG.md, packaging/homebrew/lorebook.rb.in) and puts stub `git`, `gh`, `cargo`, `curl` and `sleep` first in PATH. The stubs
# log their calls and answer from the case's scenario files; the stub `gh` also plays the Homebrew tap. The cases of
# scripts/homebrew.sh on its own are in ci/homebrew_test.sh.
#
#   bash ci/release_next_test.sh      # exit 0: every case passed
#
# The script runs under /bin/bash (bash 3.2 on macOS); this file is bash 3.2 too.
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT="$HERE/../scripts/release_next.sh"
HOMEBREW_SCRIPT="$HERE/../scripts/homebrew.sh"
TEMPLATE="$HERE/../packaging/homebrew/lorebook.rb.in"
TAP_ENDPOINT=repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb
WORK=$(mktemp -d "${TMPDIR:-/tmp}/release_next_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

V=1.2.3
HEAD_SHA=1111111111111111111111111111111111111111
OTHER_SHA=2222222222222222222222222222222222222222
RUN_URL=https://github.com/bobuk/lorebook/actions/runs/4242
CI_URL=https://github.com/bobuk/lorebook/actions/runs/5151
CI_OLD_URL=https://github.com/bobuk/lorebook/actions/runs/5050
TARGETS="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin"
ALL_CRATES="lorebook-core lorebook"

# fake secrets: their values must never reach the output
FAKE_GH_TOKEN=ghp_FAKEghTOKENvalue0001
FAKE_REGISTRY_TOKEN=cioFAKEregistryTOKEN0002
FAKE_CREDENTIALS_TOKEN=cioFAKEcredentialsFILE0003

FAILED=0
PASSED=0

# --- the stubs -----------------------------------------------------------------------------------------------------
BIN="$WORK/bin"
mkdir -p "$BIN"

# like the CM deploy checkout: no remote at all, so anything that talks to a remote fails
cat >"$BIN/git" <<'EOF'
#!/bin/bash
S=$STUB_STATE
echo "git $*" >>"$S/log"
case "$1" in
    status) [ -f "$S/dirty" ] && echo " M Cargo.toml"; exit 0 ;;
    rev-parse)
        case "$*" in
            "rev-parse HEAD") echo "$STUB_HEAD" ;;
            *) exit 1 ;;
        esac ;;
    fetch | ls-remote | push | pull)
        echo "fatal: 'origin' does not appear to be a git repository" >&2
        exit 128 ;;
    *) echo "stub git: unexpected: $*" >&2; exit 99 ;;
esac
EOF

cat >"$BIN/gh" <<'EOF'
#!/bin/bash
S=$STUB_STATE
echo "gh $*" >>"$S/log"
case "$1 $2" in
    "api repos/bobuk/lorebook/git/ref/tags/v$STUB_VERSION")
        [ -f "$S/tag_api_error" ] && { echo "gh: Server Error (HTTP 502)" >&2; exit 1; }
        if [ -f "$S/remote_tag_annotated" ]; then echo "tag 9999999999999999999999999999999999999999"; exit 0; fi
        [ -f "$S/remote_tag" ] || { echo "gh: Not Found (HTTP 404)" >&2; exit 1; }
        echo "commit $(cat "$S/remote_tag")" ;;
    "api repos/bobuk/lorebook/git/tags/9999999999999999999999999999999999999999")
        echo "commit $(cat "$S/remote_tag_annotated")" ;;
    "api repos/bobuk/lorebook/compare/"*)
        if [ -f "$S/not_on_main" ]; then echo diverged; else echo ahead; fi ;;
    "api repos/bobuk/lorebook/git/refs")
        # -f ref=refs/tags/v<version> -f sha=<sha>
        [ "$4" = "ref=refs/tags/v$STUB_VERSION" ] || exit 98
        echo "${6#sha=}" >"$S/remote_tag"
        echo "refs/tags/v$STUB_VERSION" ;;
    "release view")
        [ -f "$S/release_error" ] && { echo "HTTP 502: Bad Gateway" >&2; exit 1; }
        [ -f "$S/assets" ] || { echo "release not found" >&2; exit 1; }
        case "$*" in
            *isDraft*)
                if [ -f "$S/draft" ]; then echo "draft=true prerelease=false"; else echo "draft=false prerelease=false"; fi ;;
        esac
        cat "$S/assets" ;;
    "release download")
        # release download v<version> --repo <repo> --pattern <asset> --output -
        [ "$6 $8 $9" = "--pattern --output -" ] || exit 98
        grep -Fqx "$7" "$S/assets" 2>/dev/null || { echo "no assets match the file pattern" >&2; exit 1; }
        archive=${7%.sha256}
        printf '%s  %s\n' "$(printf '%s' "$archive" | shasum -a 256 | cut -c1-64)" "$archive" ;;
    "api repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb")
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
        [ -f "$S/put_noop" ] && exit 0
        sed -n 's/^content=//p' "$S/put" | base64 --decode >"$S/tap_formula"
        echo 3333333333333333333333333333333333333333 >"$S/tap_sha"
        echo 4444444444444444444444444444444444444444 ;;
    "api repos/bobuk/lorebook/actions/workflows/ci.yml/runs?head_sha="*"&event=push&branch=main")
        # each look takes the next line of `ci` (the last one stays): `error`, `none`, or the rows, split by `|`
        [ -s "$S/ci" ] || exit 0
        look=$(head -n 1 "$S/ci")
        if [ "$(grep -c '' "$S/ci")" -gt 1 ]; then sed 1d "$S/ci" >"$S/ci.next" && mv "$S/ci.next" "$S/ci"; fi
        case "$look" in
            error) echo "gh: Server Error (HTTP 503)" >&2; exit 1 ;;
            none) exit 0 ;;
            *) printf '%s\n' "$look" | tr '|' '\n' ;;
        esac ;;
    "run list")
        # with run_late, the run shows up on the second look, as a just-pushed tag's run may
        if [ -f "$S/run_late" ]; then rm -f "$S/run_late"; exit 0; fi
        [ -f "$S/run" ] && cat "$S/run"
        exit 0 ;;
    "run watch")
        code=$(cat "$S/watch_exit" 2>/dev/null || echo 0)
        if [ "$code" = 0 ]; then
            cp "$S/all_assets" "$S/assets" # the workflow made the release
        fi
        exit "$code" ;;
    *) echo "stub gh: unexpected: $*" >&2; exit 99 ;;
esac
EOF

cat >"$BIN/cargo" <<'EOF'
#!/bin/bash
S=$STUB_STATE
echo "cargo $*" >>"$S/log"
case "$1" in
    fmt | clippy | test | package)
        [ "$1" = "$(cat "$S/check_fails" 2>/dev/null)" ] && exit 1
        exit 0 ;;
    nextest)
        [ -f "$S/no_nextest" ] && { echo "error: no such command: \`nextest\`" >&2; exit 101; }
        exit 0 ;;
    publish)
        [ "$2" = -p ] || exit 98
        [ "$3" = "$(cat "$S/publish_fails" 2>/dev/null)" ] && { echo "error: failed to publish" >&2; exit 101; }
        echo "$3" >>"$S/pending"   # in the index after one more look
        echo "    Uploading $3 v$STUB_VERSION" ;;
    *) echo "stub cargo: unexpected: $*" >&2; exit 99 ;;
esac
EOF

cat >"$BIN/curl" <<'EOF'
#!/bin/bash
S=$STUB_STATE
# curl -sS --retry 2 --max-time 60 -o <file> -w '%{http_code}' <url>
out=""
url=""
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift 2 ;;
        --retry | --max-time | -w) shift 2 ;;
        *) url=$1; shift ;;
    esac
done
echo "curl $url" >>"$S/log"
[ -f "$S/index_down" ] && { printf 000; exit 6; }
[ -f "$S/index_503" ] && { printf 503; exit 0; }
crate=${url##*/}
[ "$url" = "https://index.crates.io/lo/re/$crate" ] || { echo "stub curl: unexpected: $url" >&2; exit 99; }
if grep -qx "$crate" "$S/index"; then
    printf '{"name":"%s","vers":"0.0.1","deps":[]}\n{"name":"%s","vers":"%s","deps":[]}\n' \
        "$crate" "$crate" "$STUB_VERSION" >"$out"
    printf 200
    exit 0
fi
if grep -qx "$crate" "$S/pending"; then echo "$crate" >>"$S/index"; fi
if [ -f "$S/new_crates" ]; then printf 404; exit 0; fi
printf '{"name":"%s","vers":"0.0.1","deps":[]}\n' "$crate" >"$out" # only an older version
printf 200
EOF

cat >"$BIN/sleep" <<'EOF'
#!/bin/bash
echo "sleep $*" >>"$STUB_STATE/log"
EOF

chmod +x "$BIN"/*

# --- a case --------------------------------------------------------------------------------------------------------

# new_case NAME: a fresh copy of the files and a fresh scenario; sets CASE (the copy) and STATE (the scenario)
new_case() {
    CASE_NAME=$1
    CASE="$WORK/$1/repo"
    STATE="$WORK/$1/state"
    mkdir -p "$CASE/scripts" "$CASE/packaging/homebrew" "$STATE" "$WORK/$1/home/.cargo"
    cp "$SCRIPT" "$CASE/scripts/release_next.sh"
    cp "$HOMEBREW_SCRIPT" "$CASE/scripts/homebrew.sh"
    cp "$TEMPLATE" "$CASE/packaging/homebrew/lorebook.rb.in"
    cat >"$CASE/Cargo.toml" <<EOF
[workspace]
members = ["crates/lorebook-core", "crates/lorebook"]
resolver = "3"

[workspace.package]
version = "$V"
edition = "2024"
license = "MIT"
repository = "https://github.com/bobuk/lorebook"

[workspace.dependencies]
lorebook-core = { path = "crates/lorebook-core", version = "$V" }
serde = { version = "1", features = ["derive"] }
EOF
    printf '# Changelog\n\n## %s\n\nSomething new.\n\n## 0.0.1\n\nThe first.\n' "$V" >"$CASE/CHANGELOG.md"
    cat >"$CASE/Cargo.lock" <<EOF
version = 4

[[package]]
name = "anyhow"
version = "1.0.105"

[[package]]
name = "lorebook"
version = "$V"
dependencies = [
 "anyhow",
 "lorebook-core",
]

[[package]]
name = "lorebook-core"
version = "$V"
EOF
    printf '[registry]\ntoken = "%s"\n' "$FAKE_CREDENTIALS_TOKEN" >"$WORK/$1/home/.cargo/credentials.toml"
    : >"$STATE/log"
    : >"$STATE/index"
    : >"$STATE/pending"
    for t in $TARGETS; do
        echo "lb-v$V-$t.tar.gz"
        echo "lb-v$V-$t.tar.gz.sha256"
    done >"$STATE/all_assets"
    echo "4242 $RUN_URL" >"$STATE/run"
}

# the formula of $V the tap must get: the case's template with the version and the stub's sha256 of each archive
expected_formula() {
    local t sum
    set -- -e "s/@VERSION@/$V/g"
    for t in $TARGETS; do
        sum=$(printf '%s' "lb-v$V-$t.tar.gz" | shasum -a 256 | cut -c1-64)
        set -- "$@" -e "s/@SHA256_$(printf '%s' "$t" | tr 'a-z-' 'A-Z_')@/$sum/g"
    done
    sed "$@" "$CASE/packaging/homebrew/lorebook.rb.in"
}

# the tap has a formula of another version
stale_formula() {
    expected_formula | sed "s/v$V/v0.0.1/g" >"$STATE/tap_formula"
    echo 5555555555555555555555555555555555555555 >"$STATE/tap_sha"
}

# scenario helpers
released_everywhere() {
    echo "$HEAD_SHA" >"$STATE/remote_tag"
    cp "$STATE/all_assets" "$STATE/assets"
    for c in $ALL_CRATES; do echo "$c"; done >"$STATE/index"
    expected_formula >"$STATE/tap_formula"
    echo 6666666666666666666666666666666666666666 >"$STATE/tap_sha"
}

# the tap got exactly the formula of $V, in one PUT with the commit message (and the sha of the file it replaced, $1)
expect_formula_written() {
    [ "$(grep -c "^gh api -X PUT $TAP_ENDPOINT" "$STATE/log")" = 1 ] || fail "want one PUT of the formula"
    grep -Fqx "message=chore(lorebook): update formula to $V" "$STATE/put" 2>/dev/null || fail "PUT without the message"
    if [ -n "${1:-}" ]; then
        grep -Fqx "sha=$1" "$STATE/put" || fail "PUT without sha=$1"
    else
        ! grep -q '^sha=' "$STATE/put" || fail "PUT of a new file with a sha"
    fi
    expected_formula >"$STATE/expected.rb"
    cmp -s "$STATE/expected.rb" "$STATE/tap_formula" || fail "the tap's formula is not the rendered one"
    grep -q '@' "$STATE/tap_formula" && fail "a placeholder is left in the formula"
    grep -Fq "sha256 \"$(printf '%s' "lb-v$V-aarch64-apple-darwin.tar.gz" | shasum -a 256 | cut -c1-64)\"" \
        "$STATE/tap_formula" || fail "the formula lacks the sha256 of the aarch64-apple-darwin archive"
    return 0
}

# run the script in the case (extra VAR=value arguments go into its environment); sets OUT (stdout and stderr) and CODE
run_script() {
    OUT=$(cd "$CASE" && env -i \
        PATH="${CASE_BIN:-$BIN}:/usr/bin:/bin" \
        HOME="$WORK/$CASE_NAME/home" \
        TMPDIR="${TMPDIR:-/tmp}" \
        STUB_STATE="$STATE" STUB_VERSION="$V" STUB_HEAD="$HEAD_SHA" \
        GH_TOKEN="$FAKE_GH_TOKEN" CARGO_REGISTRY_TOKEN="$FAKE_REGISTRY_TOKEN" \
        RELEASE_POLL_SECONDS=1 RELEASE_RUN_APPEAR_TIMEOUT=5 RELEASE_CI_APPEAR_TIMEOUT=3 RELEASE_CI_TIMEOUT=4 \
        RELEASE_INDEX_TIMEOUT=5 \
        "$@" /bin/bash "$CASE/scripts/release_next.sh" 2>&1)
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
expect_log() { grep -Fq -- "$1" "$STATE/log" || fail "no call: $1"; }
expect_calls() { # COUNT PREFIX: that many calls start with it
    local n
    n=$(grep -c "^$2" "$STATE/log")
    [ "$n" = "$1" ] || fail "$n calls of '$2', want $1"
}
expect_no_log() { ! grep -Fq -- "$1" "$STATE/log" || fail "unexpected call: $1"; }
no_secrets() {
    local s
    for s in "$FAKE_GH_TOKEN" "$FAKE_REGISTRY_TOKEN" "$FAKE_CREDENTIALS_TOKEN"; do
        echo "$OUT" | grep -Fq -- "$s" && fail "a secret value is in the output"
    done
    return 0
}
end_case() {
    no_secrets
    # the deploy checkout has no remote: git must never be asked to reach one
    grep -Eq '^git (fetch|ls-remote|push|pull|remote)' "$STATE/log" && fail "the script used a git remote"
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

new_case already_released
released_everywhere
run_script
expect_code 0
expect_out "NOTHING_TO_RELEASE v$V"
expect_out "Formula/lorebook.rb is current (v$V)"
expect_no_log "cargo publish"
expect_no_log "git/refs"
expect_no_log "api -X PUT"
end_case

# out everywhere but the tap has the formula of another version: only stage homebrew runs
new_case formula_stale
released_everywhere
stale_formula
run_script
expect_code 0
expect_out "RELEASED v$V (only the Homebrew formula was stale)"
expect_out "HOMEBREW_UPDATED bobuk-io/homebrew-tap Formula/lorebook.rb $V"
echo "$OUT" | grep -Eq '^==> \[[0-9][0-9]:[0-9][0-9]\] homebrew$' || fail "no '==> [mm:ss] homebrew' header"
echo "$OUT" | grep -Fq NOTHING_TO_RELEASE && fail "NOTHING_TO_RELEASE with a stale formula"
expect_formula_written 5555555555555555555555555555555555555555
expect_no_log "cargo test"
expect_no_log "cargo publish"
expect_no_log "git/refs"
expect_no_log "/compare/"
end_case

# refused for the version files, before GitHub or crates.io is asked anything
expect_refused_by_files() {
    expect_code 1
    expect_out "$1"
    [ ! -s "$STATE/log" ] || fail "called something before the version files were checked"
}

new_case dependency_version_mismatch
sed -i.bak '/^lorebook-core = /s/version = "[^"]*"/version = "1.2.2"/' "$CASE/Cargo.toml"
run_script
expect_refused_by_files "Cargo.toml: [workspace.dependencies] lorebook-core has version '1.2.2'"
end_case

for c in $ALL_CRATES; do
    new_case "lock_mismatch_$c"
    awk -v name="$c" '$0 == "name = \"" name "\"" { print; getline; print "version = \"1.2.2\""; next } { print }' \
        "$CASE/Cargo.lock" >"$CASE/Cargo.lock.new"
    mv "$CASE/Cargo.lock.new" "$CASE/Cargo.lock"
    run_script
    expect_refused_by_files "Cargo.lock: $c has version '1.2.2', Cargo.toml has '$V'"
    end_case
done

new_case no_changelog_section
printf '# Changelog\n\n## Unreleased\n\nSomething new.\n' >"$CASE/CHANGELOG.md"
run_script
expect_refused_by_files "CHANGELOG.md: the newest section is '## none'"
end_case

# the changelog is a version ahead: Cargo.toml was forgotten
new_case changelog_ahead
printf '# Changelog\n\n## 1.2.4\n\nNew.\n\n## %s\n\nOld.\n' "$V" >"$CASE/CHANGELOG.md"
run_script
expect_refused_by_files "CHANGELOG.md: the newest section is '## 1.2.4', Cargo.toml has '$V'"
end_case

# notes for the next version may stand above the released one
new_case changelog_unreleased_above
released_everywhere
printf '# Changelog\n\n## Unreleased\n\nNext.\n\n## %s\n\nOld.\n' "$V" >"$CASE/CHANGELOG.md"
run_script
expect_code 0
expect_out "NOTHING_TO_RELEASE v$V"
end_case

# a landing after the release: HEAD is another commit, nothing is published
new_case already_released_head_moved
released_everywhere
echo "$OTHER_SHA" >"$STATE/remote_tag"
run_script
expect_code 0
expect_out "NOTHING_TO_RELEASE v$V"
expect_calls 0 "cargo"
expect_no_log "api -X PUT"
end_case

# no answer is not "missing": nothing is tagged or published on a guess
for down in index_down index_503; do
    new_case "$down"
    touch "$STATE/$down"
    run_script
    expect_code 1
    expect_out "cannot read what is on crates.io"
    expect_calls 0 "cargo"
    expect_no_log "git/refs"
    end_case
done

new_case release_view_error
touch "$STATE/release_error"
run_script
expect_code 1
expect_out "HTTP 502"
expect_calls 0 "cargo"
expect_no_log "git/refs"
end_case

new_case dirty_checkout
touch "$STATE/dirty"
run_script
expect_nonzero
expect_out "uncommitted changes"
expect_no_log "git/refs"
expect_no_log "cargo publish"
end_case

new_case not_on_main
touch "$STATE/not_on_main"
run_script
expect_nonzero
expect_out "is not on main in GitHub"
expect_no_log "git/refs"
end_case

new_case publish_the_rest
echo lorebook-core >"$STATE/index"
touch "$STATE/run_late"
run_script
expect_code 0
expect_out "RELEASED v$V"
expect_log "gh api repos/bobuk/lorebook/compare/$HEAD_SHA...main --jq .status"
expect_log "gh api repos/bobuk/lorebook/git/refs -f ref=refs/tags/v$V -f sha=$HEAD_SHA"
[ "$(cat "$STATE/remote_tag")" = "$HEAD_SHA" ] || fail "the tag is not on HEAD in GitHub"
expect_log "gh run watch 4242"
expect_log "sleep"
for check in "cargo fmt --all --check" "cargo clippy --workspace --all-targets -- -D warnings" \
    "cargo nextest run --workspace" "cargo test --workspace --doc" "cargo package --workspace"; do
    expect_log "$check"
done
expect_formula_written ""
published=$(grep '^cargo publish' "$STATE/log" | tr '\n' '|')
[ "$published" = "cargo publish -p lorebook|" ] || fail "published: '$published', want only lorebook"
# the tag is pushed after the checks, the formula after the workflow, the crates after the formula
order=$(grep -n -e '^cargo test' -e '^gh api repos/bobuk/lorebook/git/refs' -e '^gh run watch' -e '^gh api -X PUT' \
    -e '^cargo publish -p lorebook' "$STATE/log" |
    cut -d: -f1 | tr '\n' ' ')
sorted=$(echo "$order" | tr ' ' '\n' | grep . | sort -n | tr '\n' ' ')
[ "$order" = "$sorted" ] || fail "calls out of order: $order"
end_case

# a real git checkout with no remote at all, as CM's deploy checkout is: only `gh` reaches GitHub
new_case no_remote_real_git
NOGIT_BIN="$WORK/no_remote_real_git/bin"
mkdir -p "$NOGIT_BIN"
cp "$BIN/gh" "$BIN/cargo" "$BIN/curl" "$BIN/sleep" "$NOGIT_BIN/"
G() { git -C "$CASE" -c user.name=t -c user.email=t@t -c init.defaultBranch=main "$@"; }
if G init -q && G add -A && G commit -qm release; then
    REAL_HEAD=$(git -C "$CASE" rev-parse HEAD)
    [ -z "$(git -C "$CASE" remote)" ] || fail "setup: the checkout has a remote"
    CASE_BIN=$NOGIT_BIN run_script GIT_CONFIG_NOSYSTEM=1
    expect_code 0
    expect_out "RELEASED v$V"
    expect_log "gh api repos/bobuk/lorebook/compare/$REAL_HEAD...main --jq .status"
    [ "$(cat "$STATE/remote_tag" 2>/dev/null)" = "$REAL_HEAD" ] || fail "the tag is not on the checkout's HEAD in GitHub"
    [ -z "$(git -C "$CASE" remote)" ] || fail "the script added a remote"
    [ -z "$(git -C "$CASE" tag)" ] || fail "the script made a local tag"
else
    fail "setup: git commit failed"
fi
end_case

new_case both_crates_in_order
touch "$STATE/new_crates" # crates.io has never seen them
run_script
expect_code 0
published=$(grep '^cargo publish' "$STATE/log" | tr '\n' '|')
[ "$published" = "cargo publish -p lorebook-core|cargo publish -p lorebook|" ] ||
    fail "published: '$published', want lorebook-core then lorebook"
end_case

# the second crate fails; the next start publishes only it, with no second tag, wait or formula
new_case goes_on_where_it_stopped
echo "$HEAD_SHA completed success $CI_URL" >"$STATE/ci"
echo lorebook >"$STATE/publish_fails"
run_script
expect_code 1
expect_out "cargo publish -p lorebook failed"
rm -f "$STATE/publish_fails"
: >"$STATE/log"
run_script
expect_code 0
expect_out "RELEASED v$V"
expect_calls 1 "cargo publish"
expect_log "cargo publish -p lorebook"
expect_no_log "git/refs"
expect_no_log "run watch"
expect_no_log "api -X PUT"
end_case

new_case cm_deploy_commit
run_script CM_DEPLOY_COMMIT="$HEAD_SHA"
expect_code 0
[ "$(cat "$STATE/remote_tag")" = "$HEAD_SHA" ] || fail "the tag is not on CM_DEPLOY_COMMIT"
end_case

new_case cm_deploy_commit_not_head
run_script CM_DEPLOY_COMMIT="$OTHER_SHA"
expect_code 1
expect_out "CM_DEPLOY_COMMIT is $OTHER_SHA, but the checkout is at $HEAD_SHA"
expect_no_log "git/refs"
expect_calls 0 "cargo"
end_case

new_case annotated_tag_on_head
echo "$HEAD_SHA" >"$STATE/remote_tag_annotated"
run_script
expect_code 0
expect_out "already on HEAD $HEAD_SHA"
expect_no_log "git/refs"
end_case

new_case tag_lookup_error
touch "$STATE/tag_api_error"
run_script
expect_nonzero
expect_out "cannot read tag v$V in GitHub"
expect_out "HTTP 502"
expect_no_log "cargo test"
expect_no_log "git/refs"
end_case

new_case stage_headers
run_script
expect_code 0
for s in "checks" "tag v$V" "workflow release" "homebrew" "crates.io" "final check"; do
    echo "$OUT" | grep -Eq "^==> \[[0-9][0-9]:[0-9][0-9]\] $s\$" || fail "no '==> [mm:ss] $s' header"
done
end_case

# --- stage "checks" and the workflow `ci`

# fmt, clippy and the tests ran here, once
expect_checked_here() {
    expect_calls 1 "cargo fmt --all --check"
    expect_calls 1 "cargo clippy --workspace --all-targets -- -D warnings"
    expect_calls 1 "cargo nextest run --workspace"
    expect_calls 1 "cargo test --workspace --doc"
    expect_calls 1 "cargo package --workspace"
}
# they did not, `cargo package` did
expect_not_repeated() {
    expect_calls 0 "cargo fmt"
    expect_calls 0 "cargo clippy"
    expect_calls 0 "cargo nextest"
    expect_calls 0 "cargo test"
    expect_calls 1 "cargo package --workspace"
    [ "$(echo "$OUT" | grep -c "^ci passed on .*$CI_URL\$")" = 1 ] || fail "want one line with the ci run's address"
}
# refused before any check: nothing is tagged or published
expect_refused_by_ci() {
    expect_code 1
    [ "$(echo "$OUT" | grep -c "^release_next: ci did not pass on .*$CI_URL\$")" = 1 ] ||
        fail "want one line of refusal with the ci run's address"
    expect_calls 0 "cargo"
    expect_no_log "git/refs"
    expect_no_log "api -X PUT"
}

new_case ci_success
echo "$HEAD_SHA completed success $CI_URL" >"$STATE/ci"
run_script
expect_code 0
expect_out "RELEASED v$V"
expect_not_repeated
expect_log "ci.yml/runs?head_sha=$HEAD_SHA&event=push&branch=main"
end_case

# a second start after the first one released: nothing is checked or published again
new_case ci_success_twice
echo "$HEAD_SHA completed success $CI_URL" >"$STATE/ci"
run_script
expect_code 0
: >"$STATE/log"
run_script
expect_code 0
expect_out "NOTHING_TO_RELEASE v$V"
expect_calls 0 "cargo"
end_case

# the run shows up late, waits in the queue, runs (one answer is lost), then passes
new_case ci_running_then_success
{
    echo none
    echo "$HEAD_SHA queued none $CI_URL"
    echo error
    echo "$HEAD_SHA in_progress none $CI_URL"
    echo "$HEAD_SHA completed success $CI_URL"
} >"$STATE/ci"
run_script
expect_code 0
expect_out "waiting for ci (in_progress): $CI_URL"
expect_log "sleep 1"
expect_calls 5 "gh api repos/bobuk/lorebook/actions/workflows/ci.yml/runs"
expect_not_repeated
end_case

new_case ci_running_then_failed
printf '%s\n' "$HEAD_SHA in_progress none $CI_URL" "$HEAD_SHA completed failure $CI_URL" >"$STATE/ci"
run_script
expect_refused_by_ci
end_case

new_case ci_wait_over
echo "$HEAD_SHA in_progress none $CI_URL" >"$STATE/ci"
run_script
expect_code 0
expect_out "ci is still in_progress after 4s ($CI_URL): checking here"
expect_calls 4 "gh api repos/bobuk/lorebook/actions/workflows/ci.yml/runs"
expect_checked_here
end_case

# the latest run decides, not an older one that passed
new_case ci_failed
echo "$HEAD_SHA completed failure $CI_URL|$HEAD_SHA completed success $CI_OLD_URL" >"$STATE/ci"
run_script
expect_refused_by_ci
end_case

new_case ci_cancelled
echo "$HEAD_SHA completed cancelled $CI_URL" >"$STATE/ci"
run_script
expect_refused_by_ci
end_case

new_case ci_skipped
echo "$HEAD_SHA completed skipped $CI_URL" >"$STATE/ci"
run_script
expect_code 0
expect_checked_here
end_case

new_case ci_no_run
run_script
expect_code 0
expect_out "no ci run for $HEAD_SHA after 3s: checking here"
expect_checked_here
end_case

new_case ci_no_answer
echo error >"$STATE/ci"
run_script
expect_code 0
expect_out "GitHub does not answer about the ci run of $HEAD_SHA (gh: Server Error (HTTP 503)): checking here"
expect_checked_here
end_case

new_case ci_run_of_another_commit
echo "$OTHER_SHA completed success $CI_URL" >"$STATE/ci"
run_script
expect_code 0
expect_out "no ci run for $HEAD_SHA"
expect_checked_here
end_case

# whatever GitHub says: it is not asked
new_case full_checks
echo "$HEAD_SHA completed failure $CI_URL" >"$STATE/ci"
run_script RELEASE_FULL_CHECKS=1
expect_code 0
expect_no_log "ci.yml"
expect_checked_here
end_case

new_case no_nextest
touch "$STATE/no_nextest"
run_script
expect_code 0
expect_no_log "cargo nextest run"
grep -Fqx "cargo test --workspace" "$STATE/log" || fail "no call: cargo test --workspace"
expect_no_log "--doc"
end_case

# `cargo package` still guards the release when ci passed
new_case package_fails
echo "$HEAD_SHA completed success $CI_URL" >"$STATE/ci"
echo package >"$STATE/check_fails"
run_script
expect_code 1
expect_out "check failed: cargo package"
expect_no_log "git/refs"
end_case

new_case tag_on_another_commit
echo "$OTHER_SHA" >"$STATE/remote_tag"
run_script
expect_nonzero
expect_out "$OTHER_SHA"
expect_out "$HEAD_SHA"
expect_no_log "git/refs"
expect_no_log "cargo publish"
expect_no_log "cargo test"
end_case

new_case tag_already_on_head
echo "$HEAD_SHA" >"$STATE/remote_tag"
run_script
expect_code 0
expect_out "RELEASED v$V"
expect_no_log "git/refs"
end_case

new_case release_run_failed
echo 1 >"$STATE/watch_exit"
run_script
expect_nonzero
echo "$OUT" | grep -F "release_next: " | grep -F "failed" | grep -Fq "$RUN_URL" || fail "no failure line with the run link"
expect_no_log "cargo publish"
end_case

# the PUT went through but the tap still has the old formula: the final check names it
new_case final_check_formula
stale_formula
touch "$STATE/put_noop"
run_script
expect_nonzero
expect_out "Homebrew: bobuk-io/homebrew-tap Formula/lorebook.rb is stale"
echo "$OUT" | grep -Fq "RELEASED" && fail "RELEASED with a stale formula"
end_case

new_case no_release_run
rm -f "$STATE/run"
run_script
expect_nonzero
expect_out "no release.yml run"
expect_no_log "cargo publish"
end_case

# the repository's own files agree with each other (what the release task must leave behind)
ROOT="$HERE/.."
SAVED_V=$V
V=$(awk '/^\[/ { on = ($0 == "[workspace.package]") } on && /^version/ { gsub(/[^0-9A-Za-z.+-]|version/, ""); print; exit }' \
    "$ROOT/Cargo.toml")
new_case repository_files
cp "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" "$ROOT/CHANGELOG.md" "$CASE/"
released_everywhere
run_script
expect_code 0
expect_out "NOTHING_TO_RELEASE v$V"
end_case
V=$SAVED_V

new_case no_secrets_in_script
for f in "$SCRIPT" "$HOMEBREW_SCRIPT"; do
    grep -Eq '^[^#]*set -x|^[^#]*set -o xtrace' "$f" && fail "$f turns tracing on"
    grep -Eq '^[^#]*(credentials|printenv|declare -p|export -p)' "$f" &&
        fail "$f reads credentials or prints the environment"
done
CODE=0
OUT=""
end_case

echo "release_next_test: $PASSED passed, $FAILED failed"
[ "$FAILED" = 0 ]
