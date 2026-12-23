#!/bin/bash
# Release the version in Cargo.toml: what the CM deploy «Выложить lorebook» runs, from a clean checkout of a commit
# on main. Non-interactive, safe to run again: every stage that is already done is skipped.
#
#   scripts/release_next.sh
#
# 1. Refuses when the version files disagree (Cargo.toml, Cargo.lock, CHANGELOG.md).
# 2. Prints `NOTHING_TO_RELEASE v<version>` and exits 0 when the version is already out everywhere: the tag in
#    GitHub, the GitHub release with the 4 archives, the 2 crates on crates.io, and the formula of this version in the
#    Homebrew tap. When only the formula is stale, runs only stage "homebrew".
# 3. Refuses when the checkout is dirty or HEAD is not on main in GitHub.
# 4. Stages: (a) checks (below), (b) tag `v<version>` on HEAD in GitHub, (c) wait for the `release` workflow,
#    (d) homebrew: write the formula of the release to the tap bobuk-io/homebrew-tap (scripts/homebrew.sh --publish),
#    (e) `cargo publish` the crates that are not on crates.io yet, (f) final check of all of it.
#
# Stage "checks" does not repeat what the workflow `ci` (.github/workflows/ci.yml, a push to main) has already done on
# exactly this commit. Its latest run
#   - passed: fmt, clippy and the tests are not run again;
#   - is still going (or has not shown up yet): waits for it, for a limited time;
#   - failed or was cancelled: refuses, nothing is tagged or published (rerun it on GitHub, then run this again).
# With no such run, no answer from GitHub, or the wait over, they run here: fmt, clippy, `cargo nextest run` and the doc
# tests (`cargo test --workspace` when cargo-nextest is not installed). RELEASE_FULL_CHECKS=1 runs them here without
# asking GitHub. `cargo package` always runs here.
#
# GitHub is reached only through `gh` (the tag, main, the release, the runs): the checkout needs no git remote, and
# the CM deploy checkout has none.
#
# Access: only what the person already has: `gh auth login` (GitHub, the Homebrew tap too), `cargo login`
# (crates.io). The script never reads credential files, never prints the environment and never turns on tracing.
#
# Environment (all optional): RELEASE_FULL_CHECKS (1: every check runs here), RELEASE_CI_APPEAR_TIMEOUT (seconds to wait
# for the `ci` run to show up, default 60), RELEASE_CI_TIMEOUT (seconds to wait for a `ci` run that is going, default
# 1800), RELEASE_POLL_SECONDS (pause between polls, default 10), RELEASE_RUN_APPEAR_TIMEOUT
# (seconds to wait for the `release` run to show up, default 300), RELEASE_INDEX_TIMEOUT (seconds to wait for a
# published crate in the crates.io index, default 600), RELEASE_GH_REPO (owner/name, default from Cargo.toml's
# `repository`), CM_DEPLOY_COMMIT (set by the CM deploy; must be HEAD).
#
# Exit: 0 released (or nothing to release), 1 refused or failed (one line saying why).
# Bash 3.2 (macOS /bin/bash): no mapfile, no associative arrays.

set +x
set -u
set -o pipefail

export GIT_TERMINAL_PROMPT=0 GH_PROMPT_DISABLED=1

ROOT=$(cd "$(dirname "$0")/.." && pwd) || exit 1
cd "$ROOT" || exit 1

POLL=${RELEASE_POLL_SECONDS:-10}
RUN_APPEAR_TIMEOUT=${RELEASE_RUN_APPEAR_TIMEOUT:-300}
CI_APPEAR_TIMEOUT=${RELEASE_CI_APPEAR_TIMEOUT:-60}
CI_TIMEOUT=${RELEASE_CI_TIMEOUT:-1800}
INDEX_TIMEOUT=${RELEASE_INDEX_TIMEOUT:-600}

# what .github/workflows/release.yml builds (job `build`), and the crates in dependency order
TARGETS="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin"
CRATES="lorebook-core lorebook"

die() {
    echo "release_next: $*" >&2
    exit 1
}

stage() {
    printf '==> [%02d:%02d] %s\n' $((SECONDS / 60)) $((SECONDS % 60)) "$1"
}

# number of polls for a timeout (at least one)
tries_for() {
    local n
    if [ "$POLL" -gt 0 ] 2>/dev/null; then n=$(($1 / POLL)); else n=$1; fi
    [ "$n" -ge 1 ] || n=1
    echo "$n"
}

# --- the version and its files -------------------------------------------------------------------------------------

# the value of `version = "..."` in the [workspace.package] section of Cargo.toml
VERSION=$(awk '
    /^\[/ { on = ($0 == "[workspace.package]"); next }
    on && /^version[ \t]*=/ { sub(/^version[ \t]*=[ \t]*"/, ""); sub(/".*/, ""); print; exit }
' Cargo.toml)
[ -n "$VERSION" ] || die "Cargo.toml: no version in [workspace.package]"
TAG="v$VERSION"

# the `version = "..."` of a crate's entry in [workspace.dependencies]
dep_version() {
    awk -v name="$1" '
        /^\[/ { on = ($0 == "[workspace.dependencies]"); next }
        on && (index($0, name " ") == 1 || index($0, name "=") == 1) {
            if (match($0, /version[ \t]*=[ \t]*"[^"]*"/)) {
                v = substr($0, RSTART, RLENGTH); sub(/^version[ \t]*=[ \t]*"/, "", v); sub(/"$/, "", v); print v
            }
            exit
        }
    ' Cargo.toml
}

# the version of a crate of this workspace in Cargo.lock
lock_version() {
    awk -v name="$1" '
        /^\[/ { on = 0; next }
        $0 == "name = \"" name "\"" { on = 1; next }
        on && /^version = "/ { sub(/^version = "/, ""); sub(/".*/, ""); print; exit }
    ' Cargo.lock
}

v=$(dep_version lorebook-core)
[ "$v" = "$VERSION" ] ||
    die "Cargo.toml: [workspace.dependencies] lorebook-core has version '${v:-none}', [workspace.package] has '$VERSION'"
for c in $CRATES; do
    v=$(lock_version "$c")
    [ "$v" = "$VERSION" ] ||
        die "Cargo.lock: $c has version '${v:-none}', Cargo.toml has '$VERSION' (cargo update --workspace)"
done
# the newest version section of the changelog; `## Unreleased` may stand above it
v=$(awk '/^## [0-9]/ { sub(/^## /, ""); print; exit }' CHANGELOG.md)
[ "$v" = "$VERSION" ] || die "CHANGELOG.md: the newest section is '## ${v:-none}', Cargo.toml has '$VERSION'"

GH_REPO_NAME=${RELEASE_GH_REPO:-$(sed -n 's#^repository *= *"https://github.com/\([^"]*\)".*#\1#p' Cargo.toml | head -n 1)}
[ -n "$GH_REPO_NAME" ] || die "Cargo.toml: no github.com repository in [workspace.package]"
ACTIONS_URL="https://github.com/$GH_REPO_NAME/actions/workflows/release.yml"

WORK=$(mktemp -d "${TMPDIR:-/tmp}/release_next.XXXXXX") || die "mktemp failed"
trap 'rm -rf "$WORK"' EXIT
GH_ERR="$WORK/err" # stderr of the last `gh` call
gh_err() { head -n 1 "$GH_ERR"; }

# --- what is out already -------------------------------------------------------------------------------------------

# the commit tag $TAG points to in GitHub (an annotated tag peeled), nothing when there is no such tag; exit 1 when
# GitHub cannot say
remote_tag_commit() {
    local out obj type sha i
    if ! out=$(gh api "repos/$GH_REPO_NAME/git/ref/tags/$TAG" --jq '.object.type + " " + .object.sha' 2>"$GH_ERR"); then
        grep -Fq "HTTP 404" "$GH_ERR" && return 0
        echo "gh api git/ref/tags/$TAG failed: $(gh_err)" >&2
        return 1
    fi
    type=${out%% *}
    sha=${out#* }
    i=0
    while [ "$type" = tag ]; do
        i=$((i + 1))
        [ "$i" -le 5 ] || { echo "tag $TAG: too many nested tag objects" >&2; return 1; }
        obj=$(gh api "repos/$GH_REPO_NAME/git/tags/$sha" --jq '.object.type + " " + .object.sha' 2>"$GH_ERR") ||
            { echo "gh api git/tags/$sha failed: $(gh_err)" >&2; return 1; }
        type=${obj%% *}
        sha=${obj#* }
    done
    [ "$type" = commit ] && [ -n "$sha" ] || { echo "tag $TAG points to a $type, not a commit" >&2; return 1; }
    echo "$sha"
}

# the archive names that the GitHub release lacks (empty: the release has all 4); exit 1 when GitHub cannot say
missing_archives() {
    local names t missing=""
    if ! names=$(gh release view "$TAG" --repo "$GH_REPO_NAME" --json assets --jq '.assets[].name' 2>"$GH_ERR"); then
        grep -Fq "release not found" "$GH_ERR" ||
            { echo "gh release view $TAG failed: $(gh_err)" >&2; return 1; }
        names=""
    fi
    for t in $TARGETS; do
        grep -Fqx "lb-$TAG-$t.tar.gz" <<<"$names" || missing="$missing lb-$TAG-$t.tar.gz"
    done
    echo "${missing# }"
}

# is crate $1 at $VERSION in the crates.io sparse index: 0 yes, 1 no, 2 the index did not answer
crate_published() {
    local c=$1 path code
    path="$(printf %s "$c" | cut -c1-2)/$(printf %s "$c" | cut -c3-4)/$c"
    code=$(curl -sS --retry 2 --max-time 60 -o "$WORK/index" -w '%{http_code}' "https://index.crates.io/$path" \
        2>/dev/null) || return 2
    case "$code" in
        200) grep -Fq "\"vers\":\"$VERSION\"" "$WORK/index" ;;
        404 | 410 | 451) return 1 ;; # how the index says "no such crate"
        *) return 2 ;;
    esac
}

# the crates that are not on crates.io at $VERSION; exit 1 when the index cannot say
missing_crates() {
    local c missing=""
    for c in $CRATES; do
        crate_published "$c"
        case $? in
            0) ;;
            1) missing="$missing $c" ;;
            *) echo "the crates.io index does not answer about $c" >&2; return 1 ;;
        esac
    done
    echo "${missing# }"
}

# "<id> <url>" of the newest `release` workflow run for commit $1, or nothing
release_run() {
    [ -n "$1" ] || return 0
    gh run list --repo "$GH_REPO_NAME" --workflow release.yml --limit 30 --json databaseId,headSha,url \
        --jq ".[] | select(.headSha == \"$1\") | \"\(.databaseId) \(.url)\"" 2>/dev/null | head -n 1
}

# scripts/homebrew.sh on the same repository: --check (is the tap's formula the one of $TAG) or --publish
homebrew() {
    RELEASE_GH_REPO="$GH_REPO_NAME" "$BASH" "$ROOT/scripts/homebrew.sh" "$@"
}

TAG_COMMIT=$(remote_tag_commit) || die "cannot read tag $TAG in GitHub $GH_REPO_NAME"
# "cannot say" is not "missing": going on would tag or publish on a guess
ARCHIVES_MISSING=$(missing_archives) || die "cannot read the GitHub release $TAG of $GH_REPO_NAME"
CRATES_MISSING=$(missing_crates) || die "cannot read what is on crates.io: run this again later"

echo "release_next: $TAG: tag in GitHub: ${TAG_COMMIT:-no}; archives missing: ${ARCHIVES_MISSING:-none};" \
    "crates missing: ${CRATES_MISSING:-none}"

if [ -n "$TAG_COMMIT" ] && [ -z "$ARCHIVES_MISSING" ] && [ -z "$CRATES_MISSING" ]; then
    if homebrew --check; then
        echo "NOTHING_TO_RELEASE $TAG"
        exit 0
    fi
    # out but for the formula: write only the formula (no checks, no tag, no publish)
    stage "homebrew"
    homebrew --publish || die "stage homebrew failed: fix the cause and run this again"
    echo "RELEASED $TAG (only the Homebrew formula was stale)"
    exit 0
fi

# --- the checkout --------------------------------------------------------------------------------------------------

dirty=$(git status --porcelain) || die "git status failed"
[ -z "$dirty" ] || die "the checkout in $ROOT has uncommitted changes (git status --porcelain is not empty)"
HEAD_COMMIT=$(git rev-parse HEAD) || die "git rev-parse HEAD failed"
# the crates are packed from the checkout, so it must be the commit that gets the tag
[ "${CM_DEPLOY_COMMIT:-$HEAD_COMMIT}" = "$HEAD_COMMIT" ] ||
    die "CM_DEPLOY_COMMIT is $CM_DEPLOY_COMMIT, but the checkout is at $HEAD_COMMIT"
# GitHub's compare of HEAD...main: `ahead` (main has HEAD and more) or `identical` mean HEAD is on main
if ! on_main=$(gh api "repos/$GH_REPO_NAME/compare/$HEAD_COMMIT...main" --jq .status 2>"$GH_ERR"); then
    die "cannot compare $HEAD_COMMIT with main in GitHub $GH_REPO_NAME: $(gh_err)"
fi
case "$on_main" in
    ahead | identical) ;;
    *) die "HEAD $HEAD_COMMIT is not on main in GitHub (compare: $on_main): release only a commit of main" ;;
esac
# a release that stopped half way goes on only from its own commit: one version is one set of sources
if [ -n "$TAG_COMMIT" ] && [ "$TAG_COMMIT" != "$HEAD_COMMIT" ]; then
    die "$TAG is not out yet and its tag is on $TAG_COMMIT, but HEAD is $HEAD_COMMIT: run this from a checkout of" \
        "$TAG_COMMIT, or release a new version"
fi

# --- (a) checks ----------------------------------------------------------------------------------------------------

stage "checks"
run_check() {
    echo "\$ $*"
    "$@" || die "check failed: $*"
}

# "<status> <conclusion> <url>" of the latest `ci` run for the push of $HEAD_COMMIT to main, nothing when there is none;
# exit 1 when GitHub does not answer
ci_run() {
    local rows
    rows=$(gh api "repos/$GH_REPO_NAME/actions/workflows/ci.yml/runs?head_sha=$HEAD_COMMIT&event=push&branch=main" \
        --jq '.workflow_runs | sort_by(-.run_number)[] | "\(.head_sha) \(.status) \(.conclusion // "none") \(.html_url)"' \
        2>"$GH_ERR") || return 1
    # the commit is compared here too: a run of another commit says nothing about this one
    printf '%s\n' "$rows" | awk -v sha="$HEAD_COMMIT" '$1 == sha && !seen++ { print $2, $3, $4 }'
}

# exit 0 when `ci` passed on $HEAD_COMMIT, 1 when the checks must run here (a line says why); dies when `ci` failed
ci_passed() {
    local run status conclusion url n_appear n_going appear=0 going=0 errors=0
    n_appear=$(tries_for "$CI_APPEAR_TIMEOUT")
    n_going=$(tries_for "$CI_TIMEOUT")
    while :; do
        if ! run=$(ci_run); then
            # one lost answer must not throw away a long wait
            errors=$((errors + 1))
            if [ "$errors" -ge 3 ]; then
                echo "GitHub does not answer about the ci run of $HEAD_COMMIT ($(gh_err)): checking here"
                return 1
            fi
            echo "asking GitHub about the ci run of $HEAD_COMMIT again: $(gh_err)"
        elif [ -z "$run" ]; then
            errors=0
            appear=$((appear + 1))
            if [ "$appear" -ge "$n_appear" ]; then
                echo "no ci run for $HEAD_COMMIT after ${CI_APPEAR_TIMEOUT}s: checking here"
                return 1
            fi
            echo "waiting for the ci run of $HEAD_COMMIT to show up"
        else
            errors=0
            read -r status conclusion url <<<"$run"
            case "$status $conclusion" in
                "completed success")
                    echo "ci passed on $HEAD_COMMIT, not repeating fmt, clippy and the tests: $url"
                    return 0 ;;
                "completed failure" | "completed cancelled" | "completed timed_out" | "completed startup_failure")
                    die "ci did not pass on $HEAD_COMMIT ($conclusion), not releasing: $url" ;;
                completed\ *)
                    # skipped, neutral, stale...: it checked nothing
                    echo "ci checked nothing on $HEAD_COMMIT ($conclusion, $url): checking here"
                    return 1 ;;
            esac
            going=$((going + 1))
            if [ "$going" -ge "$n_going" ]; then
                echo "ci is still $status after ${CI_TIMEOUT}s ($url): checking here"
                return 1
            fi
            echo "waiting for ci ($status): $url"
        fi
        sleep "$POLL"
    done
}

if [ "${RELEASE_FULL_CHECKS:-}" = 1 ]; then
    echo "RELEASE_FULL_CHECKS=1: every check runs here"
    CI_PASSED=0
elif ci_passed; then
    CI_PASSED=1
else
    CI_PASSED=0
fi
if [ "$CI_PASSED" = 0 ]; then
    run_check cargo fmt --all --check
    run_check cargo clippy --workspace --all-targets -- -D warnings
    if cargo nextest --version >/dev/null 2>&1; then
        run_check cargo nextest run --workspace
        run_check cargo test --workspace --doc # nextest does not run doc tests
    else
        echo "cargo-nextest is not installed: running cargo test"
        run_check cargo test --workspace
    fi
fi
run_check cargo package --workspace

# --- (b) tag -------------------------------------------------------------------------------------------------------

stage "tag $TAG"
if [ -z "$TAG_COMMIT" ]; then
    # a lightweight tag made through the API; it starts the `release` workflow like a pushed tag
    gh api "repos/$GH_REPO_NAME/git/refs" -f "ref=refs/tags/$TAG" -f "sha=$HEAD_COMMIT" --jq .ref >/dev/null ||
        die "creating tag $TAG on $HEAD_COMMIT in GitHub $GH_REPO_NAME failed"
    echo "tagged $TAG on $HEAD_COMMIT in GitHub"
else
    echo "$TAG is already on HEAD $HEAD_COMMIT in GitHub"
fi

# --- (c) workflow release ------------------------------------------------------------------------------------------

stage "workflow release"
if [ -z "$ARCHIVES_MISSING" ]; then
    echo "the GitHub release $TAG has the 4 archives: skipping"
else
    run=""
    n=$(tries_for "$RUN_APPEAR_TIMEOUT")
    i=0
    while :; do
        run=$(release_run "$HEAD_COMMIT")
        [ -n "$run" ] && break
        i=$((i + 1))
        [ "$i" -lt "$n" ] || die "no release.yml run for $HEAD_COMMIT after ${RUN_APPEAR_TIMEOUT}s: $ACTIONS_URL"
        echo "waiting for the release.yml run of $HEAD_COMMIT"
        sleep "$POLL"
    done
    run_id=${run%% *}
    run_url=${run#* }
    echo "watching $run_url"
    gh run watch "$run_id" --repo "$GH_REPO_NAME" --exit-status ||
        die "workflow release failed: $run_url (rerun the failed jobs there, then run this again)"
fi

# --- (d) homebrew --------------------------------------------------------------------------------------------------

stage "homebrew"
homebrew --publish || die "stage homebrew failed: fix the cause and run this again (or scripts/homebrew.sh --publish)"

# --- (e) crates.io -------------------------------------------------------------------------------------------------

stage "crates.io"
for c in $CRATES; do
    if crate_published "$c"; then
        echo "$c $VERSION is on crates.io: skipping"
        continue
    fi
    echo "\$ cargo publish -p $c"
    cargo publish -p "$c" || die "cargo publish -p $c failed"
    n=$(tries_for "$INDEX_TIMEOUT")
    i=0
    until crate_published "$c"; do
        i=$((i + 1))
        [ "$i" -lt "$n" ] || die "$c $VERSION is not in the crates.io index after ${INDEX_TIMEOUT}s"
        echo "waiting for $c $VERSION in the crates.io index"
        sleep "$POLL"
    done
done

# --- (f) final check -----------------------------------------------------------------------------------------------

stage "final check"
missing=""
a=$(missing_archives) || a="GitHub does not answer"
[ -z "$a" ] || missing="$missing; GitHub release $TAG: $a"
c=$(missing_crates) || c="the index does not answer"
[ -z "$c" ] || missing="$missing; crates.io: $c"
# the tap's formula is the one of this release (it names $TAG and the archives' sha256)
if ! h=$(homebrew --check 2>&1); then
    missing="$missing; Homebrew: $(printf '%s\n' "$h" | tail -n 1 | sed 's/^homebrew: //')"
fi
[ -z "$missing" ] || die "$TAG is not out: missing ${missing#; }"
echo "RELEASED $TAG"
