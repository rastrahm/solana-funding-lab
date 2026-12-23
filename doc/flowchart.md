# Proposed flowchart — solana-funding-lab

Source: [`parametros-proyecto.md`](../../parametros-proyecto.md). Decisions for `POST`, the worker, and `GET`. Spanish: [flujograma-propuesto.md](../flujograma-propuesto.md).

The end-to-end view and the sequence are in the [flow diagram](flow-diagram.md). The use cases are in [use cases](use-cases.md).

## 1. POST /withdrawals

```mermaid
flowchart TD
  A([Start: POST /withdrawals]) --> B{Idempotency-Key present?}
  B -->|No| B1[400 Bad Request]
  B1 --> Z([End])
  B -->|Yes| C{Body valid?}
  C -->|No| B1
  C -->|Yes| D[Look up withdrawal by key]
  D --> E{Exists?}
  E -->|Yes| F{Same amount, mint, and destination?}
  F -->|No| G[422 Unprocessable Entity]
  G --> Z
  F -->|Yes| H[Return the same id and the current resource]
  H --> Z
  E -->|No| I[Insert status accepted]
  I --> J{UNIQUE conflict from a race?}
  J -->|Yes| D
  J -->|No| K[Enqueue settlement job]
  K --> L[Respond 201 accepted]
  L --> Z
```

The client receives `accepted` before the transaction. Enqueue happens only after a new insert. A replay does not enqueue.

## 2. Settlement worker

```mermaid
flowchart TD
  A([Start: withdrawal job]) --> B[Load the row by id]
  B --> C{Status?}
  C -->|settled or failed| D[No-op]
  D --> Z([End of job])
  C -->|accepted or processing| E[Mark processing]
  E --> F[Call the rail]
  F --> G{Result?}
  G -->|Confirmed| H[status settled and store the reference]
  H --> Z
  G -->|Transient failure| I{Attempts left?}
  I -->|Yes| J[Requeue]
  J --> R([End: there will be a retry])
  I -->|No| K[status failed]
  K --> Z
  G -->|Definitive failure| K
```

Phase 2 left the stub. The rail that runs is the SPL transfer on devnet: it stores the signed transaction before the broadcast, resends those same bytes on retry, and reads the signature status with history. It builds a new transaction only after `last_valid_block_height` and an empty status. The memo `sfl:` plus the SHA-256 of the `Idempotency-Key` stays as a second check. The move to `processing` is a compare-and-set of the attempt; if another worker already took it, this job ends. If devnet does not load at startup, the stub can close `settled` and the README says so.

## 3. GET /withdrawals/{id}

```mermaid
flowchart TD
  A([Start: GET /withdrawals/id]) --> B[Look up by id]
  B --> C{Exists?}
  C -->|No| D[404 Not Found]
  C -->|Yes| E[200 and the resource with the current status]
  D --> Z([End])
  E --> Z
```

## 4. GET /health

```mermaid
flowchart TD
  A([Start: GET /health]) --> B[HTTP process is alive]
  B --> C[200 liveness]
  C --> Z([End])
```

`/health` does not query Postgres, Redis, or devnet.

## Notes

- Worker attempts have a cap: 3. A transient failure retries; a definitive failure, or an exhausted cap, closes as `failed`.
- Two deliveries of the same job: a terminal status, or a lost compare-and-set, cuts off the second settlement.
- If the `accepted` insert commits and the enqueue fails, a replay does not enqueue that row again.
- Postgres is the source of truth for the request. The chain is the settlement rail, not the record of the create.
