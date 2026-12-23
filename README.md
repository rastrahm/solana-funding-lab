# solana-funding-lab

English: [README.en.md](README.en.md). Resultados de la verificación y del demo: [doc/resultados.md](doc/resultados.md).

Lab de portafolio. Una API Rust acepta un pedido de retiro, lo encola y un worker lo liquida con una transferencia SPL en **Solana devnet**.

No es un exchange, no custodia fondos de terceros y no opera en mainnet. No hay interfaz, ni autenticación, ni más de un riel.

## Qué hace

1. `POST /withdrawals` persiste el pedido en Postgres como `accepted` y lo encola en Redis. La respuesta no espera la transacción.
2. El worker lo pasa a `processing` y lo liquida.
3. `GET /withdrawals/{id}` muestra el estado vigente: `accepted → processing → settled | failed`.

Postgres es la fuente de verdad del pedido. La cadena solo registra la liquidación.

| Pieza | En este host |
| --- | --- |
| API | `http://127.0.0.1:18080` |
| Postgres y Redis | Nativos, ya instalados. Docker no hace falta |
| Proceso | systemd de usuario, unidad `solana-funding-lab.service` |
| Red | `https://api.devnet.solana.com` |
| Mint de lab | `7qWEuT8tzSp1CFRCPL3WYHkg6ZdiAkSNWvvxjFMGiVFb` (6 decimales) |
| Tesorería | La wallet de `SOLANA_KEYPAIR_PATH`. El CLI de Solana de esta máquina puede seguir apuntando a localhost: el proceso usa la URL del `.env` |

`amount` va en unidades base. Con 6 decimales, `"1000000"` es 1 token. `destination` es la pubkey de la wallet que recibe. El worker crea la cuenta asociada de esa wallet si no existe, y la paga la tesorería del lab.

La transacción lleva el memo `sfl:` más el SHA-256 de la `Idempotency-Key`. Antes del broadcast, el worker guarda en la fila del retiro la transacción firmada, su firma y `last_valid_block_height`. Un reintento reenvía esos mismos bytes. Consulta `getSignatureStatuses` con `searchTransactionHistory`, así una transferencia que ya entró sigue visible cuando el caché reciente de estados ya no la tiene. Arma una transacción nueva solo cuando la altura de bloque pasó `last_valid_block_height` y esa búsqueda sigue vacía. El memo queda como segunda comprobación: si ya está confirmado, el worker no manda otra transferencia y guarda la firma en `settlement_ref`.

Si `SOLANA_KEYPAIR_PATH` o `SOLANA_MINT` no están, o si el mint no carga al arrancar, el worker usa el riel stub. En ese caso `settlement_ref` es `stub:{id}` y el journal lo dice. Una URL de RPC que contenga `mainnet` se rechaza.

## Idempotencia

El cliente genera la `Idempotency-Key` (un UUID por pedido) y la repite si reintenta.

| Caso | Resultado |
| --- | --- |
| Primera vez, body válido | `201` y el recurso en `accepted` |
| Misma key y mismo body | `200` con el mismo `id` y el estado vigente. No hay segunda fila ni segunda transacción |
| Misma key y otro body | `422` |
| Sin key, o body inválido | `400` |
| `GET` de un id que no existe | `404` |

La key es global: no hay usuario. Dos keys son dos retiros, aunque el monto, el mint y el destino coincidan. El detalle está en `doc/casos-de-uso.md`.

## Servicio

El binario y la unidad siguen el mismo patrón que los otros servicios de usuario de este host: `EnvironmentFile` con el `.env` local, `ExecStart` al binario de release, logs en el journal.

```bash
cargo build --release
cp deploy/solana-funding-lab.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now solana-funding-lab.service
systemctl --user status solana-funding-lab.service
journalctl --user -u solana-funding-lab.service -f
```

El `.env` no se versiona. Los nombres están en `.env.example`. Postgres y Redis tienen que estar arriba antes que el servicio: son unidades del sistema, no de este lab.

## Demo con curl

Contra `http://127.0.0.1:18080`. El `201` trae `accepted`. El `GET` siguiente muestra `processing` y, cuando devnet confirma, `settled` con la firma en `settlement_ref`. Si el riel quedó en stub, el mismo `GET` termina en `settled` con `stub:{id}`.

```bash
BASE=http://127.0.0.1:18080
MINT=7qWEuT8tzSp1CFRCPL3WYHkg6ZdiAkSNWvvxjFMGiVFb
DEST=EdKTKkUbsUC1ZGqKdk4uddaNf278etKtKYtBGnXC2zxZ
KEY=$(uuidgen)

curl -sS "$BASE/health"

curl -sS -D - -o /tmp/sfl-retiro.json -X POST "$BASE/withdrawals" \
  -H "content-type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d "{\"amount\":\"1000000\",\"mint\":\"$MINT\",\"destination\":\"$DEST\"}"

# Replay: mismo id, sin segunda liquidación.
curl -sS -D - -o /dev/null -X POST "$BASE/withdrawals" \
  -H "content-type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d "{\"amount\":\"1000000\",\"mint\":\"$MINT\",\"destination\":\"$DEST\"}"

# Misma key, otro monto.
curl -sS -D - -o /dev/null -X POST "$BASE/withdrawals" \
  -H "content-type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d "{\"amount\":\"2000000\",\"mint\":\"$MINT\",\"destination\":\"$DEST\"}"

ID=$(jq -r .id /tmp/sfl-retiro.json)
curl -sS "$BASE/withdrawals/$ID"
```

El `422` responde `{"error":"idempotency key already used with a different body"}`.
