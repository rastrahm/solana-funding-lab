# Results — solana-funding-lab

Verification of `doc/` against the code on the `documentacion` branch, and the measured close of the lab. Spanish: [resultados.md](../resultados.md).

## Verification

The five documents describe the system that is running: the `/withdrawals` resource, the states `accepted → processing → settled | failed`, idempotency, the worker, the devnet rail, and a deploy that does not need Docker.

These sentences were still written as open design. They were corrected in the Spanish sources before translation:

| Document | It said | The code does |
| --- | --- | --- |
| [development-plan.md](development-plan.md) | No code phase was authorized | Phases 0 through 4 are implemented. The table defaults (own Redis queue, 3 attempts, memo, SPL only, lab mint) are the ones that shipped |
| [use-cases.md](use-cases.md) | The attempt cap and the on-chain mark would be chosen in phases 2 and 3 | 3 attempts. Memo `sfl:` plus the SHA-256 of the `Idempotency-Key`. A definitive failure does not retry |
| [use-cases.md](use-cases.md) | `destination` was a “destination account” | It is the recipient wallet pubkey. The rail transfers to its associated token account and creates that account when it is missing |
| [use-cases.md](use-cases.md) | The mint could be the lab mint or devnet USDC | The rail settles only the configured mint. Another mint is a definitive failure |
| [flowchart.md](flowchart.md) and [flow-diagram.md](flow-diagram.md) | If “the network drops”, the demo closes `settled` through the stub | The stub is chosen at startup, when `SOLANA_KEYPAIR_PATH` or `SOLANA_MINT` is missing, or when the mint does not load. Once the devnet rail is active, an RPC failure retries or closes as `failed` |
| [class-diagram.md](class-diagram.md) | The diagram was a target model, not the code | The roles match. The “How this maps to the code” section notes the shape differences: `amount` is a string in the body, `SettlementOutcome` is an enum, the job is `{uuid}:{attempt}`, and the claim is `claim_attempt` |

One gap the flowchart did not state is now written down: if the `accepted` insert commits and the enqueue fails, the row stays `accepted` and a replay does not enqueue it again.

What already matched, and did not need a change of meaning:

- `201` on create, `200` on replay, `422` when the same key arrives with a different body, `400` with no key or an invalid body, `404` on an unknown `GET`.
- “Same body” is `amount`, `mint`, and `destination`. The amount is compared as an integer.
- The key is global. Two keys are two withdrawals.
- A replay does not insert or enqueue. A terminal status is not settled again. The move to `processing` is a compare-and-set.
- `GET /health` is process liveness. It does not read Postgres, Redis, or devnet.
- Postgres is the source of truth for the request. The HTTP response does not wait for the transaction.
- The implemented route is `GET /withdrawals/{id}`.

## Limits that still hold

- There is no user. The key’s UNIQUE constraint is process-wide.
- A request whose row stayed `accepted` and never entered the queue is not enqueued again by a replay.
- If the process dies after taking the job and before closing the status, the row can stay `processing`. Nothing sweeps it back.
- The memo search looks at the treasury’s recent signatures. That is enough for this lab.
- The HTTP response does not return the `Idempotency-Key`.

## Lab close

| Phase | Commit | What landed |
| --- | --- | --- |
| 0 | `a76a829` | Axum process, `GET /health`, `withdrawals` table |
| 1 | `6df032a` | `POST /withdrawals` and `GET /withdrawals/{id}` with idempotency |
| 2 | `588cd55` | Worker, own Redis queue, stub, cap of 3 attempts |
| 3 | `8cb3891` | SPL transfer on devnet and a memo so the same withdrawal is not settled twice |
| 4 | `7530847` | Release binary, user systemd unit, README with the curls |

On this host the `solana-funding-lab.service` unit is active at `http://127.0.0.1:18080`. Postgres and Redis are native. The rail that loaded is devnet.

| Piece | Value |
| --- | --- |
| RPC | `https://api.devnet.solana.com` |
| Mint | `7qWEuT8tzSp1CFRCPL3WYHkg6ZdiAkSNWvvxjFMGiVFb`, 6 decimals |
| Unit | user systemd, `WantedBy=default.target` |

Checklist measured against that URL, with key `5b0afcfc-e8b8-4793-8aa2-de14436d7919`:

| Step | Result |
| --- | --- |
| `GET /health` | `200` `{"status":"ok"}` |
| `POST` of `1000000` base units to `EdKTKkUbsUC1ZGqKdk4uddaNf278etKtKYtBGnXC2zxZ` | `201`, id `09437bc2-dfd6-4e53-bf3e-1b7a400fd171`, status `accepted` |
| Same `POST` | `200` and the same id |
| Same key and amount `2000000` | `422` `idempotency key already used with a different body` |
| `GET` of that id | `processing`, then `settled` |

`settlement_ref`: `5Hkvg7tgZuxjEBDCdieDNpVepjbsQydFfPS13VAtRM6hPucPxqr8GrxMhYJFUYunT9avoBwTPkBpUxGjTTRPkKr`.

An earlier settlement, with key `phase3-smoke-1`, left signature `RmpPArCqFaW7bYtCXqyUcCtMKTHYyu99GEjUSouVHn81fSvpQF3kK8RzG1Lx3ZBjTkv8gZP9bJ6GVhoxdaJMgAx` and memo `sfl:12bbce85aaf25cb764fbd7d555d63536dec6ec9c4cd0bc338e4166c5cbffc67e`.

The repo tests, run while writing this document: 16 passed, 0 failed. The plan asked for three critical cases (happy path, idempotency, no double settle), not a suite per phase. The repo has 16 because each phase added its own, and they cover those three plus the retry cap.
