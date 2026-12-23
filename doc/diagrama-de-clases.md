# Diagrama de clases — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md). Modelo que implementa el código (Axum, sqlx, cola Redis, riel Solana). Inglés: [class-diagram.md](en/class-diagram.md).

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
| `WithdrawalService` | `src/api` | Idempotencia: lookup, insert, `422`, encolar solo si la fila es nueva |
| `WithdrawalRepository` | `src/db` | sqlx. UNIQUE en `idempotency_key`. Postgres es la fuente de verdad off-chain |
| `WithdrawalQueue` | `src/queue` | Publicar un job por withdrawal nuevo |
| `WithdrawalWorker` | `src/queue` | Consumir, transicionar estados, pedir liquidación, reintentar con tope |
| `SettlementRail` | `src/rail` | Puerto. El worker no conoce RPC ni detalles del stub |
| `StubRail` | `src/rail` | Reserva si el riel de devnet no carga al arrancar |
| `SolanaDevnetRail` | `src/rail` | Fase 3. Arma y envía la transferencia SPL en devnet |

`programs/` (programa Anchor) es opcional. La v1 puede liquidar con transferencia SPL sin programa propio. Si más adelante hay programa, lo llama `SolanaDevnetRail`; no aparece como otro caso de uso.

## Reglas de diseño

- Encolar **después** de persistir `accepted`.
- Una key, una fila. El replay no crea job.
- El worker liquida como máximo una vez: estado terminal es no-op, y el cambio a `processing` es un compare-and-set.
- `SolanaDevnetRail` solo habla con **devnet**. La transacción firmada, guardada antes del envío, es lo que impide una segunda transferencia. El memo `sfl:` más el SHA-256 de la key es la segunda comprobación.
- La cola es una lista propia de Redis. El puerto `WithdrawalQueue` no depende de esa elección.
- Sin `unwrap` de librerías de cadena dentro del handler HTTP.

## Correspondencia con el código

El diagrama nombra los roles. El código los parte así:

- El `amount` del body es un string. Después de validar, el dominio guarda un `u64`.
- La respuesta HTTP no incluye `idempotency_key`, `attempt_count`, `created_at` ni `updated_at`. Esos campos viven en Postgres; `attempt_count` lo usa el compare-and-set.
- `SettlementOutcome` es un enum: confirmado con `settlement_ref`, transitorio con motivo, o definitivo con motivo.
- El compare-and-set del worker es `claim_attempt`, no un cambio genérico de estado. El job de la cola es `{uuid}:{intento}`.
- Al arrancar, un enum elige `StubRail` o `SolanaDevnetRail`. El worker sigue siendo genérico sobre el puerto.

## Qué no modela este diagrama

UI, OAuth, multi-rail, Kafka, multi-tenant, custodia MPC, mainnet.
