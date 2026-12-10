# Parámetros de creación — solana-funding-lab

> Spec previo al scaffold. **No es el código del proyecto.**  
> Caso de uso: **retiro crypto / funding** (aceptar → encolar → liquidar on-chain).  
> Hermano conceptual de `nest-settlement-lab`; riel real de lab = **Solana SPL en devnet**.  
> Relación con `pasarela`: misma familia de ideas; este lab es **más chico**, un solo riel, deployable en el server **sin Docker**.

---

## Identidad

| Campo | Valor |
| --- | --- |
| **Nombre repo / carpeta** | `solana-funding-lab` |
| **Ubicación** | `/home/rolando/Programacion/Solana/solana-funding-lab` |
| **Tipo** | Lab de portafolio hosteable (no exchange, no custodio de producción) |
| **Idioma código / commits** | Inglés |
| **Docs** | ES (+ EN si se publica) |
| **Licencia sugerida** | MIT OR Apache-2.0 · `publish = false` en crates |

---

## Problema que resuelve (caso práctico)

Usuario o sistema pide **fondear / retirar** valor en Solana.

1. La API **acepta** el pedido de inmediato (`accepted`) con `Idempotency-Key`.
2. Un **worker** lo procesa de forma async (no bloquea al cliente en la tx on-chain).
3. La liquidación usa un **programa / transferencia SPL en devnet** (riel Solana).
4. Reintentos acotados si falla de forma transient; fallo definitivo → `failed`.
5. Misma key + mismo body → misma respuesta; **nunca dos liquidaciones** por el mismo pedido.

Analogía de producto: “withdraw / deposit crypto” en un exchange o wallet custody-lite — acá solo el **contrato de estados + riel Solana de lab**.

---

## Stack (fijo para v1)

| Capa | Tecnología |
| --- | --- |
| API HTTP | Rust · Axum |
| Persistencia | PostgreSQL · sqlx |
| Cola / worker | Redis (cola simple propia o crate tipo Apalis) — **sin Docker obligatorio** |
| On-chain | Solana · Anchor (o SPL token transfer) · **devnet only** |
| Deploy server | Binario + systemd (o el patrón ya usado en el server) · Postgres/Redis nativos |
| Tests | Mínimos: happy path + idempotencia + no doble settle |

**Fuera de v1:** Docker/Compose como requisito de prod, UI, OAuth, multi-rail, mainnet, Kafka, multi-tenant, custody MPC.

---

## Contrato HTTP (alineado al lab Nest)

| Método | Ruta | Notas |
| --- | --- | --- |
| `POST` | `/funding` o `/withdrawals` | Header `Idempotency-Key` obligatorio; body: amount, mint/asset, destino |
| `GET` | `/funding/:id` o `/withdrawals/:id` | Estado actual |
| `GET` | `/health` | Liveness |

Elegir **un** recurso de dominio en el scaffold (`funding` *o* `withdrawals`) y documentarlo; no ambos en v1. Recomendación: **`/withdrawals`** (narrativa retiro crypto).

### Estados

`accepted → processing → settled | failed`

### Reglas de idempotencia

| Caso | Resultado |
| --- | --- |
| Misma key + mismo body | Mismo `id` / cuerpo (sin segunda fila ni segunda tx) |
| Misma key + body distinto | `422` |
| Sin key | `400` |

---

## On-chain (parámetros)

| Campo | Valor |
| --- | --- |
| Red | **devnet** (nunca mainnet en este lab) |
| Activo | SPL token de lab (mint propio o USDC-devnet documentado) |
| Modelo | Worker construye y envía tx; Postgres es fuente de verdad off-chain del pedido |
| Idempotencia on-chain | PDA o memo/`Idempotency-Key` hasheada para no reprocesar el mismo withdrawal |
| Honestidad CV | Decir siempre: **devnet / lab**, no production exchange |

Reusar ideas de `pasarela/programs/payment-settlement` solo como referencia; **no** clonar oracle/gateway/frontend.

---

## Alcance v1 (done)

- [ ] API + Postgres + worker + mock-or-devnet rail
- [ ] Idempotencia y anti doble settle
- [ ] Deploy en el server **sin Docker**
- [ ] Checklist curl real contra la URL pública / host
- [ ] README honesto (qué es / qué no es)
- [ ] 2–3 tests críticos (no plan TDD de 7 fases)

### Criterio de done

**El servicio vive en el server y se puede demostrar un withdrawal `accepted → settled` en devnet (o settled vía stub si la red cae, documentado).**

---

## Fuera de alcance explícito

- Mainnet / fondos reales de terceros
- KYC, compliance productizado, travel rule
- UI React
- Multi-rail (CEX stub, bank stub) — eso es `pasarela`
- Suite TDD fase-por-fase como motor del proyecto

---

## Relación con otros repos

| Repo | Rol |
| --- | --- |
| `nest-settlement-lab` | Mismo contrato off-chain; stack Nest + BullMQ + riel mock |
| `pasarela` | Multi-rail + oracle + checkout; más grande |
| `evm-funding-lab` | Hermano Java + Solidity (mismo caso de uso, otra cadena) |

---

## Estructura sugerida al crear el repo

```
solana-funding-lab/
├── Cargo.toml                 # workspace o binario único
├── README.md / README.es.md
├── parametros-proyecto.md     # este archivo
├── migrations/                # sqlx
├── src/
│   ├── main.rs
│   ├── api/
│   ├── domain/                # Withdrawal + status
│   ├── db/
│   ├── queue/
│   └── rail/                  # Solana adapter (devnet)
└── programs/                  # opcional: Anchor program del lab
```

---

## Fases ligeras (solo guía; no TDD teatro)

| Fase | Entrega | Autorización |
| --- | --- | --- |
| 0 | Skeleton Axum + health + Postgres schema withdrawals | pedir explícita |
| 1 | POST/GET + idempotencia (sin on-chain) | pedir explícita |
| 2 | Worker + estados + riel stub | pedir explícita |
| 3 | Adapter Solana devnet + anti doble settle | pedir explícita |
| 4 | Deploy server + README demo curl | pedir explícita |

Cada fase requiere verbo claro del usuario antes de implementar.

---

## Notas de portfolio / LinkedIn

- Encaje narrativo: money movement, funding/withdraw, Solana, Rust backend.
- No afirmar mainnet ni volumen de exchange.
- Par ES/EN del post cuando el demo esté hosteado.
