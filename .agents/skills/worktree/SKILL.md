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

Place linked worktrees in `<base>/../keymeter.worktrees`. Replace every `/` in the branch name with `-` for the directory name. For example, `feature/input-history` goes in `keymeter.worktrees/feature-input-history`.

## Open

1. Check `git worktree list --porcelain`. If the requested branch is already checked out, use its registered path. If the destination is occupied by a different branch, a detached worktree, or another directory, report the collision and ask for a different path.
2. For a new worktree, validate the branch name with `git check-ref-format --branch` and run `git fetch origin`. From the base repository, use the matching command:
   - Local branch exists: `git worktree add -- "<path>" "<branch>"`
   - Only the remote branch exists: `git worktree add --track -b "<branch>" -- "<path>" "origin/<branch>"`
   - New branch: `git worktree add --no-track -b "<branch>" -- "<path>" origin/main`
3. In Claude Code, enter the path with `EnterWorktree` when available. Otherwise use `cd "<path>"`. If shell calls reset the working directory, set it explicitly for each call and use `git -C "<path>"` for Git commands.
4. Report the path and branch.

Cargo resolves dependencies during the build. Each worktree has its own `target/` by default, so the first build can take longer.

## Isolate manual runs

Linux worktrees share the default per-user database and the one-monitor-per-user lock. For a manual run, create a private temporary directory and use both a dedicated `XDG_RUNTIME_DIR` and an explicit `--database` path inside that directory.

```bash
run_dir="$(mktemp -d)" || exit 1
export XDG_RUNTIME_DIR="$run_dir"
# Keep this environment and database path for every command in the run.
cargo run -p keymeter-collector -- status --database "$run_dir/statistics.sqlite3"
```

Use the same environment and database for start, status, pause, resume, stop, and stats. The [Linux service](../../../apps/collector/src/service.rs) puts the lock at `$XDG_RUNTIME_DIR/keymeter.lock` when the variable is set and beside the chosen database with a `.lock` extension when it is unset. An explicit `--database` alone still uses the shared lock when the normal `XDG_RUNTIME_DIR` is set. Stop an isolated monitor before cleaning up its directory.

## Remove

1. Match the named branch or current directory to a registered linked worktree. At the base repository with no name, list the worktrees and ask which one to remove. Keep the base repository and limit removal to the requested worktrees.
2. Check for work or processes that removal could affect:
   - `git -C "<path>" status --porcelain --untracked-files=all` must be empty. Review ignored files for local data that should be kept, including any manual-run database.
   - On a detached HEAD, `git -C "<path>" log --oneline HEAD --not --branches --remotes` must be empty.
   - Check for other processes with a working directory or executable inside the worktree. On Linux, inspect `/proc/*/cwd` and `/proc/*/exe` for editors, agent sessions, or a running collector.
3. If a check finds anything at risk, report it and ask before proceeding. Get an explicit yes before stashing, committing, killing a process, using `--force`, or deleting a branch. Follow [AGENTS.md](../../../AGENTS.md) for commit and push restrictions.
4. Leave the worktree before removing it. If entered with Claude Code's `EnterWorktree`, use `ExitWorktree` with action `keep`, then move to the base repository. Run `git -C "<base>" worktree remove -- "<path>"`. If Git refuses, report why and ask before retrying with `--force`. Keep the branch unless the user explicitly confirms deletion.
5. Report the removed path, branch disposition, and current directory. If the session cannot move to the base repository, provide its path.
