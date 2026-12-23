# Flujograma propuesto — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md). Decisiones de `POST`, del worker y de `GET`. Inglés: [flowchart.md](en/flowchart.md).

La vista de extremo a extremo y la secuencia están en [diagrama de flujo](diagrama-de-flujo.md). Los casos de uso están en [casos de uso](casos-de-uso.md).

## 1. POST /withdrawals

```mermaid
flowchart TD
  A([Inicio: POST /withdrawals]) --> B{Hay Idempotency-Key?}
  B -->|No| B1[400 Bad Request]
  B1 --> Z([Fin])
  B -->|Si| C{Body valido?}
  C -->|No| B1
  C -->|Si| D[Buscar withdrawal por key]
  D --> E{Existe?}
  E -->|Si| F{Mismo amount, mint y destination?}
  F -->|No| G[422 Unprocessable Entity]
  G --> Z
  F -->|Si| H[Devolver el mismo id y el recurso vigente]
  H --> Z
  E -->|No| I[Insertar status accepted]
  I --> J{Conflicto UNIQUE por carrera?}
  J -->|Si| D
  J -->|No| K[Encolar job de liquidacion]
  K --> L[Responder 201 accepted]
  L --> Z
```

El cliente recibe `accepted` antes de la transacción. Encolar ocurre solo después del insert nuevo. Un replay no encola.

## 2. Worker de liquidación

```mermaid
flowchart TD
  A([Inicio: job de withdrawal]) --> B[Cargar fila por id]
  B --> C{Estado?}
  C -->|settled o failed| D[No-op]
  D --> Z([Fin del job])
  C -->|accepted o processing| E[Marcar processing]
  E --> F[Invocar riel]
  F --> G{Resultado?}
  G -->|Confirmado| H[status settled y guardar referencia]
  H --> Z
  G -->|Fallo transitorio| I{Quedan intentos?}
  I -->|Si| J[Reencolar]
  J --> R([Fin: habra reintento])
  I -->|No| K[status failed]
  K --> Z
  G -->|Fallo definitivo| K
```

Fase 2 dejó el stub. El riel que corre es la transferencia SPL en devnet: guarda la transacción firmada antes del broadcast, reenvía esos mismos bytes en el reintento y lee el estado de la firma con historial. Arma una transacción nueva solo después de `last_valid_block_height` y con el estado vacío. El memo `sfl:` más el SHA-256 de la `Idempotency-Key` queda como segunda comprobación. El paso a `processing` es un compare-and-set del intento; si otro worker ya lo tomó, este job termina. Si devnet no carga al arrancar, el stub puede cerrar `settled` y el README lo dice.

## 3. GET /withdrawals/{id}

```mermaid
flowchart TD
  A([Inicio: GET /withdrawals/id]) --> B[Buscar por id]
  B --> C{Existe?}
  C -->|No| D[404 Not Found]
  C -->|Si| E[200 y recurso con el estado actual]
  D --> Z([Fin])
  E --> Z
```

## 4. GET /health

```mermaid
flowchart TD
  A([Inicio: GET /health]) --> B[Proceso HTTP vivo]
  B --> C[200 liveness]
  C --> Z([Fin])
```

`/health` no consulta Postgres, Redis ni devnet.

## Notas

- Los intentos del worker tienen tope: 3. Transitorio reintenta; definitivo, o tope agotado, cierra en `failed`.
- Dos entregas del mismo job: el estado terminal, o un compare-and-set perdido, corta la segunda liquidación.
- Si el insert de `accepted` queda y el encolado falla, un replay no vuelve a encolar esa fila.
- Postgres es la fuente de verdad del pedido. La cadena es el riel de liquidación, no el registro del alta.
