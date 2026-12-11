# Flow diagram — solana-funding-lab

Source: [`parametros-proyecto.md`](../../parametros-proyecto.md). End-to-end view, sequence, and states. Spanish: [diagrama-de-flujo.md](../diagrama-de-flujo.md).

The decision branches are in the [flowchart](flowchart.md).

## Components

```mermaid
flowchart LR
  Client[Client]
  API[Axum API]
  PG[(Postgres)]
  Redis[(Redis)]
  Worker[Worker]
  Rail[Rail: stub or devnet SPL]

  Client -->|POST /withdrawals with Idempotency-Key| API
  Client -->|GET /withdrawals/id| API
  Client -->|GET /health| API
  API -->|insert accepted or lookup by key| PG
  API -->|enqueue only when the row is new| Redis
  Redis -->|consume job| Worker
  Worker -->|read and update status| PG
  Worker -->|settle| Rail
```

One binary can host the API and the worker. Postgres and Redis run natively on the server: Docker is not a v1 requirement.

## Happy-path sequence

```mermaid
sequenceDiagram
  participant C as Client
  participant API as Axum API
  participant DB as Postgres
  participant Q as Redis
  participant W as Worker
  participant R as Rail

  C->>API: POST /withdrawals + Idempotency-Key
  API->>DB: look up by idempotency_key
  alt new key
    API->>DB: insert status accepted
    API->>Q: enqueue settlement
    API-->>C: 201 accepted
    Q->>W: job
    W->>DB: status processing
    W->>R: settle SPL devnet or stub
    R-->>W: signature or stub reference
    W->>DB: status settled
  else same key and same body
    API-->>C: 200 and the same id
  else same key and different body
    API-->>C: 422
  end
  C->>API: GET /withdrawals/id
  API->>DB: read by id
  API-->>C: current status
```

The `201` returns as soon as the row and the job exist. `settled` shows up on a later `GET`.

## States

```mermaid
stateDiagram-v2
  [*] --> accepted: POST persisted
  accepted --> processing: the worker takes the job
  processing --> settled: the rail confirms
  processing --> failed: definitive failure or attempts exhausted
  processing --> processing: transient retry
  settled --> [*]
  failed --> [*]
```

There is no transition out of `settled` or `failed`. A repeated `POST` does not create another state: it returns the row that already exists.

## What the flow demonstrates

The lab criterion is a withdrawal that is seen as `accepted` and later as `settled`.

- With the network: `settled` includes the signature of the SPL transfer on **devnet**.
- If the devnet rail does not load at startup, the worker uses the stub and `settled` carries `stub:{id}`. The README says so. An RPC failure with the rail already loaded retries or closes as `failed`; it does not switch to the stub in the middle of the request.

The flow does not promise mainnet, third-party custody, or a second “correction” settlement.
