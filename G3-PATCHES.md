# G3 patches

This fork's `g3` branch is upstream `DioxusLabs/blitz` `main` plus the commits
below, oldest first. `main` here mirrors upstream untouched. Each upstream PR is
one squashed commit titled `g3: <what> (DioxusLabs/blitz#NNNN)`; our own work
uses the same `g3:` prefix without a PR number. Review this file on every
rebase. The plan these serve is in [G3-ROADMAP.md](G3-ROADMAP.md).

Base: upstream `main` at `56fe76f18` (2026-12-04).

## Tooling (not for upstream)

| Commit | What |
| --- | --- |
| `g3: roadmap, patch list and CSS feature probes` | `G3-ROADMAP.md`, this file, `g3/probes` (a page whose swatches turn green per working CSS feature), `g3/tools/probe-report.mjs` (reads a screenshot of it), `g3/tools/local-patch-check.mjs` |

## Carried upstream PRs

| PR | What | Why we carry it | Upstream | Conflict notes |
| --- | --- | --- | --- | --- |

## Our own engine work

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
