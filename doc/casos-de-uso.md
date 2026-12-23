# Casos de uso — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md). El código de las fases 0 a 4 sigue este contrato. Inglés: [use-cases.md](en/use-cases.md). Resultados: [resultados.md](resultados.md).

Lab de portafolio: retiro crypto en **Solana devnet**. No es exchange, ni custodio, ni mainnet.

Recurso v1: **`/withdrawals`**. Estados: `accepted → processing → settled | failed`.

Documentos relacionados: [flujograma](flujograma-propuesto.md) · [diagrama de flujo](diagrama-de-flujo.md) · [clases](diagrama-de-clases.md) · [plan](planificacion-desarrollo.md) · [resultados](resultados.md).

## Actores

```mermaid
flowchart LR
  Client[Cliente API]
  System[solana-funding-lab]
  PG[(Postgres)]
  Redis[(Redis)]
  Rail[Riel SPL devnet o stub]

  Client -->|UC1 a UC5| System
  System --> PG
  System --> Redis
  System --> Rail
```

```mermaid
flowchart TB
  C[Cliente]

  subgraph sistema [Sistema]
    UC1((UC1 Crear withdrawal))
    UC2((UC2 Consultar withdrawal))
    UC3((UC3 Replay misma key))
    UC4((UC4 Body distinto))
    UC5((UC5 Health))
    UC6((UC6 Liquidar))
    UC7((UC7 Reintento o fallo))
    UC8((UC8 Anti doble settle))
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

El cliente es un usuario o un sistema. UC6–UC8 los ejecuta el worker; el cliente solo observa el estado con UC2.

## Reglas de idempotencia

| Caso | Resultado | Caso de uso |
| --- | --- | --- |
| Misma key + mismo body | Mismo `id` y el recurso vigente. Sin segunda fila ni segunda tx | UC3 |
| Misma key + body distinto | `422` | UC4 |
| Sin key | `400` | UC1, alternativa |

“Mismo body” compara `amount`, `mint` y `destination`. `amount` se compara como entero, así que los ceros a la izquierda no abren otro pedido. El recurso vigente puede mostrar un estado más nuevo (`processing`, `settled`, `failed`) si el worker ya avanzó: el `id` no cambia y no se liquida de nuevo.

### Límite de la key

La `Idempotency-Key` la crea quien llama. Identifica un pedido. En la v1 ese pedido no tiene dueño: no hay usuario, cuenta ni autenticación, y la UNIQUE de la key es global.

| Situación | Qué hace la v1 |
| --- | --- |
| Dos clientes mandan la misma key y otro body | Gana la primera fila. El segundo recibe `422` |
| Dos clientes mandan la misma key y el mismo body | El segundo recibe el `id` del primero |
| El mismo cliente manda dos retiros iguales con dos keys | Son dos pedidos. El worker liquida los dos |

La key cubre el reintento del mismo pedido: timeout o doble click, misma key y mismo body. Dos keys son dos retiros, aunque `amount`, `mint` y `destination` coincidan. UC8 impide una segunda liquidación del mismo pedido, y el pedido es la key.

Cerrar el choque entre clientes y el doble retiro a propósito pide tres piezas que esta v1 no tiene: un cliente autenticado, la key única por ese cliente, y un saldo que se reserve antes de liquidar.

## Convenciones HTTP de este diseño

El spec fija las rutas, el header y los tres resultados de idempotencia. Estos códigos completan el contrato para la fase 1:

| Situación | Código |
| --- | --- |
| Primera creación válida | `201` |
| Replay de la misma key y el mismo body | `200` con el recurso vigente |
| Misma key y body distinto | `422` |
| Sin `Idempotency-Key`, key vacía, key de más de 255 caracteres, o body inválido | `400` |
| `GET` de un `id` inexistente | `404` |
| `GET /health` con el proceso vivo | `200` |

Body de creación:

| Campo | Significado |
| --- | --- |
| `amount` | Entero en unidades base del mint. En JSON, string, para no perder precisión |
| `mint` | Mint SPL de lab. El de este host está en el README. Otro mint lo rechaza el riel como fallo definitivo |
| `destination` | Pubkey de la wallet que recibe. El riel transfiere a su cuenta asociada y la crea si no existe |

---

## UC1 — Crear withdrawal

| Campo | Detalle |
| --- | --- |
| **Actor** | Cliente API |
| **Precondición** | Header `Idempotency-Key`. Body con `amount`, `mint` y `destination` válidos |
| **Trigger** | `POST /withdrawals` |
| **Flujo principal** | 1. Validar key y body. 2. Confirmar que la key no existe. 3. Persistir el withdrawal en `accepted`. 4. Encolar el job de liquidación. 5. Responder `201` con `id` y `accepted` |
| **Postcondición** | Una fila en Postgres y un job en Redis. La respuesta no espera la tx on-chain. Si el insert queda y el encolado falla, la fila sigue en `accepted` y un replay no vuelve a encolar |
| **Alternativas** | Sin key → `400`. Body inválido → `400`. Key ya usada → UC3 o UC4 |

---

## UC2 — Consultar withdrawal

| Campo | Detalle |
| --- | --- |
| **Actor** | Cliente API |
| **Precondición** | Conocer el `id` |
| **Trigger** | `GET /withdrawals/{id}` |
| **Flujo principal** | 1. Buscar por `id`. 2. Devolver el estado actual |
| **Postcondición** | Lectura sin efectos. No encola ni liquida |
| **Alternativas** | Id inexistente → `404` |

---

## UC3 — Replay idempotente

| Campo | Detalle |
| --- | --- |
| **Actor** | Cliente API (timeout, retry o doble submit) |
| **Precondición** | Ya existe un withdrawal con esa `Idempotency-Key` y el mismo body |
| **Trigger** | Otro `POST /withdrawals` con la misma key y el mismo body |
| **Flujo principal** | 1. Encontrar la fila (lookup, o carrera contra UNIQUE y relectura). 2. Comprobar que amount, mint y destination coinciden. 3. No insertar otra fila. 4. No encolar otro job. 5. Devolver el mismo `id` y el recurso vigente |
| **Postcondición** | Una sola fila y una sola liquidación esperada |
| **Criterio de test** | Misma key y mismo body, dos veces → mismo `id`, una fila |

---

## UC4 — Misma key, body distinto

| Campo | Detalle |
| --- | --- |
| **Actor** | Cliente API |
| **Precondición** | Ya existe un withdrawal con esa key |
| **Trigger** | `POST /withdrawals` con la misma key y otro `amount`, `mint` o `destination` |
| **Flujo principal** | 1. Encontrar la fila. 2. Detectar que el body no coincide. 3. Responder `422` |
| **Postcondición** | La fila original no se modifica. No hay job nuevo ni tx nueva |

---

## UC5 — Health

| Campo | Detalle |
| --- | --- |
| **Actor** | Cliente API o el proceso de deploy (systemd) |
| **Precondición** | El proceso HTTP está arriba |
| **Trigger** | `GET /health` |
| **Flujo principal** | Responder `200` de liveness |
| **Postcondición** | Sin lectura de dominio ni de cadena |
| **Nota** | Liveness del proceso. No afirma que devnet esté sana |

---

## UC6 — Liquidar withdrawal

| Campo | Detalle |
| --- | --- |
| **Actor** | Worker |
| **Precondición** | Job en cola. Fila en `accepted` (o `processing` si es un reintento que todavía puede liquidarse) |
| **Trigger** | Consumo del job |
| **Flujo principal** | 1. Cargar la fila. 2. Si ya está `settled` o `failed`, terminar sin liquidar (UC8). 3. Pasar a `processing`. 4. Invocar el riel. 5. Si el riel confirma → `settled` y guardar la referencia (`firma` en devnet, o referencia de stub) |
| **Postcondición** | `settled`. El cliente lo ve con UC2 |
| **Riel** | Transferencia SPL en **devnet**. El stub queda solo si el riel no carga al arrancar. `settlement_ref` es la firma, o `stub:{id}` |

---

## UC7 — Fallo transitorio o definitivo

| Campo | Detalle |
| --- | --- |
| **Actor** | Worker |
| **Precondición** | Liquidación en curso y el riel no confirma |
| **Trigger** | Error del riel |
| **Flujo transitorio** | 1. Clasificar el error como transitorio (timeout, RPC, blockhash). 2. Reencolar con intentos acotados. 3. Si queda cupo, reintentar. 4. Si se agota el cupo → `failed` |
| **Flujo definitivo** | Error de negocio o de datos (destino inválido, mint distinto del lab, rechazo permanente) → `failed` sin más reintentos |
| **Postcondición** | Estado terminal `settled` o `failed`. Un reintento no abre una segunda liquidación (UC8) |
| **Criterio de test** | Tope de 3 intentos. El fallo definitivo no reintenta. El transitorio reencola hasta el tercero y ahí pasa a `failed` |

---

## UC8 — Anti doble liquidación

| Campo | Detalle |
| --- | --- |
| **Actor** | Sistema (API + worker + riel) |
| **Precondición** | Un withdrawal ya aceptado, o un job entregado más de una vez |
| **Trigger** | Replay HTTP (UC3) o segundo consumo del mismo job |
| **Flujo principal** | 1. UNIQUE de `idempotency_key`: una fila. 2. El replay no encola. 3. El worker solo liquida si el estado lo permite; un estado terminal es no-op, y el paso a `processing` es un compare-and-set del intento. 4. En devnet, la transacción firmada, su firma y `last_valid_block_height` se guardan antes del broadcast. Un reintento reenvía esos bytes. El estado se lee con `searchTransactionHistory`. Se firma una transacción nueva solo cuando esa altura ya pasó y el estado sigue vacío. El memo `sfl:` más el SHA-256 de la key es la segunda comprobación si esa transferencia ya confirmó |
| **Postcondición** | Como máximo una tx de liquidación por withdrawal. El withdrawal es la fila de una key. Otra key es otro pedido y se liquida aparte (ver “Límite de la key”) |
| **Criterio de test** | Dos procesados del mismo pedido → una sola liquidación |

El mecanismo cerrado es la transacción firmada, guardada antes del broadcast. El memo es la segunda comprobación. El caso de uso exige una sola liquidación por key.

---

## Fuera de estos casos de uso

- Mainnet y fondos reales de terceros
- KYC, compliance productizado, travel rule
- UI, OAuth, multi-rail, Kafka, multi-tenant, custody MPC
- Cliente autenticado, key única por cliente, y saldo reservado antes de liquidar (ver “Límite de la key”)
- Docker como requisito para correr en el server
