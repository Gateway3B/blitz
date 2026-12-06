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
| `g3: container size queries` | `@container` size queries, named containers, the `container` shorthand and `cq*` units. `resolve()` now alternates style and layout until every size container's content box matches the size its descendants were styled against (`packages/blitz-dom/src/container_queries.rs`). Needs the Stylo patch below. | g3-ui's app shell, pages and headers are query containers (82 `@container` rules across the g3 apps); nothing existed upstream. | One PR to Blitz once the Stylo change is released. Not done: size containment of the container's own intrinsic size (needs Taffy support), `container-type: scroll-state`, style queries. |

## Stylo

Blitz uses Stylo from crates.io. The `g3` branch patches it (workspace
`[patch.crates-io]`, pinned by `rev`) to
[Gateway3B/stylo](https://github.com/Gateway3B/stylo) branch `g3`, which is
Stylo `v0.25.0` plus:

| Commit | What | Why | Upstream plan |
| --- | --- | --- | --- |
| `Enable container queries in Servo mode behind layout.css.container-queries.enabled` | The `@container` rule, the `container` shorthand and the `cq*` units were compiled for Gecko only (`cfg!(feature = "gecko")` / `engine = "gecko"`). They are now gated on the existing preference. | Without it no embedder outside Gecko can evaluate a container query, whatever `query_container_size` returns. | PR to `servo/stylo`. |
