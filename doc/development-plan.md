# Development plan — solana-funding-lab

Source: [`parametros-proyecto.md`](../../parametros-proyecto.md) and the rest of `doc/`. Spanish: [planificacion-desarrollo.md](../planificacion-desarrollo.md). Results: [results.md](results.md).

Portfolio lab: a Rust API that accepts a withdrawal, queues it, and settles it on **Solana devnet**. It is not an exchange and not a production custodian.

**Status:** phases 0 through 4 are implemented. This page is the plan they were built with. The measured close is in [results.md](results.md).

**Each phase waited for a clear verb in a new message** (for example `hacé la fase 0`). Finishing a phase did not authorize the next one.

## Principles

| Rule | Application |
| --- | --- |
| Authorization | One phase per message. Do not start the next one or “finish it along the way” |
| Scope | UC1–UC8. No UI, OAuth, Kafka, multi-rail, multi-tenant, mainnet, or KYC |
| Tests | Three critical ones in total: happy path, idempotency, no double settle. Not a seven-phase TDD plan |
| Language | Code and commits in English. Docs in Spanish, with a copy in `doc/en/` |
| Deploy | Binary + systemd. Native Postgres and Redis. Docker is not a requirement |
| Honesty | The README and the demo say **devnet / lab** |

## Design documents

| Document | What it contributes |
| --- | --- |
| [use-cases.md](use-cases.md) | UC1–UC8, HTTP codes, test criteria |
| [flowchart.md](flowchart.md) | Branches of `POST`, the worker, and `GET` |
| [flow-diagram.md](flow-diagram.md) | Path from client to API to queue to rail, and the states |
| [class-diagram.md](class-diagram.md) | Modules, the rail port, UNIQUE, and compare-and-set |
| [results.md](results.md) | Verification of these documents and the close of the lab |

## Decisions closed when a phase was authorized

They did not block this documentation. They had to be named in that phase’s message, or the default was accepted:

| Phase | Decision | Default if the message did not choose otherwise |
| --- | --- | --- |
| 2 | Own queue or a crate such as Apalis | Simple own queue on Redis |
| 2 | Retry cap | 3 attempts; a definitive failure does not retry |
| 3 | PDA or memo with the hashed `Idempotency-Key` | Memo with the hashed key in the SPL transaction |
| 3 | Own Anchor program, or SPL transfer only | SPL transfer only, no `programs/` |
| 3 | Own mint or devnet USDC | Lab mint created on devnet, documented in the README |

Phases 0 through 4 were implemented with these defaults. No phase message chose the other option.

## Phase 0 — Skeleton

**Goal:** an Axum process that answers health and a Postgres schema for withdrawals. No domain `POST` and no chain.

| Field | Detail |
| --- | --- |
| **Delivery** | Binary, `GET /health`, sqlx migration for `withdrawals`, layout `api` / `domain` / `db` / `queue` / `rail` empty or minimal |
| **Use cases** | UC5 |
| **Done** | The process starts and `/health` responds `200`. The migration applies on local Postgres |
| **Out of scope** | HTTP idempotency, worker, Redis required at runtime, Solana |
| **Authorization** | `hacé la fase 0` |

## Phase 1 — API and idempotency, no on-chain

**Goal:** `POST /withdrawals` and `GET /withdrawals/{id}` according to the flowchart. The row stays `accepted`. There is no worker.

| Field | Detail |
| --- | --- |
| **Delivery** | Handler, service, repository. UNIQUE on `idempotency_key`. Race: conflict and reread |
| **Use cases** | UC1, UC2, UC3, UC4 |
| **Tests** | Same key and same body → same `id` and one row. Same key and another body → `422`. No key → `400`. Unknown id → `404` |
| **Done** | Those tests pass. No test talks to devnet |
| **Out of scope** | A real queue, `processing` / `settled` / `failed`, a rail |
| **Authorization** | `hacé la fase 1` |

## Phase 2 — Worker, states, and stub rail

**Goal:** after `accepted`, a worker takes the request to `settled` or `failed` without a Solana RPC.

| Field | Detail |
| --- | --- |
| **Delivery** | `WithdrawalQueue`, `WithdrawalWorker`, `StubRail`, the state-diagram transitions, bounded retries |
| **Use cases** | UC6, UC7, and UC8 on the off-chain side |
| **Tests** | Happy path: `accepted` → `settled` through the stub. A repeated job or a terminal status → one settlement. A definitive failure → `failed` |
| **Done** | A `POST` followed by the worker can be read as `settled` on `GET`, with a stub reference |
| **Out of scope** | A devnet signature, an Anchor program, deploy to the server |
| **Authorization** | `hacé la fase 2` |

## Phase 3 — Solana devnet adapter and on-chain no-double-settle

**Goal:** the worker settles with SPL on devnet and cannot send two settlements of the same withdrawal.

| Field | Detail |
| --- | --- |
| **Delivery** | `SolanaDevnetRail`. On-chain mark (default: hashed memo). `settlement_ref` = the signature when the network confirms |
| **Use cases** | UC6 and UC8 with the real rail |
| **Tests** | The no-double-settle test stays green with the adapter (the second run sends no other transaction). The devnet happy path may be a manual smoke if the environment has no RPC in CI |
| **Done** | A lab withdrawal reaches `settled` with a devnet signature, or the stub stays documented as the reserve when the network is down |
| **Out of scope** | Mainnet, third-party funds, Docker, UI |
| **Authorization** | `hacé la fase 3` |

## Phase 4 — Server and demo

**Goal:** the service stays on the server and the README shows the path with curl.

| Field | Detail |
| --- | --- |
| **Delivery** | Binary + systemd (or the pattern the server already uses). Native Postgres and Redis. README in Spanish: what it is, what it is not, curls for create, replay, `422`, and `GET` until `settled` |
| **Use cases** | A demonstration of UC1–UC8, with no new cases |
| **Done** | Curl checklist against the host URL: `accepted` and then `settled` on devnet, or `settled` through the stub if the rail does not load at startup, said in the README |
| **Out of scope** | Product features outside the spec |
| **Authorization** | `hacé la fase 4` |

## Map

```text
Phase 0  → UC5, schema
Phase 1  → UC1, UC2, UC3, UC4
Phase 2  → UC6, UC7, UC8 with the stub
Phase 3  → UC6 and UC8 on devnet
Phase 4  → demo on the server and README
```

Done criterion of the lab, at the close of phase 4: the service lives on the server and a withdrawal can be shown `accepted → settled` on devnet, or `settled` through the stub if the rail does not load at startup, documented.

## How the work was done

1. Authorize a phase with a verb in the message (`hacé la fase 0`, and the matching number).
2. Implement only that phase.
3. Show that phase’s done criterion.
4. Stop. The next phase does not start by itself.

That cycle closed at phase 4.
