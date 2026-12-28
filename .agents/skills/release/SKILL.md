---
name: release
description: >
  Cut a new Worship Badi release: pick the version, bump it, pass the gates, tag and push, wait for
  the Release workflow, then publish a GitHub release with the two Mac dmgs (Apple silicon, Intel), the Windows installer, the Linux
  .deb and .tar.xz packages (x86_64 and arm64), user-facing notes and SHA-256 checksums, and keep a release/X.Y.Z branch for hotfixes. Use when the user asks
  to release, ship, cut, publish or tag a new version, to hotfix a released one, or to finish a release whose
  build already ran.
---

# Release

Facts about the build, signing, the installer and the workflow live in the [release runbook](../../../docs/release.md); this is the procedure. A request to release authorizes the push, the tag, the published release and its `release/X.Y.Z` branch. It never authorizes signing changes or a site deploy.

## 1. Check the start

Fixing a released version without shipping what `main` has since: start at [Hotfix](#hotfix).

- On `main`, in sync with `origin/main`, nothing staged or modified (untracked `.DS_Store` is fine).
- `gh run list --workflow CI --limit 3`: CI on `HEAD` should be green or still running, not failed.
- Last version: `git describe --tags --abbrev=0`. Read what changed: `git log --no-merges --format='--- %s%n%b' <last tag>..HEAD`.

## 2. Pick the version

Semver, pre-1.0: **patch** when the commits are `fix`, `perf`, `docs`, `style` or site-only; **minor** when a `feat` changes the app. Say which you picked and why. Ask the user before a major bump, or when the commits are mixed and the choice isn't clear.

## 3. Bump

- `Cargo.toml` `version`, and the `Version X.Y.Z.` sentence in `PRODUCT.md` (it states what the app is today).
- `grep -rn '<old version>' --include='*.md' --include='*.toml' --include='*.html' . | grep -v target` finds any other copy. The site links to `releases/latest`, so it needs no change.
- `Cargo.lock` follows on the next cargo command.

## 4. Gates

`python3 -I .agents/skills/quality/qa.py check --full`, then the whole `qa.py e2e` unless it passed on this code already. The first: `cargo test` (the unit tests, then `tests/video.rs`; a `video SKIP` line means it did not run, which is not a pass), `cargo clippy --all-targets -- -D warnings` and the no-network check, ending in one `QA check: PASS` or `FAIL` line ([quality](../quality/SKILL.md)). Never tag over a failed gate.

The app downloads its Bibles from the site, so the site must have every file in `BIBLES` of `src/download.rs` **before** the release. Each line must end in `OK`; if one doesn't, stop and ask the user to deploy the site:

```bash
sed -n 's/^ *file: "\(.*\)",/\1/p; s/^ *sha256: "\(.*\)",/\1/p' src/download.rs | while read -r file && read -r hash; do
  got=$(curl -fsS "https://worship.tellbadi.com/bibles/$file" | shasum -a 256 | cut -d' ' -f1)
  [ "$got" = "$hash" ] && echo "$file OK" || echo "$file WRONG: $got"
done
```

## 5. Commit, tag, push

```bash
git add Cargo.toml Cargo.lock PRODUCT.md
git commit -m "release: X.Y.Z"          # plus the attribution trailer the session asks for
git tag -a vX.Y.Z -m "Worship Badi X.Y.Z"
git push origin main vX.Y.Z
```

The tag starts [release.yml](../../../.github/workflows/release.yml), which fails if the tag and the `Cargo.toml` version differ.

## 6. Wait for the build

`gh run list --workflow Release --limit 1` gives the run id. Wait with `gh run watch <id> --exit-status` in the background (the Windows job takes the longest). If it fails, read `gh run view <id> --log-failed`, fix the cause in a new commit, and ask the user before moving the pushed tag to it (`git tag -d vX.Y.Z && git push --delete origin vX.Y.Z`, then tag and push again).

## 7. Collect the files

Download into a new, empty scratch directory: `gh run download <id> -D <dir>`. The files are published under the names they have:

| Artifact | Files it holds |
|---|---|
| `worship-badi-macos-apple-silicon` | `Worship-Badi-X.Y.Z-macos-apple-silicon.dmg` |
| `worship-badi-macos-intel` | `Worship-Badi-X.Y.Z-macos-intel.dmg` |
| `worship-badi-X.Y.Z-windows-x64` | `Worship-Badi-X.Y.Z-x64-setup.exe` |
| `worship-badi-X.Y.Z-linux-x86_64` | `Worship-Badi-X.Y.Z-amd64.deb`, `Worship-Badi-X.Y.Z-linux-x86_64.tar.xz` |
| `worship-badi-X.Y.Z-linux-arm64` | `Worship-Badi-X.Y.Z-arm64.deb`, `Worship-Badi-X.Y.Z-linux-arm64.tar.xz` |

Seven files. Checksums: `shasum -a 256` on those seven (Linux: `sha256sum`), one line per file.

The five `…-debug` artifacts hold the debug files that name a user's `crash.log` frames (two `.dSYM` folders, `worship_badi.pdb`, two `.debug` files; [crash logs](../../../docs/release.md#crash-logs)). Workflow artifacts expire after 90 days, so zip their contents into `Worship-Badi-X.Y.Z-debug-files.zip` (`zip -r`, keeping the `.dSYM` folders whole) and publish it as the eighth asset, outside the checksums.

## 8. Write the notes

Start from the last release (`gh release view <last tag> --json body -q .body`) and keep its shape:

1. One sentence on what this version means for a worship team.
2. `## What's changed`, grouped under bold headings (**Faster**, **Smoother output**, **New**, **Fixed**…), one plain-language bullet per change people will notice. Merge related commits; leave out refactors, docs, tests and site changes. Mark platform-only changes (`Windows:`).
3. `## Install`: copy it from the last release, change only the version in the file names. Edit it only when signing, minimum systems or the files changed. The first release with two Mac files or a `.tar.xz` rewrites those parts from the README's *Install*: how to tell the two kinds of Mac apart (Apple menu → *About This Mac*: *Chip* is Apple silicon, *Processor* is Intel), that either file replaces the universal app and keeps the library, and the `.tar.xz` in place of the `.tar.gz`.
4. `## Checksums (SHA-256)`: the `shasum` output in a code block.

A release whose `SCHEMA_VERSION` (in `src/db.rs`) is higher than the last release's adds one bullet: after updating, an older version refuses the library, and going back takes the copy made before the update (the README's *Go back to an earlier version*); 0.1.0–0.1.2 must never be reinstalled, as they open it anyway.

Write in `PRODUCT.md`'s voice (warm and plain, never salesy), and claim nothing the commits don't show.

## 9. Publish

```bash
gh release create vX.Y.Z --verify-tag --title "Worship Badi X.Y.Z" --notes-file <notes.md> \
  <dir>/Worship-Badi-X.Y.Z-macos-apple-silicon.dmg <dir>/Worship-Badi-X.Y.Z-macos-intel.dmg \
  <dir>/Worship-Badi-X.Y.Z-x64-setup.exe \
  <dir>/Worship-Badi-X.Y.Z-amd64.deb <dir>/Worship-Badi-X.Y.Z-arm64.deb \
  <dir>/Worship-Badi-X.Y.Z-linux-x86_64.tar.xz <dir>/Worship-Badi-X.Y.Z-linux-arm64.tar.xz \
  <dir>/Worship-Badi-X.Y.Z-debug-files.zip
```

Use `--draft` only when the user wants to review first. Then `gh release view vX.Y.Z` to check it is marked Latest with all eight assets, and give the user its URL.

Then keep the released commit as a branch, so a [hotfix](#hotfix) can start from it:

```bash
git push origin 'vX.Y.Z^{commit}:refs/heads/release/X.Y.Z'
```

Never name the branch `vX.Y.Z`: with a tag of the same name, git refuses to push either by its short name. Push it only now, as the tag can still move until the build passes (step 6).

## 10. Tell the user what the site needs

The landing page ([development](../../../docs/development.md#landing-page)) links to `releases/latest`, so a release needs no change there by itself, apart from the Bible file of step 4. When this one adds a system, an import format, a language or a feature the page should show, or changes the install steps, list those changes for the user. Make them only if asked, and deploy only when the user says so.

## Hotfix

A fix to released version A.B.C ships as the next free patch version, from the branch `release/A.B.C`, with nothing else `main` has gained.

1. Work in a separate worktree, never by switching the main checkout: `git fetch origin && git worktree add <dir> -b release/A.B.C origin/release/A.B.C`. A release from before these branches existed has none: make it first with the push in step 9.
2. Put the fix there. If `main` already has it, `git cherry-pick -x <commit>`. **Never add a migration or raise `SCHEMA_VERSION`**: `main` may already use that number for another change, and a library that ran the hotfix's would skip it. A fix that needs one ships from `main`.
3. Push the branch; CI runs on `release/**`. Then follow steps 1 to 9 with `release/A.B.C` in place of `main`. The new version gets its own `release/` branch in step 9, and the next hotfix starts from that one.
4. When a higher version is already published, add `--latest=false` to `gh release create`: the site and the README send people to `releases/latest`.
5. Merge the released commit back, so the fix and its tag are in `main`: `git merge vX.Y.Z` on `main`. In a version conflict (`Cargo.toml`, `Cargo.lock`, `PRODUCT.md`) keep the higher one. Run the gates of step 4 again, then push.

## Hand-off

State the version and why, the gate results, the release URL, and what wasn't checked: no build is opened or installed by this procedure, and none is signed.
