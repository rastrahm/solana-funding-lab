# Diagrama de flujo — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md). Vista de extremo a extremo, secuencia y estados. Inglés: [flow-diagram.md](en/flow-diagram.md).

Las ramas de decisión están en el [flujograma](flujograma-propuesto.md).

## Componentes

```mermaid
flowchart LR
  Client[Cliente]
  API[API Axum]
  PG[(Postgres)]
  Redis[(Redis)]
  Worker[Worker]
  Rail[Riel: stub o SPL devnet]

  Client -->|POST /withdrawals con Idempotency-Key| API
  Client -->|GET /withdrawals/id| API
  Client -->|GET /health| API
  API -->|insert accepted o lookup por key| PG
  API -->|encolar solo si la fila es nueva| Redis
  Redis -->|consumir job| Worker
  Worker -->|leer y actualizar estado| PG
  Worker -->|liquidar| Rail
```

Un binario puede hospedar la API y el worker. Postgres y Redis corren nativos en el server: Docker no es requisito de la v1.

## Secuencia feliz

```mermaid
sequenceDiagram
  participant C as Cliente
  participant API as API Axum
  participant DB as Postgres
  participant Q as Redis
  participant W as Worker
  participant R as Riel

  C->>API: POST /withdrawals + Idempotency-Key
  API->>DB: buscar por idempotency_key
  alt key nueva
    API->>DB: insertar status accepted
    API->>Q: encolar liquidacion
    API-->>C: 201 accepted
    Q->>W: job
    W->>DB: status processing
    W->>R: liquidar SPL devnet o stub
    R-->>W: firma o referencia de stub
    W->>DB: status settled
  else misma key y mismo body
    API-->>C: 200 y el mismo id
  else misma key y body distinto
    API-->>C: 422
  end
  C->>API: GET /withdrawals/id
  API->>DB: leer por id
  API-->>C: estado vigente
```

El `201` vuelve en cuanto la fila y el job existen. `settled` aparece en un `GET` posterior.

## Estados

```mermaid
stateDiagram-v2
  [*] --> accepted: POST persistido
  accepted --> processing: el worker toma el job
  processing --> settled: el riel confirma
  processing --> failed: fallo definitivo o intentos agotados
  processing --> processing: reintento transitorio
  settled --> [*]
  failed --> [*]
```

No hay transición desde `settled` ni desde `failed`. Un `POST` repetido no crea otro estado: devuelve la fila que ya está.

## Qué demuestra el flujo

El criterio del lab es un withdrawal que se ve `accepted` y después `settled`.

- Con red: `settled` incluye la firma de la transferencia SPL en **devnet**.
- Si el riel de devnet no carga al arrancar, el worker usa el stub y `settled` lleva `stub:{id}`. El README lo dice. Un fallo de RPC con el riel ya cargado reintenta o cierra en `failed`; no cambia a stub a mitad del pedido.

El flujo no promete mainnet, custodia de terceros ni una segunda liquidación “de corrección”.
