# Class diagram — solana-funding-lab

Source: [`parametros-proyecto.md`](../../parametros-proyecto.md). Model the code implements (Axum, sqlx, Redis queue, Solana rail). Spanish: [diagrama-de-clases.md](../diagrama-de-clases.md).

## Model

```mermaid
classDiagram
  direction TB

  class ApiRouter {
    +post_withdrawal(body, idempotency_key) Withdrawal
    +get_withdrawal(id) Withdrawal
    +health() Health
  }

  class WithdrawalService {
    +create(request, key) Withdrawal
    +find_by_id(id) Withdrawal
  }

  class WithdrawalRepository {
    +find_by_idempotency_key(key) Withdrawal
    +find_by_id(id) Withdrawal
    +insert_accepted(withdrawal) Withdrawal
    +compare_and_set_status(id, from, to) bool
  }

  class Withdrawal {
    +id: Uuid
    +idempotency_key: String
    +amount: u64
    +mint: String
    +destination: String
    +status: WithdrawalStatus
    +attempt_count: u32
    +settlement_ref: String
    +last_error: String
    +created_at: Timestamp
    +updated_at: Timestamp
  }

  class WithdrawalStatus {
    <<enumeration>>
    accepted
    processing
    settled
    failed
  }

  class CreateWithdrawal {
    +amount: u64
    +mint: String
    +destination: String
  }

  class WithdrawalQueue {
    +enqueue(withdrawal_id) void
  }

  class WithdrawalWorker {
    +handle(job) void
  }

  class SettlementRail {
    <<interface>>
    +settle(withdrawal) SettlementOutcome
  }

  class StubRail {
    +settle(withdrawal) SettlementOutcome
  }

  class SolanaDevnetRail {
    +settle(withdrawal) SettlementOutcome
  }

  class SettlementOutcome {
    +confirmed: bool
    +transient: bool
    +settlement_ref: String
    +reason: String
  }

  ApiRouter --> WithdrawalService
  ApiRouter ..> CreateWithdrawal
  WithdrawalService --> WithdrawalRepository
  WithdrawalService --> WithdrawalQueue
  WithdrawalService ..> Withdrawal
  WithdrawalRepository ..> Withdrawal
  Withdrawal --> WithdrawalStatus
  WithdrawalWorker --> WithdrawalRepository
  WithdrawalWorker --> WithdrawalQueue
  WithdrawalWorker --> SettlementRail
  SettlementRail <|.. StubRail
  SettlementRail <|.. SolanaDevnetRail
  SettlementRail ..> SettlementOutcome
```

`settlement_ref` and `last_error` stay empty until the worker closes the request. On devnet, `settlement_ref` is the signature. On the stub, it is a reference marked as stub.

## Where each piece lives

| Piece | Module | Role |
| --- | --- | --- |
| `ApiRouter` | `src/api` | HTTP: header, body, codes. No SQL and no RPC |
| `Withdrawal`, `WithdrawalStatus`, `CreateWithdrawal` | `src/domain` | The request and the states |
| `WithdrawalService` | `src/api` | Idempotency: lookup, insert, `422`, enqueue only when the row is new |
| `WithdrawalRepository` | `src/db` | sqlx. UNIQUE on `idempotency_key`. Postgres is the off-chain source of truth |
| `WithdrawalQueue` | `src/queue` | Publish one job per new withdrawal |
| `WithdrawalWorker` | `src/queue` | Consume, transition states, ask for settlement, retry up to the cap |
| `SettlementRail` | `src/rail` | Port. The worker does not know RPC or stub details |
| `StubRail` | `src/rail` | Reserve when the devnet rail does not load at startup |
| `SolanaDevnetRail` | `src/rail` | Builds and sends the SPL transfer on devnet |

`programs/` (an Anchor program) is optional. v1 can settle with an SPL transfer and no program of its own. If a program appears later, `SolanaDevnetRail` calls it; it does not show up as another use case.

## Design rules

- Enqueue **after** persisting `accepted`.
- One key, one row. The replay does not create a job.
- The worker settles at most once: a terminal status is a no-op, and the change to `processing` is a compare-and-set.
- `SolanaDevnetRail` talks only to **devnet**. The stored signed transaction is what stops a second transfer. The memo `sfl:` plus the SHA-256 of the key is the second check.
- The queue is an own Redis list. The `WithdrawalQueue` port does not depend on that choice.
- No `unwrap` of chain libraries inside the HTTP handler.

## How this maps to the code

The diagram names the roles. The code splits them like this:

- The body `amount` is a string. After validation, the domain stores a `u64`.
- The HTTP response does not include `idempotency_key`, `attempt_count`, `created_at`, or `updated_at`. Those fields live in Postgres; `attempt_count` is used by the compare-and-set.
- `SettlementOutcome` is an enum: confirmed with `settlement_ref`, transient with a reason, or definitive with a reason.
- The worker’s compare-and-set is `claim_attempt`, not a generic status change. The queue job is `{uuid}:{attempt}`.
- At startup, an enum chooses `StubRail` or `SolanaDevnetRail`. The worker stays generic over the port.

## What this diagram does not model

UI, OAuth, multi-rail, Kafka, multi-tenant, MPC custody, mainnet.
