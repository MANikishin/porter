# Publishing Porter from a new history — runbook

**Spec:** [docs/superpowers/specs/2026-11-26-porter-v2-design.md](../specs/2026-11-26-porter-v2-design.md), section 12a.
**Board:** [docs/kanban/2026-12-07-publication.md](../../kanban/2026-12-07-publication.md).
**Prepared:** 2026-12-07 (T17d; reworked after review the same day). **Executed by:** the author or the coordinator, on the day of publication.

The author decided on 2026-12-07 that Porter is published under the name `MANikishin/porter`. The private history holds personal data (passport, "Known limitations"), so the repository behind that name will be a new one, starting from a new history built by `scripts/publish/new-history.ts`. The current repository becomes the private archive `MANikishin/porter-private`. Nothing in this runbook is run by an agent without the author's go-ahead on that day: every step from 4 on is visible outside this machine.

GitHub behaviour this runbook relies on is quoted from docs.github.com, all read on 2026-12-07; a claim not found there is marked **not verified**.

## Before the day

These are done by other tickets and are checked here, not done here:

| What | Ticket | Check |
|---|---|---|
| Public identity in `crates/porter/src/identity.rs` (service label, schema URL, Homebrew tap) | T17c | No `example` in the current-identity constants. T17c keeps the legacy label `org.example.porter` on purpose (to find and remove entries installed before publication); that one is not a finding |
| `README.md` badge and clone URL, `.github/ISSUE_TEMPLATE/config.yml` advisory link | T17c | They name `MANikishin/porter` |
| Release workflow, the tag filter of `.github/workflows/checks.yml` | T17a | A tag push runs the release job, not the full test matrix twice |
| Install scripts, Homebrew formula | T17b | Their URLs name the public repository |
| The full matrix is green on the `main` commit to publish | coordinator | `gh run list --workflow checks.yml --branch main -L 1` |

## How a stray push is kept out

A clone whose `origin` still says `MANikishin/porter` follows the name, not the repository. GitHub, on a renamed repository: "all `git clone`, `git fetch`, or `git push` operations targeting the previous location will continue to function as if made on the new location", and "If you create a new repository under your account in the future, do not reuse the original name of the renamed repository. If you do, redirects to the renamed repository will no longer work" ([Renaming a repository](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository)). So the moment a repository named `porter` exists again, every forgotten clone pushes into it. Three guards, in this order: every clone is frozen (step 1) and re-pointed (step 4); the new repository carries a different name until the last moment (steps 5–7); and a gate checks its refs right before and right after it turns public (step 7).

Where a push to `MANikishin/porter` from a clone that was **not** frozen or re-pointed lands:

| During | Repositories on GitHub | The stray push lands in | Harm |
|---|---|---|---|
| Steps 1–3 | `porter` (private, old) | `porter`, the old repository | None: it is the private history |
| Steps 4–6 | `porter-private` (old, private); `porter-staging` (new, private) | `porter-private`, through the rename redirect | None |
| Step 7, after the rename of `porter-staging` | `porter-private`; `porter` (new, still private) | The new `porter`: the redirect to the archive ended when a repository took the name | Caught by gate A before anything is public; see "If a gate fails" |
| After step 7 | `porter` public | The public repository | Old history published. This is why steps 1 and 4 must be complete and gate B runs at once |

A frozen clone (step 1) cannot push at all, wherever its `url` points.

## Steps

### 1. Pick the commit, freeze every clone

The commit is the tip of `origin/main` after every ticket above is merged (the script refuses another commit unless given `--allow-non-main`). Tell every agent working on Porter to stop.

Find every clone and worktree mechanically on this machine:

```sh
find "$HOME" -xdev \( -path "$HOME/Library" -o -name node_modules -o -name target \) -prune \
  -o -name .git -print 2>/dev/null |
while IFS= read -r g; do
  d=$(dirname "$g")
  u=$(git -C "$d" remote get-url origin 2>/dev/null) || continue
  printf '%s\n' "$u" | grep -qiE '[:/]MANikishin/porter(\.git)?/?$' && printf '%s\n' "$d"
done > porter-clones.txt
```

`-name .git` finds both clones (a `.git` folder) and worktrees (a `.git` file). On 2026-12-07 it listed 13 on this machine in about 20 s. Then do the same on every other machine: `traycer_list_hosts` lists the Traycer hosts (on 2026-12-07 there was one, this machine), and the author names any machine or cloud session outside Traycer that has a clone. In every folder of every list:

```sh
git -C "$d" config remote.origin.pushurl DISABLED-publication-freeze
```

A push now fails with "does not appear to be a git repository", whatever `url` says. Worktrees share their clone's config, so freezing one of them freezes all of them.

**Check:** in every listed folder, `git -C "$d" push --dry-run origin HEAD` fails; `git -C "$d" remote get-url --push origin` prints `DISABLED-publication-freeze`. `git ls-remote origin main` (fetching still works) equals the commit you picked.

### 2. Back up the full history

```sh
mkdir -p ~/Backups/porter && cd ~/Backups/porter
git clone --mirror git@github.com:MANikishin/porter.git porter-private.git
git -C porter-private.git bundle create ../porter-private-YYYY-MM-DD.bundle --all
git bundle verify porter-private-YYYY-MM-DD.bundle
rm -rf porter-private.git
```

Keep the bundle in a local folder that is not synced or published: not inside any repository or worktree, not in an iCloud Drive, Dropbox or other synced folder (on macOS, Desktop and Documents are synced when "Desktop & Documents Folders" is on in iCloud), not in an agent's scratch folder. A local backup such as Time Machine may copy it. Delete the mirror once the bundle verifies: a mirror clone's `origin` is `MANikishin/porter`, and a `git push` there sends every ref.

**Check:** `git bundle verify` prints "is okay"; `git bundle list-heads porter-private-YYYY-MM-DD.bundle | grep -c refs/tags/` counts the private tags (`v0.1.0-node-legacy`, `v2-last-with-node`).

### 3. Build the public history

On the day, on the final `main` (after T17a, T17b and T17c are merged), redo the personal-data audit below before building: the term scan of the script, the greps for home paths, e-mails, IP addresses and tool output, and gitleaks. Rebuild the allow file from what the scan reports on that tree: an entry is a file and a term number, so a new file that legitimately holds the owner's login needs its own entry, and a moved one needs a new path.

```sh
PUBLIC_AUTHOR_NAME='<name for the public commits>' \
PUBLIC_AUTHOR_EMAIL='<GitHub noreply address of the account>' \
node scripts/publish/new-history.ts --from origin/main --to ../porter-public \
  --terms <personal terms file> --allow <allowed hits file>
```

- **Identity.** The two variables are the author and committer of both public commits. A GitHub noreply address (`<id>+<login>@users.noreply.github.com`, shown in the account's e-mail settings) keeps a personal mailbox out of the history; the author decides. The commits are dated now in UTC unless `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE` are set; a local time would carry the author's time zone.
- **Personal terms.** A file outside the repository, one value per line: the author's user name, login, full name, e-mail, host names, the project and folder names of the author's own registries, and **each home path as a term of its own** (`/Users/<user>`, `/home/<user>`, `C:\Users\<user>`). An allow entry `<path> <term number>` accepts every hit of that term in that file, so a home path that shares a term with an allowed login would pass unseen; as its own term it is reported even in a file where the login is allowed. The script searches text, binary files and file names, case-insensitively, and stops before writing anything if a term is found. It reports `path:line: term N`, `path: binary, term N` or `path: file name, term N`, with every term masked in the printed path, never the term itself. Term numbers count the lines of the terms file: append new terms at its end, or rebuild the allow file. Never commit either file.
- **What the script does.** A new repository in `--to` (its parent must exist; on any failure the folder is removed again) with two commits on `main`: the tree of the commit, byte for byte (it compares the tree hashes), and a second commit that sets `trailerSince` of `docs-audit.config.json` to the first one. It then runs `node scripts/docs-audit.ts --check` (what `npm run docs:audit -- --check` runs) in the new repository. It writes nothing into the source repository and pushes nothing; the new repository has no remote and no tags.

**Check:** the script exits 0 and prints the two commits; `git -C ../porter-public rev-list --all | wc -l` is 2; `git -C ../porter-public tag -l` is empty.

### 4. Move the private repository aside and re-point the clones

On GitHub, Settings → General → Repository name: rename `MANikishin/porter` to `MANikishin/porter-private`. It stays private, with its 190 Actions runs (2026-12-07), its branches and both tags.

In every folder of the step 1 lists:

```sh
git -C "$d" remote set-url origin git@github.com:MANikishin/porter-private.git
git -C "$d" config --unset remote.origin.pushurl
```

From here a push from these clones goes to the archive by its own name.

**Check:** `git -C "$d" remote get-url --push origin` names `porter-private` in every folder; `git ls-remote git@github.com:MANikishin/porter-private.git` lists the old branches.

### 5. Create the new repository as `porter-staging`, Actions off, and push

Create a new, empty, **private** repository `MANikishin/porter-staging` (no README, license or `.gitignore`: the push brings them). The name `porter` stays free, so the redirect of step 4 keeps catching stray pushes. Before the first push, turn Actions off for it: Settings → Actions → General → "Actions permissions". GitHub: "You can disable GitHub Actions for your repository altogether. When you disable GitHub Actions, no workflows run in your repository" ([Managing GitHub Actions settings for a repository](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)); the exact label of the option is **not verified**. Without this, the push of `main` would run the full matrix: `checks.yml` picks macOS and Windows for `refs/heads/main`, billed while the repository is private.

```sh
cd ../porter-public
git remote add origin git@github.com:MANikishin/porter-staging.git
git push -u origin main
```

**Check:** `gh api repos/MANikishin/porter-staging/commits --jq length` is 2; `gh run list -R MANikishin/porter-staging -L 1` lists no run.

### 6. Settings before the switch to public

| Setting | Value | Why |
|---|---|---|
| Merge button (Settings → General → Pull Requests) | Merge commits only: "Allow squash merging" and the rebase option off ([About merge methods](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/about-merge-methods-on-github): "You can enforce one type of merge method … by only enabling the desired method") | `docs/DOCUMENTING.md`, section 4. The private repository has all three on (2026-12-07), against `CONTRIBUTING.md` |
| Issues | On; wiki off | As in the private repository |
| Actions permissions (still off) | When turned on in step 8: GitHub's and verified creators' actions only; workflows of fork pull requests from first-time contributors need approval | A public repository runs workflows of any fork; the exact labels are **not verified** |
| Labels | T17c's label migration | T17c |

Settings that exist only once the repository is public are in step 8.

### 7. Rename, gate, make public, gate

1. Settings → General: rename `porter-staging` to `porter`. From this moment the redirect `porter` → `porter-private` is gone, and a stray push lands here (the table above).
2. **Gate A**, right away:

   ```bash
   C2=$(git -C ../porter-public rev-parse HEAD)
   diff <(git ls-remote git@github.com:MANikishin/porter.git) \
        <(printf '%s\tHEAD\n%s\trefs/heads/main\n' "$C2" "$C2") && echo GATE OK
   gh api repos/MANikishin/porter/branches --jq length   # 1
   gh api repos/MANikishin/porter/tags --jq length       # 0
   ```

   Exactly `HEAD` and `refs/heads/main`, both at the local second commit; one branch; no tags.
3. Settings → Danger zone → Change visibility → Public. GitHub ([Setting repository visibility](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility)): "Actions history and logs will be visible to everyone"; "The repository will automatically gain access to GitHub Advanced Security features"; "Stars and watchers for this repository will be erased". This repository's Actions history is empty (step 5).
4. **Gate B**: the same commands as gate A, at once.

**If a gate fails** (an extra branch or tag, `main` at another commit): stop. Before the switch, the repository is still private: rename it back to `porter-staging`, or delete it and start again from step 5, and find the clone that pushed. Deleting a stray branch is not enough: GitHub says that after a rewrite and force push, commits stay reachable "Directly via their commit hashes in cached views on GitHub" ([Removing sensitive data from a repository](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository)). After the switch, make the repository private again at once, then tell the author what was public and for how long.

### 8. Settings after the switch, and the first full run

- **Branch protection of `main`.** The private repository answers 403 "Upgrade to GitHub Pro or make this repository public to enable this feature" (observed 2026-12-07); on the public one: require the Checks status, require a pull request, forbid force pushes and deletion.
- **Private vulnerability reporting** on: Settings → "Security and quality" → "Advanced Security" → "Private vulnerability reporting" → Enable. GitHub: "Owners and administrators of public repositories can allow security researchers to report vulnerabilities securely in the repository by enabling private vulnerability reporting" ([Configuring private vulnerability reporting](https://docs.github.com/en/code-security/security-advisories/working-with-repository-security-advisories/configuring-private-vulnerability-reporting-for-a-repository)). `SECURITY.md`, `CODE_OF_CONDUCT.md` and the issue template send reports there.
- **Secret scanning** needs nothing: "Public repositories: Secret scanning runs automatically for free" ([About secret scanning](https://docs.github.com/en/code-security/secret-scanning/introduction/about-secret-scanning)). **Push protection** for the repository "Is disabled by default" and "Requires GitHub Secret Protection to be enabled" ([About push protection](https://docs.github.com/en/code-security/secret-scanning/introduction/about-push-protection)); turn it on if the setting is offered. Whether it is free on a public repository is **not verified**.
- **Actions on, one full run.** Turn Actions on (step 6 values), then run the matrix once: `gh workflow run checks.yml -R MANikishin/porter --ref main`. GitHub: "Use of the standard GitHub-hosted runners is free and unlimited on public repositories", with `macos-latest` and `windows-latest` in its table of standard runners ([GitHub-hosted runners reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)); "Larger runners are billed for public repositories" ([GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions)). **Check:** the run is green on all three OSes.
- **CI cost rule.** The rule of `AGENTS.md` ("The repository is private; macOS minutes count ×10") then no longer describes this repository. Whether the branch matrix widens is the author's decision, recorded as a new row in the spec's decisions log.

### 9. After publication

- The v2 schema `$id` (in the public repository) resolves only now: `curl -fsSI <the $id>` answers 200.
- Docs that say "private history" stay right: the tags and the v0.1 sources live in `MANikishin/porter-private`. A reference to a Checks run number (`Checks #116`) points at the archive's Actions, not the public repository's.
- `crates/porter/tests/fixtures/v01-snapshot.json` can no longer be regenerated in the public repository, by design (`crates/porter/tests/fixtures/README.md`).
- Agents clone the public repository afresh for new work; the archive clones stay for history.
- The passport's open question "Publication" is closed with the date and the public root commit.

### 10. First release (release 1)

The release itself follows [docs/release.md](../../release.md); these are the parts that happen for the first time and need the public repository:

1. **Dry run.** `gh workflow run release.yml -R MANikishin/porter --ref main`: a draft named after `Cargo.toml`'s version (`v2.0.0-dev`) with the Linux and Windows archives. Check it, then delete the draft (it has no tag until published).
2. **The release.** `docs/release.md`, steps 1–5: the version on a branch, merge, `git tag v<version>` and push the tag (only `release.yml` runs), then on a Mac with the tag checked out and a clean tree `scripts/release/publish-macos.sh v<version>`, which adds the two macOS archives and `SHA256SUMS`. Check six assets, then publish.
3. **Install scripts against the real archives.** On macOS and Linux: `curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh`, then `porter --version` prints the new version.

### 11. Homebrew tap

Once the release of step 10 is published (the formula needs its `SHA256SUMS`):

1. Create the public repository `MANikishin/homebrew-porter` (the tap of the log row "Public identity").
2. `packaging/homebrew/render-formula.sh <version> SHA256SUMS > Formula/porter.rb` in a clone of it; commit and push.
3. `brew audit --strict --online manikishin/porter/porter`: no errors. The exact flags Homebrew wants for a tap formula are **not verified** here; `brew audit --help` decides.
4. `brew install manikishin/porter/porter`, then `brew test manikishin/porter/porter` (it runs `porter --version`) and `porter daemon install`: the service records `<prefix>/opt/porter/bin/porter` (`docs/functional/04-install/install.md`).

### 12. Windows checks by hand

`tests/scripts/install-script.test.ts` runs `install.ps1` under `pwsh` on Linux; the Windows-only parts have no test (`docs/functional/04-install/install.md`, rule 7 and open questions). On a Windows machine, with the real release of step 10, in **Windows PowerShell 5.1** (`powershell.exe`, not `pwsh`), each from a fresh session:

| Check | How | Expected |
|---|---|---|
| TLS 1.2 on PowerShell 5.1 | `irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1 \| iex` | Installs; the script turns TLS 1.2 on itself (`packaging/install.ps1`, the `SecurityProtocol` line), which GitHub requires |
| Task Scheduler part | `porter daemon install`, start a service (`porter start <project>/<service>`), then run the installer again | The Porter task is ended, no `porter.exe daemon run` of that binary is left, the file is replaced, the task is installed and started again; the service kept answering throughout and the new daemon shows it |
| Wait for the old daemon | Start a second `porter.exe daemon run` of the same binary by hand, outside the task, then run the installer | After 10 s: "the old daemon (…) still runs 10 s after its task was ended …"; the old binary is back and the task started again |
| Wait for the port | Stop that daemon; hold the daemon's port with another program, then run the installer | After 10 s: "port 7720 is still held 10 s after the Porter task was ended …"; the old binary is back and the task started again |
| Restore | After each failure above | `porter --version` prints the old version; `Get-ScheduledTask` shows the Porter task running |

A failed row is a bug report against `packaging/install.ps1`, not a reason to stop the publication: the scripts are fetched from `main` and can be fixed after it.

## Personal-data audit (2026-12-07)

The tree of `main` at 33ce0a5 (372 files), checked against the author's user name, full name, GitHub login, e-mail, host name, and the project names and folder names of the author's own registries — in text, in binary files and in file names; against home paths (`/Users/…`, `/home/…`, `C:\Users\…`), e-mail addresses, IP addresses, captured `lsof` / `ps` / `docker ps` output, and token shapes. The raw hits are not in the repository. Redo it on the final tree (step 3).

| Where | What | Decision |
|---|---|---|
| `LICENSE`, line 3 | The author's full name, copyright holder | Keep: the public owner (author, 2026-12-07) |
| `docs/superpowers/specs/2026-11-26-porter-v2-design.md`, line 5 | The author's full name as author of decisions | Keep: same |
| `README.md`, lines 3 and 38; `.github/ISSUE_TEMPLATE/config.yml`, line 4 | The GitHub owner in URLs | Keep: it is the public repository's name (T17c owns these files) |
| `schema/port-registry.v1.json`, line 3; `tests/fixtures.ts`, line 1; `tests/schema-file.test.ts`, line 8 | The v1 schema `$id` on the author's course site | Keep: the v1 schema is immutable (spec 12a); listed in the passport |
| `docs/superpowers/plans/2026-11-26-porter-v2.md`, lines 3 and 311; the spec, line 397 | The name of the internal task tracker and its POR-ticket ids | Keep: a tool name and ticket numbers, no personal value |
| Home paths in tests, fixtures and docs (`/Users/dev`, `/home/dev`, `\Users\dev`, `/home/demo` and others) | Made-up users | Keep |
| E-mail addresses | `example.com` and `made.up` addresses only | Keep |
| IP addresses | Loopback, `0.0.0.0`, the documentation range `192.0.2.0/24`, and `8.8.8.8` as a YAML scalar in `scripts/v01-cmd-scalars-golden.ts` | Keep |
| Real project names of the author's registries; terms in binary files or file names | None in the tree | — |
| Captured `lsof` / `ps` / `docker ps` output, tokens, private keys | None in the tree; gitleaks 8.21.2: 0 findings on the tree, 0 on the 322 commits of the private history | — |
| `docs/superpowers/plans/2026-12-03-v01-to-v2-switch.md` | A runbook for one machine's switch from v0.1 to v2, rehearsed on "a real v1 registry" | Keep: generic steps and results; it names no project, path or value of that registry |
| Binary files, large files | None: the brand marks are SVG with no editor metadata; no Git LFS; the largest file is `web/package-lock.json` (270 KB) | — |

**Re-run after T17a, T17b and T17c (2026-12-07).** On the merge of `main` at 2650277 into this branch (397 files), with each home path as a term of its own. Every new hit is the owner's login in the public identity: repository and `raw.githubusercontent.com` URLs, the service label `io.github.…`, the tap `MANikishin/porter` and its repository `homebrew-porter` (71 places, each context checked). They are in `crates/porter/src/identity.rs`, `crates/porter/tests/service_manager.rs`, `docs/PASSPORT.md`, `docs/architecture/c2-containers.md`, `docs/functional/02-daemon/daemon-install.md`, `docs/functional/04-install/install.md` (restored by f08ab85 after e64c978 had cut it to two lines), `packaging/homebrew/porter.rb`, `packaging/install.ps1`, `packaging/install.sh`, `schema/porter-registry.v2.json`, `tests/fixtures/e2e-registry.v2.yaml`, `tests/scripts/install-script.test.ts`, the spec and this runbook; the allow file has an entry for each. No hit of a home path, real project, host name, e-mail or first name. New home paths are made up (`/Users/somebody-else`, `/Users/x`, `C:\Users\x`) or Homebrew's own (`/home/linuxbrew`); new e-mails are `example.com`, `example.org` and the SSH host `git@github.com`; gitleaks 8.21.2: 0 findings on the tree. On the day, after any later merge, it runs again (step 3).

**What the new history needs from the old one.** Nothing to build, test or audit: the dry run on 33ce0a5 kept the tree hash and passed the docs audit. Two records stay in the private history by design: the v0.1 sources under `v0.1.0-node-legacy` (referenced by the spec, the architecture log and `scripts/v01-cmd-scalars-golden.ts`, which runs without them), and the recipe for `v01-snapshot.json` under `v2-last-with-node`.

## Dry run (2026-12-07)

`new-history.ts --from origin/main` (33ce0a5) with placeholder identity, the terms and allow files of the audit above, into a scratch directory; repeated after the review with the binary and file-name scan:

| Check | Result |
|---|---|
| Exit code | 0 |
| Commits | 2 (root + `trailerSince`), no tags, no remote; both dated in UTC (`+0000`) |
| Tree of the root commit | `c88cf85`, the same as 33ce0a5's |
| `.git` size | 2.4 MB |
| Docs audit in the new repository | No new findings; the trailer check walks from the root commit |
| Source repository | Refs and working tree unchanged |

Repeated on 4ba6767, the merge with T17a, T17b and T17c (`--allow-non-main`: that merge is not on `origin/main` yet), with the rebuilt allow file: exit 0, 2 commits dated `+0000`, root tree `da46055` the same as 4ba6767's, `.git` 2.5 MB, no tags, no remote, docs audit clean.

And on ab68d9c, after merging the ten restored feature docs (f08ab85): the scan found the owner's login 5 times in the restored `docs/functional/04-install/install.md` (URLs and the service label), so the allow file gained that file; then exit 0, root tree `980e896` the same as ab68d9c's, `.git` 2.6 MB, no tags, no remote, docs audit clean.

## Key decisions log

| Decision | Choice |
|---|---|
| Public repository | `MANikishin/porter`, a new GitHub repository with the new history; the existing one is renamed `porter-private` and stays private. Rejected: force-pushing the new history into the existing repository and making it public, because making a repository public also publishes its Actions history and logs (190 runs), and commits replaced by a force push stay reachable by SHA on GitHub until it collects them; deleting the old repository and keeping only a bundle, because a bundle alone loses the Actions record the spec cites (author: owner and name, 2026-12-07; T17d: the rest) |
| How the history is built | Two commits: the tree as it is, then `trailerSince` set to the first. One commit cannot name itself, and an audit that knows a "root" keyword would be a code change for a one-time event (T17d, 2026-12-07) |
| Export | `git archive` of the commit into a new repository, checked by tree hash. `git filter-repo` was the alternative of the spec; it starts from the old history and has to prove every path removed, the archive has none to prove (T17d, 2026-12-07) |
| Personal-terms check | In the script, from a file outside the repository, reporting term numbers only; the script stops before writing (T17d, 2026-12-07). Extended to binary files and file names, with terms masked in printed paths (review of T17d, 2026-12-07) |
| Tags | None in the public history; `v0.1.0-node-legacy` and `v2-last-with-node` stay in `porter-private` (T17d, 2026-12-07) |
| Place of this runbook | A plan under `docs/superpowers/plans/`, like the v0.1 → v2 switch: the documentation map has no slot for how-to guides (T17d, 2026-12-07) |
| Stray pushes | Every clone frozen by `pushurl` and found by a sweep, not from memory; the new repository named `porter-staging` until right before the switch, so the rename redirect keeps catching pushes to `porter`; a ref gate before and after the switch. Adds to the "Public repository" row (review of T17d, 2026-12-07) |
| First CI run | Actions off on the new repository until it is public, then one `workflow_dispatch`: the push of `main` would otherwise run the billed full matrix on a private repository (review of T17d, 2026-12-07) |

## Open questions

- The identity of the public commits: the author's name or login, and which e-mail (a GitHub noreply address is suggested).
- Whether the branch matrix of `checks.yml` widens once minutes are free (step 8).
