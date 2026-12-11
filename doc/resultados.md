# Resultados — solana-funding-lab

Verificación de `doc/` contra el código de la rama `documentacion`, y el cierre medido del lab. Inglés: [results.md](en/results.md).

## Verificación

Los cinco documentos describen el sistema que está corriendo: recurso `/withdrawals`, estados `accepted → processing → settled | failed`, idempotencia, worker, riel de devnet y deploy sin Docker.

Estas frases seguían escritas como diseño abierto. Se corrigieron en el español antes de traducir:

| Documento | Decía | El código hace |
| --- | --- | --- |
| [planificacion-desarrollo.md](planificacion-desarrollo.md) | Ninguna fase de código estaba autorizada | Las fases 0 a 4 están implementadas. Los defaults de la tabla (cola Redis propia, 3 intentos, memo, solo SPL, mint de lab) son los que quedaron |
| [casos-de-uso.md](casos-de-uso.md) | El tope de intentos y la marca on-chain se elegían en las fases 2 y 3 | 3 intentos. Memo `sfl:` más el SHA-256 de la `Idempotency-Key`. El fallo definitivo no reintenta |
| [casos-de-uso.md](casos-de-uso.md) | `destination` era “cuenta destino” | Es la pubkey de la wallet. El riel transfiere a su cuenta asociada y la crea si no existe |
| [casos-de-uso.md](casos-de-uso.md) | El mint podía ser el de lab o USDC de devnet | El riel solo liquida el mint configurado. Otro mint es fallo definitivo |
| [flujograma-propuesto.md](flujograma-propuesto.md) y [diagrama-de-flujo.md](diagrama-de-flujo.md) | Si “la red cae”, el demo cierra `settled` con el stub | El stub se elige al arrancar, si faltan `SOLANA_KEYPAIR_PATH` o `SOLANA_MINT`, o si el mint no carga. Con el riel de devnet ya activo, un fallo de RPC reintenta o cierra en `failed` |
| [diagrama-de-clases.md](diagrama-de-clases.md) | El diagrama era un modelo objetivo, no el código | Los roles coinciden. La sección “Correspondencia con el código” anota las diferencias de forma: `amount` string en el body, `SettlementOutcome` como enum, job `{uuid}:{intento}`, `claim_attempt` |

También quedó anotado un hueco que el flujograma no decía: si el insert de `accepted` queda y el encolado falla, la fila sigue en `accepted` y un replay no vuelve a encolar.

Lo que ya coincidía, y no hizo falta cambiar de sentido:

- `201` en el alta, `200` en el replay, `422` si la misma key llega con otro body, `400` sin key o con body inválido, `404` en un `GET` desconocido.
- “Mismo body” es `amount`, `mint` y `destination`. El monto se compara como entero.
- La key es global. Dos keys son dos retiros.
- El replay no inserta ni encola. El estado terminal no se liquida otra vez. El paso a `processing` es un compare-and-set.
- `GET /health` es liveness del proceso. No lee Postgres, Redis ni devnet.
- Postgres es la fuente de verdad del pedido. La respuesta HTTP no espera la transacción.
- La ruta implementada es `GET /withdrawals/{id}`.

## Límites que siguen vigentes

- No hay usuario. La UNIQUE de la key es de todo el proceso.
- Un pedido cuya fila quedó `accepted` y nunca entró a la cola no se reencola con un replay.
- Si el proceso muere después de tomar el job y antes de cerrar el estado, la fila puede quedar en `processing`. No hay un barrido que la retome.
- La búsqueda del memo mira las firmas recientes de la tesorería. Alcanza para este lab.
- La respuesta HTTP no devuelve la `Idempotency-Key`.

## Cierre del lab

| Fase | Commit | Qué quedó |
| --- | --- | --- |
| 0 | `a76a829` | Proceso Axum, `GET /health`, tabla `withdrawals` |
| 1 | `6df032a` | `POST /withdrawals` y `GET /withdrawals/{id}` con idempotencia |
| 2 | `588cd55` | Worker, cola Redis propia, stub, tope de 3 intentos |
| 3 | `8cb3891` | Transferencia SPL en devnet y memo para no liquidar dos veces |
| 4 | `7530847` | Binario de release, systemd de usuario, README con curl |

En este host el servicio `solana-funding-lab.service` está activo en `http://127.0.0.1:18080`. Postgres y Redis son nativos. El riel que cargó es devnet.

| Pieza | Valor |
| --- | --- |
| RPC | `https://api.devnet.solana.com` |
| Mint | `7qWEuT8tzSp1CFRCPL3WYHkg6ZdiAkSNWvvxjFMGiVFb`, 6 decimales |
| Unidad | systemd de usuario, `WantedBy=default.target` |

Checklist medido contra esa URL, con la key `5b0afcfc-e8b8-4793-8aa2-de14436d7919`:

| Paso | Resultado |
| --- | --- |
| `GET /health` | `200` `{"status":"ok"}` |
| `POST` de `1000000` unidades al destino `EdKTKkUbsUC1ZGqKdk4uddaNf278etKtKYtBGnXC2zxZ` | `201`, id `09437bc2-dfd6-4e53-bf3e-1b7a400fd171`, estado `accepted` |
| Mismo `POST` | `200` y el mismo id |
| Misma key y monto `2000000` | `422` `idempotency key already used with a different body` |
| `GET` de ese id | `processing` y después `settled` |

`settlement_ref`: `5Hkvg7tgZuxjEBDCdieDNpVepjbsQydFfPS13VAtRM6hPucPxqr8GrxMhYJFUYunT9avoBwTPkBpUxGjTTRPkKr`.

Una liquidación anterior, con la key `phase3-smoke-1`, dejó la firma `RmpPArCqFaW7bYtCXqyUcCtMKTHYyu99GEjUSouVHn81fSvpQF3kK8RzG1Lx3ZBjTkv8gZP9bJ6GVhoxdaJMgAx` y el memo `sfl:12bbce85aaf25cb764fbd7d555d63536dec6ec9c4cd0bc338e4166c5cbffc67e`.

Los tests del repo, corridos al escribir este documento: 16 pasaron, 0 fallaron. El plan pedía tres casos críticos (camino feliz, idempotencia, no doble settle), no una suite por fase. El repo tiene 16 porque cada fase sumó los suyos, y cubren esos tres más el tope de reintentos.
