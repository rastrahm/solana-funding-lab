# Use cases — solana-funding-lab

Source: [`parametros-proyecto.md`](../../parametros-proyecto.md). The code of phases 0 through 4 follows this contract. Spanish: [casos-de-uso.md](../casos-de-uso.md). Results: [results.md](results.md).

Portfolio lab: a crypto withdrawal on **Solana devnet**. It is not an exchange, not a custodian, and not mainnet.

v1 resource: **`/withdrawals`**. States: `accepted → processing → settled | failed`.

Related documents: [flowchart](flowchart.md) · [flow diagram](flow-diagram.md) · [classes](class-diagram.md) · [plan](development-plan.md) · [results](results.md).

## Actors

```mermaid
flowchart LR
  Client[API client]
  System[solana-funding-lab]
  PG[(Postgres)]
  Redis[(Redis)]
  Rail[Devnet SPL rail or stub]

  Client -->|UC1 to UC5| System
  System --> PG
  System --> Redis
  System --> Rail
```

```mermaid
flowchart TB
  C[Client]

  subgraph sistema [System]
    UC1((UC1 Create withdrawal))
    UC2((UC2 Read withdrawal))
    UC3((UC3 Replay same key))
    UC4((UC4 Different body))
    UC5((UC5 Health))
    UC6((UC6 Settle))
    UC7((UC7 Retry or fail))
    UC8((UC8 No double settle))
  end

  C --> UC1
  C --> UC2
  C --> UC3
  C --> UC4
  C --> UC5
  UC1 -.-> UC6
  UC6 -.-> UC7
  UC6 -.-> UC8
  UC3 -.-> UC8
```

The client is a user or a system. The worker runs UC6–UC8. The client only observes the status through UC2.

## Idempotency rules

| Case | Result | Use case |
| --- | --- | --- |
| Same key + same body | Same `id` and the current resource. No second row and no second transaction | UC3 |
| Same key + different body | `422` | UC4 |
| No key | `400` | UC1, alternative |

“Same body” compares `amount`, `mint`, and `destination`. `amount` is compared as an integer, so leading zeros do not open another request. The current resource may show a later status (`processing`, `settled`, `failed`) once the worker has moved on: the `id` does not change and it is not settled again.

### Limit of the key

The caller creates the `Idempotency-Key`. It identifies one request. In v1 that request has no owner: there is no user, account, or authentication, and the key’s UNIQUE constraint is global.

| Situation | What v1 does |
| --- | --- |
| Two clients send the same key and a different body | The first row wins. The second receives `422` |
| Two clients send the same key and the same body | The second receives the first client’s `id` |
| The same client sends two equal withdrawals with two keys | They are two requests. The worker settles both |

The key covers a retry of the same request: a timeout or a double click, same key and same body. Two keys are two withdrawals, even when `amount`, `mint`, and `destination` match. UC8 stops a second settlement of the same request, and the request is the key.

Closing the clash between clients and a deliberate double withdrawal needs three pieces this v1 does not have: an authenticated client, a key unique to that client, and a balance reserved before settlement.

## HTTP conventions of this design

The spec fixes the routes, the header, and the three idempotency results. These codes complete the contract from phase 1:

| Situation | Code |
| --- | --- |
| First valid create | `201` |
| Replay of the same key and the same body | `200` with the current resource |
| Same key and a different body | `422` |
| Missing `Idempotency-Key`, empty key, key longer than 255 characters, or invalid body | `400` |
| `GET` of an unknown `id` | `404` |
| `GET /health` while the process is up | `200` |

Create body:

| Field | Meaning |
| --- | --- |
| `amount` | Integer in base units of the mint. A JSON string, so precision is not lost |
| `mint` | Lab SPL mint. This host’s mint is in the README. A different mint is a definitive failure from the rail |
| `destination` | Pubkey of the wallet that receives the tokens. The rail transfers to its associated token account and creates that account when it is missing |

---

## UC1 — Create a withdrawal

| Field | Detail |
| --- | --- |
| **Actor** | API client |
| **Precondition** | `Idempotency-Key` header. Body with a valid `amount`, `mint`, and `destination` |
| **Trigger** | `POST /withdrawals` |
| **Main flow** | 1. Validate the key and the body. 2. Confirm the key does not exist. 3. Persist the withdrawal as `accepted`. 4. Enqueue the settlement job. 5. Respond `201` with the `id` and `accepted` |
| **Postcondition** | One Postgres row and one Redis job. The response does not wait for the on-chain transaction. If the insert commits and the enqueue fails, the row stays `accepted` and a replay does not enqueue it again |
| **Alternatives** | No key → `400`. Invalid body → `400`. Key already used → UC3 or UC4 |

---

## UC2 — Read a withdrawal

| Field | Detail |
| --- | --- |
| **Actor** | API client |
| **Precondition** | The `id` is known |
| **Trigger** | `GET /withdrawals/{id}` |
| **Main flow** | 1. Look up the `id`. 2. Return the current status |
| **Postcondition** | A read with no effects. It does not enqueue or settle |
| **Alternatives** | Unknown id → `404` |

---

## UC3 — Idempotent replay

| Field | Detail |
| --- | --- |
| **Actor** | API client (timeout, retry, or double submit) |
| **Precondition** | A withdrawal already exists for that `Idempotency-Key` and the same body |
| **Trigger** | Another `POST /withdrawals` with the same key and the same body |
| **Main flow** | 1. Find the row (lookup, or a race against UNIQUE followed by a reread). 2. Check that amount, mint, and destination match. 3. Do not insert another row. 4. Do not enqueue another job. 5. Return the same `id` and the current resource |
| **Postcondition** | One row and one expected settlement |
| **Test criterion** | Same key and same body, twice → same `id`, one row |

---

## UC4 — Same key, different body

| Field | Detail |
| --- | --- |
| **Actor** | API client |
| **Precondition** | A withdrawal already exists for that key |
| **Trigger** | `POST /withdrawals` with the same key and a different `amount`, `mint`, or `destination` |
| **Main flow** | 1. Find the row. 2. Detect that the body does not match. 3. Respond `422` |
| **Postcondition** | The original row is unchanged. There is no new job and no new transaction |

---

## UC5 — Health

| Field | Detail |
| --- | --- |
| **Actor** | API client or the deploy process (systemd) |
| **Precondition** | The HTTP process is up |
| **Trigger** | `GET /health` |
| **Main flow** | Respond `200` for liveness |
| **Postcondition** | No domain read and no chain read |
| **Note** | Process liveness. It does not claim that devnet is healthy |

---

## UC6 — Settle a withdrawal

| Field | Detail |
| --- | --- |
| **Actor** | Worker |
| **Precondition** | A job is on the queue. The row is `accepted` (or `processing` when a retry can still settle) |
| **Trigger** | The job is consumed |
| **Main flow** | 1. Load the row. 2. If it is already `settled` or `failed`, stop without settling (UC8). 3. Move to `processing`. 4. Call the rail. 5. If the rail confirms → `settled` and store the reference (a devnet signature, or a stub reference) |
| **Postcondition** | `settled`. The client sees it through UC2 |
| **Rail** | SPL transfer on **devnet**. The stub remains only when the rail does not load at startup. `settlement_ref` is the signature, or `stub:{id}` |

---

## UC7 — Transient or definitive failure

| Field | Detail |
| --- | --- |
| **Actor** | Worker |
| **Precondition** | Settlement is in progress and the rail does not confirm |
| **Trigger** | An error from the rail |
| **Transient flow** | 1. Classify the error as transient (timeout, RPC, blockhash). 2. Requeue within a bounded number of attempts. 3. Retry while attempts remain. 4. When the cap is exhausted → `failed` |
| **Definitive flow** | A business or data error (invalid destination, mint other than the lab mint, permanent rejection) → `failed` with no further retries |
| **Postcondition** | Terminal status `settled` or `failed`. A retry does not open a second settlement (UC8) |
| **Test criterion** | Cap of 3 attempts. A definitive failure does not retry. A transient failure requeues until the third attempt and then becomes `failed` |

---

## UC8 — No double settlement

| Field | Detail |
| --- | --- |
| **Actor** | System (API + worker + rail) |
| **Precondition** | A withdrawal already accepted, or a job delivered more than once |
| **Trigger** | HTTP replay (UC3) or a second consume of the same job |
| **Main flow** | 1. UNIQUE on `idempotency_key`: one row. 2. The replay does not enqueue. 3. The worker settles only when the status allows it; a terminal status is a no-op, and the move to `processing` is a compare-and-set of the attempt. 4. On devnet, the signed transaction, its signature, and `last_valid_block_height` are stored before the broadcast. A retry resends those bytes. Status is read with `searchTransactionHistory`. A new transaction is signed only after that height has passed and the status is still empty. The memo `sfl:` plus the SHA-256 of the key is the second check if that transfer already confirmed |
| **Postcondition** | At most one settlement transaction per withdrawal. The withdrawal is the row of one key. Another key is another request and is settled separately (see “Limit of the key”) |
| **Test criterion** | Two processes of the same request → one settlement |

The closed mechanism is the signed transaction stored before the broadcast. The memo is the second check. The use case requires one settlement per key.

---

## Outside these use cases

- Mainnet and third-party real funds
- KYC, productized compliance, travel rule
- UI, OAuth, multi-rail, Kafka, multi-tenant, MPC custody
- An authenticated client, a key unique per client, and a balance reserved before settlement (see “Limit of the key”)
- Docker as a requirement to run on the server
