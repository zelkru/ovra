# Branching and integration

Work flows from `feature/<topic>` into `develop`, then from a verified
`develop` into `main`. Keep `main` suitable for release. The
[CI workflow](../../.github/workflows/ci.yml) runs checks on pushes to
all three branch patterns and on pull requests targeting `develop` or
`main`. Routing and promotion are review decisions. CI does not merge
branches or enforce branch protection.

## Start a change

1. Read the [current status](../planning/status.md) and
   [decision log](../planning/decisions.md). Check open pull requests for
   overlapping work and agree on ownership of shared files and APIs.
2. Inspect `git status --short --branch`, the staged diff and the working
   diff. Preserve pending work. Use a separate checkout for independent
   work when another contributor is editing the same checkout.
3. Fetch `origin` and branch from the latest `origin/develop`. Use a single
   short topic after the slash, such as `feature/mic-monitoring`. Keep fixes
   and documentation changes on topic branches too.

```sh
git fetch origin
git switch --no-track -c feature/mic-monitoring origin/develop
```

## Checkpoint and review

- Group commits by feature or section. Write English messages in
  `type(scope): description` form, such as
  `fix(audio): bound the microphone queue at startup`. Omit co-author
  trailers. Inspect staged paths, patches and outgoing commits before
  publishing. Keep local tooling, private notes and build artifacts out of Git.
- Push coherent, tested checkpoints to the topic branch. Open the feature
  pull request against `develop`. Include observed behavior, test results,
  outstanding risks and any dependencies on other changes.
- When `develop` advances, review the incoming diff and merge the latest
  `origin/develop` into the topic branch where necessary. Resolve conflicts
  by preserving both intended behaviors and testing them together. Coordinate
  disputed changes with the other contributor before resolving them.

Run the same checks as CI from the workspace root. See
[Building](building.md) for dependencies and [Quality](quality.md) for
manual checks, hardware tests and performance budgets.

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

## Integrate and promote

1. Review the feature diff against `develop`. Wait for both Windows and
   Ubuntu checks on the exact feature revision. Preserve the
   individual commits when merging into `develop`.
2. Verify the integrated `develop` revision on both platforms. Run the
   relevant smoke tests and record hardware, settings and unresolved
   limitations. A passing build alone cannot establish audio latency.
3. Promote only from `develop` to `main`. Review everything
   since the previous promotion. If `develop` changes, review and verify
   the new revision. Merge only after both checks pass and the included
   changes are ready. Confirm the resulting `main` run.

A fast-forward integration is appropriate when the verified commit already
contains the target branch and repository rules permit direct updates.
Otherwise use a pull request. Never use a force push for promotion.

## Handoff and recovery

Update [status](../planning/status.md) with the branch, completed work,
tests actually run, remaining failures and the next reproducible step.
Record the reason for design decisions in the
[decision log](../planning/decisions.md) and update the affected architecture
or product document. Include enough detail to reproduce a failure from a
fresh checkout without private machine paths.

If a regression reaches `develop`, pause promotion. Create a topic branch
from `develop`, reproduce the failure and add a regression test. Fix it or
revert the offending commit. For a merge revert, verify the parent that
represents the previous integration state before selecting the mainline.
Run the same checks and review the rollback through `develop`. If `main`
is affected, verify the entire promotion diff before promoting the repair.
Avoid rewriting shared history or force-pushing over other contributors.
