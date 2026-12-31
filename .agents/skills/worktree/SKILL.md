---
name: worktree
description: Opens or removes a KeyMeter Git worktree under ../keymeter.worktrees. Use when asked to create, open, switch to, remove, delete, or clean up a worktree, or when invoked as $worktree.
---

# Worktree

```text
$worktree <branch>
$worktree remove [branch]
```

Treat `remove`, `delete`, `rm`, `drop`, `cleanup`, and equivalent wording in any language as removal requests. With no argument, show `git worktree list` and ask what the user wants.

## Paths

Use the first entry of `git worktree list --porcelain` as the base repository. The session may already be in a linked worktree.

Branch names are untrusted input: Git allows characters such as `$`, `(` and `;` in them. Before using a name in any command, require it to match `^[A-Za-z0-9][A-Za-z0-9._/-]*$` and pass `git check-ref-format --branch`. Otherwise, stop and ask the user. Paths can contain such characters too: in the commands below, `<path>`, `<base>` and `<branch>` stand for quoted shell variables, such as `"$path"`, or separate process arguments. Never paste their text into a command.

Place linked worktrees in `<base>/../keymeter.worktrees`, and always pass the absolute path to Git. Replace every `/` in the branch name with `-` for the directory name. For example, `feature/input-history` goes in `keymeter.worktrees/feature-input-history`.

## Open

1. Check `git worktree list --porcelain`. If the requested branch is already checked out, use its registered path. If the destination is occupied by a different branch, a detached worktree, or another directory, report the collision and ask for a different path.
2. For a new worktree, run `git fetch origin`. From the base repository, use the matching command:
   - Local branch exists: `git worktree add -- "<path>" "<branch>"`
   - Only the remote branch exists: `git worktree add --track -b "<branch>" -- "<path>" "origin/<branch>"`
   - New branch: `git worktree add --no-track -b "<branch>" -- "<path>" origin/main`
3. In Claude Code, enter the path with `EnterWorktree` when available. Otherwise use `cd "<path>"`. If shell calls reset the working directory, set it explicitly for each call and use `git -C "<path>"` for Git commands.
4. Report the path and branch.

Cargo resolves dependencies during the build. Each worktree has its own `target/` by default, so the first build can take longer.

## Isolate manual runs

Linux worktrees share the default per-user database and the one-monitor-per-user lock. Before starting a monitor, run `pgrep -u "$(id -u)" -ax keymeter`, which also finds monitors started with another environment. If one is running, do not start a second one on the same display: a separate `XDG_RUNTIME_DIR` bypasses the per-user lock, and with another database both would count the same input. Ask the user to stop it, or use an isolated X server as described in the [testing guide](../../../docs/testing.md). For a manual run, create a private temporary directory and use both a dedicated `XDG_RUNTIME_DIR` and an explicit `--database` path inside that directory.

```bash
run_dir="$(mktemp -d)" || exit 1
export XDG_RUNTIME_DIR="$run_dir"
# Keep this environment and database path for every command in the run.
cargo run -p keymeter-collector -- status --database "$run_dir/statistics.sqlite3"
```

Use the same environment and database for start, status, pause, resume, stop, and stats. The [Linux service](../../../apps/collector/src/service.rs) puts the control lock at `$XDG_RUNTIME_DIR/keymeter.lock` when the variable is set and beside the chosen database with a `.lock` extension when it is unset. `monitor` always holds the lock beside the database too. An explicit `--database` alone still uses the shared lock when the normal `XDG_RUNTIME_DIR` is set. Stop an isolated monitor before cleaning up its directory.

On Windows, use a dedicated `LOCALAPPDATA` in place of `XDG_RUNTIME_DIR`, and look for running monitors with `Get-Process keymeter`. There is no isolated server: every monitor in the session counts the same input, so do not start a second one while the user's monitor is running.

```powershell
$runDir = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
$env:LOCALAPPDATA = (New-Item -ItemType Directory $runDir).FullName
cargo run -p keymeter-collector -- status --database "$runDir\statistics.sqlite3"
```

## Remove

1. Match the exact branch (`refs/heads/<branch>`) or the current directory to a registered linked worktree, and use its registered path. Never match by directory name: `feature/a` and `feature-a` share one. At the base repository with no name, list the worktrees and ask which one to remove. Keep the base repository and limit removal to the requested worktrees.
2. Check for work or processes that removal could affect:
   - `git -C "<path>" status --porcelain --untracked-files=all` must be empty. Review ignored files for local data that should be kept, including any manual-run database.
   - On a detached HEAD, `git -C "<path>" log --oneline HEAD --not --branches --remotes` must be empty.
   - Check for other processes with a working directory or executable inside the worktree. On Linux, inspect `/proc/*/cwd` and `/proc/*/exe` for editors, agent sessions, or a running collector.
3. If a check finds anything at risk, report it and ask before proceeding. Get an explicit yes before stashing, committing, killing a process, using `--force`, or deleting a branch. Follow [AGENTS.md](../../../AGENTS.md) for commit and push restrictions.
4. Leave the worktree before removing it. If entered with Claude Code's `EnterWorktree`, use `ExitWorktree` with action `keep`, then move to the base repository. Run `git -C "<base>" worktree remove -- "<path>"`. If Git refuses, report why and ask before retrying with `--force`. Keep the branch unless the user explicitly confirms deletion.
5. Report the removed path, branch disposition, and current directory. If the session cannot move to the base repository, provide its path.
