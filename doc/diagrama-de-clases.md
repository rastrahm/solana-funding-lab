# Diagrama de clases — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md). Modelo objetivo en Rust (Axum, sqlx, cola Redis, riel Solana). No es el código.

## Modelo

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

`settlement_ref` y `last_error` vacíos hasta que el worker cierra el pedido. En devnet, `settlement_ref` es la firma. En stub, es una referencia marcada como stub.

## Dónde vive cada pieza

| Pieza | Módulo previsto | Rol |
| --- | --- | --- |
| `ApiRouter` | `src/api` | HTTP: header, body, códigos. Sin SQL ni RPC |
| `Withdrawal`, `WithdrawalStatus`, `CreateWithdrawal` | `src/domain` | Pedido y estados |
| `WithdrawalService` | `src/domain` o `src/api` | Idempotencia: lookup, insert, `422`, encolar solo si la fila es nueva |
| `WithdrawalRepository` | `src/db` | sqlx. UNIQUE en `idempotency_key`. Postgres es la fuente de verdad off-chain |
| `WithdrawalQueue` | `src/queue` | Publicar un job por withdrawal nuevo |
| `WithdrawalWorker` | `src/queue` | Consumir, transicionar estados, pedir liquidación, reintentar con tope |
| `SettlementRail` | `src/rail` | Puerto. El worker no conoce RPC ni detalles del stub |
| `StubRail` | `src/rail` | Fase 2, y reserva documentada si devnet no está usable |
| `SolanaDevnetRail` | `src/rail` | Fase 3. Arma y envía la transferencia SPL en devnet |

`programs/` (programa Anchor) es opcional. La v1 puede liquidar con transferencia SPL sin programa propio. Si más adelante hay programa, lo llama `SolanaDevnetRail`; no aparece como otro caso de uso.

## Reglas de diseño

- Encolar **después** de persistir `accepted`.
- Una key, una fila. El replay no crea job.
- El worker liquida como máximo una vez: estado terminal es no-op, y el cambio a `processing` es un compare-and-set.
- `SolanaDevnetRail` solo habla con **devnet**. La idempotencia on-chain (PDA o memo con la key hasheada) se cierra al autorizar la fase 3.
- La cola concreta (estructura propia o un crate tipo Apalis) se cierra al autorizar la fase 2. El puerto `WithdrawalQueue` no cambia por esa elección.
- Sin `unwrap` de librerías de cadena dentro del handler HTTP.

## Qué no modela este diagrama

UI, OAuth, multi-rail, Kafka, multi-tenant, custodia MPC, mainnet.
