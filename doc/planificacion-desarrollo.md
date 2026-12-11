# Planificación de desarrollo — solana-funding-lab

Fuente: [`parametros-proyecto.md`](../parametros-proyecto.md) y el resto de `doc/`. Inglés: [development-plan.md](en/development-plan.md). Resultados: [resultados.md](resultados.md).

Lab de portafolio: API Rust que acepta un withdrawal, lo encola y lo liquida en **Solana devnet**. No es exchange ni custodio de producción.

**Estado:** las fases 0 a 4 están implementadas. Esta página es el plan con el que se construyeron. El cierre medido está en [resultados.md](resultados.md).

**Cada fase esperó un verbo claro en un mensaje nuevo** (por ejemplo `hacé la fase 0`). Terminar una fase no autorizaba la siguiente.

## Principios

| Regla | Aplicación |
| --- | --- |
| Autorización | Una fase por mensaje. Sin adelantar la siguiente ni “completar de paso” |
| Alcance | UC1–UC8. Sin UI, OAuth, Kafka, multi-rail, multi-tenant, mainnet, KYC |
| Tests | Tres críticos en total: camino feliz, idempotencia, no doble settle. No un plan de siete fases de TDD |
| Idioma | Código y commits en inglés. Docs en español, con copia en `doc/en/` |
| Deploy | Binario + systemd. Postgres y Redis nativos. Docker no es requisito |
| Honestidad | README y demo dicen **devnet / lab** |

## Documentos de diseño

| Documento | Aporta |
| --- | --- |
| [casos-de-uso.md](casos-de-uso.md) | UC1–UC8, códigos HTTP, criterios de test |
| [flujograma-propuesto.md](flujograma-propuesto.md) | Ramas de `POST`, worker y `GET` |
| [diagrama-de-flujo.md](diagrama-de-flujo.md) | Recorrido cliente → API → cola → riel, y estados |
| [diagrama-de-clases.md](diagrama-de-clases.md) | Módulos, puerto del riel, UNIQUE y compare-and-set |
| [resultados.md](resultados.md) | Verificación de estos documentos y el cierre del lab |

## Decisiones que se cierran al autorizar la fase

No bloquean esta documentación. Hay que nombrarlas en el mensaje de esa fase, o aceptar el default:

| Fase | Decisión | Default si el mensaje no elige otra |
| --- | --- | --- |
| 2 | Cola propia o crate tipo Apalis | Cola simple propia sobre Redis |
| 2 | Tope de reintentos | 3 intentos; el definitivo no reintenta |
| 3 | PDA o memo con `Idempotency-Key` hasheada | Memo con la key hasheada en la tx SPL |
| 3 | Programa Anchor propio, o solo transferencia SPL | Solo transferencia SPL, sin `programs/` |
| 3 | Mint propio o USDC de devnet | Mint de lab creado en devnet, documentado en el README |

Las fases 0 a 4 se implementaron con estos defaults. Nadie eligió la otra opción en el mensaje de la fase.

## Fase 0 — Esqueleto

**Objetivo:** proceso Axum que responde health y un schema Postgres de withdrawals. Sin `POST` de dominio y sin cadena.

| Campo | Detalle |
| --- | --- |
| **Entrega** | Binario, `GET /health`, migración sqlx de `withdrawals`, layout `api` / `domain` / `db` / `queue` / `rail` vacío o mínimo |
| **Casos de uso** | UC5 |
| **Criterio de done** | El proceso arranca y `/health` responde `200`. La migración aplica en Postgres local |
| **No incluye** | Idempotencia HTTP, worker, Redis obligatorio en runtime, Solana |
| **Autorización** | `hacé la fase 0` |

## Fase 1 — API e idempotencia, sin on-chain

**Objetivo:** `POST /withdrawals` y `GET /withdrawals/:id` según el flujograma. La fila queda en `accepted`. No hay worker.

| Campo | Detalle |
| --- | --- |
| **Entrega** | Handler, servicio, repositorio. UNIQUE de `idempotency_key`. Carrera: conflicto y relectura |
| **Casos de uso** | UC1, UC2, UC3, UC4 |
| **Tests** | Misma key y mismo body → mismo `id` y una fila. Misma key y otro body → `422`. Sin key → `400`. Id inexistente → `404` |
| **Criterio de done** | Esos tests pasan. Ningún test habla con devnet |
| **No incluye** | Cola real, estados `processing` / `settled` / `failed`, riel |
| **Autorización** | `hacé la fase 1` |

## Fase 2 — Worker, estados y riel stub

**Objetivo:** después de `accepted`, un worker lleva el pedido a `settled` o `failed` sin RPC de Solana.

| Campo | Detalle |
| --- | --- |
| **Entrega** | `WithdrawalQueue`, `WithdrawalWorker`, `StubRail`, transiciones del diagrama de estados, reintentos acotados |
| **Casos de uso** | UC6, UC7 y UC8 del lado off-chain |
| **Tests** | Camino feliz: `accepted` → `settled` vía stub. Job repetido o estado terminal → una sola liquidación. Fallo definitivo → `failed` |
| **Criterio de done** | Un `POST` seguido del worker se puede leer `settled` en `GET`, con referencia de stub |
| **No incluye** | Firma de devnet, programa Anchor, deploy al server |
| **Autorización** | `hacé la fase 2` |

## Fase 3 — Adapter Solana devnet y anti doble settle on-chain

**Objetivo:** el worker liquida con SPL en devnet y no puede enviar dos liquidaciones del mismo withdrawal.

| Campo | Detalle |
| --- | --- |
| **Entrega** | `SolanaDevnetRail`. Marca on-chain (default: memo hasheado). `settlement_ref` = firma cuando la red confirma |
| **Casos de uso** | UC6 y UC8 con riel real |
| **Tests** | El de no doble settle sigue verde con el adapter (segunda ejecución no manda otra tx). El camino feliz de devnet puede ser smoke manual si el entorno no tiene RPC en CI |
| **Criterio de done** | Un withdrawal de lab llega a `settled` con firma de devnet, o el stub queda documentado como reserva si la red no está |
| **No incluye** | Mainnet, fondos de terceros, Docker, UI |
| **Autorización** | `hacé la fase 3` |

## Fase 4 — Server y demo

**Objetivo:** el servicio queda en el server y el README muestra el recorrido con curl.

| Campo | Detalle |
| --- | --- |
| **Entrega** | Binario + systemd (o el patrón que ya use el server). Postgres y Redis nativos. README en español: qué es, qué no es, curls de alta, replay, `422` y `GET` hasta `settled` |
| **Casos de uso** | Demostración de UC1–UC8, sin casos nuevos |
| **Criterio de done** | Checklist curl contra la URL del host: `accepted` y después `settled` en devnet, o `settled` vía stub si el riel no carga al arrancar, dicho en el README |
| **No incluye** | Features de producto fuera del spec |
| **Autorización** | `hacé la fase 4` |

## Mapa

```text
Fase 0  → UC5, schema
Fase 1  → UC1, UC2, UC3, UC4
Fase 2  → UC6, UC7, UC8 con stub
Fase 3  → UC6 y UC8 en devnet
Fase 4  → demo en el server y README
```

Criterio de done del lab, al cerrar la fase 4: el servicio vive en el server y se puede mostrar un withdrawal `accepted → settled` en devnet, o `settled` vía stub si el riel no carga al arrancar, documentado.

## Cómo se trabajó

1. Autorizar una fase con un verbo en el mensaje (`hacé la fase 0`, y el número que corresponda).
2. Implementar solo esa fase.
3. Mostrar el criterio de done de esa fase.
4. Parar. La fase siguiente no empieza sola.

Ese ciclo cerró en la fase 4.
