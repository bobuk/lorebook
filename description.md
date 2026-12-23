Выбор ближайших тестов: запуск из подпапки и верный счётчик

Two faults in scripts/test_changed.py.

1. Run from a subfolder skips every test. main() finds the repository root and gives cwd=root to the cargo test commands, but out() (line 30) runs in the current folder. So `git ls-files` in changed_lines() (line 46) and in programs() (line 94) gives paths relative to the current folder, and path.is_file() / path.read_text() (lines 96-98) read from there too. These paths do not match the target paths, which are relative to the root. From crates/lorebook the script prints `0 tests of 0` and exits 0.

2. The count of skipped tests is too high. In take() (lines 125-136) a test that does not fit adds its cases to `left`, but the script does not remember it. When the same file is taken again (a changed test program with no picks stays in `whole`, line 157, and comes back in steps 3-4; or a changed tests.rs / _tests.rs file is also a companion file), its cases are added again. Example from the review: `--base 7b4d03a --part 10` prints `7 tests of 78 ...; close to the change but over it: 87`.

Criteria:
- From the root and from a subfolder such as crates/lorebook, the script gives the same output and the same picks for the same change, also when the change has a new untracked .rs file.
- Each skipped test counts at most once in `close to the change but over it`. A test that was skipped and is picked later is not in that count. So picked plus skipped is never more than the total.
- The picks from the root do not change.

Test: add a narrow test ci/test_changed_test.sh in the style of ci/release_next_test.sh: a small temporary git repository with a small cargo workspace, no network, only --dry-run. It compares the output from the root with the output from a subfolder, with one untracked test file, and checks the skipped count when a changed test program does not fit. Add it to .github/workflows/ci.yml beside the other two ci scripts, and to the line in AGENTS.md about changes in scripts/. Do not run the whole test suite.

A Finding of the review after main of r444#01.

Severity: low
Place: scripts/test_changed.py:95

main() resolves the repository root and passes cwd=root to cargo, but out(), changed_lines() (git ls-files --others), and programs(root) (git ls-files and path.is_file()/read_text()) run in the current working directory. Invoking the script from a subdirectory (e.g. crates/lorebook) yields cwd-relative paths that do not match target paths relative to root, so it prints '0 tests of 0' and exits 0 without running any tests.


A Finding of the review after main of r444#01.

Severity: low
Place: scripts/test_changed.py:157

When room reaches 0 in steps 1-2, changed integration test programs that had 0 tests picked stay in whole (p not in picks) and can be picked again in steps 3-4; because skipped tests are not recorded in taken, take() increments left a second time (and similarly for changed companion tests.rs/_tests.rs files). On --base 7b4d03a --part 10 this prints '7 tests of 78 ...; close to the change but over it: 87'.