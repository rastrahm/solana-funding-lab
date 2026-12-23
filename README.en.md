# solana-funding-lab

Spanish: [README.md](README.md). Verification and demo results: [doc/en/results.md](doc/en/results.md).

Portfolio lab. A Rust API accepts a withdrawal request, queues it, and a worker settles it with an SPL transfer on **Solana devnet**.

It is not an exchange, it does not custody third-party funds, and it does not run on mainnet. There is no interface, no authentication, and no second rail.

## What it does

1. `POST /withdrawals` persists the request in Postgres as `accepted` and queues it in Redis. The response does not wait for the transaction.
2. The worker moves it to `processing` and settles it.
3. `GET /withdrawals/{id}` shows the current status: `accepted → processing → settled | failed`.

Postgres is the source of truth for the request. The chain only records the settlement.

| Piece | On this host |
| --- | --- |
| API | `http://127.0.0.1:18080` |
| Postgres and Redis | Native, already installed. Docker is not required |
| Process | user systemd, unit `solana-funding-lab.service` |
| Network | `https://api.devnet.solana.com` |
| Lab mint | `7qWEuT8tzSp1CFRCPL3WYHkg6ZdiAkSNWvvxjFMGiVFb` (6 decimals) |
| Treasury | The wallet in `SOLANA_KEYPAIR_PATH`. This machine’s Solana CLI can keep pointing at localhost: the process uses the URL in `.env` |

`amount` is in base units. With 6 decimals, `"1000000"` is 1 token. `destination` is the pubkey of the wallet that receives the tokens. The worker creates that wallet’s associated token account when it is missing, and the lab treasury pays for it.

The transaction carries the memo `sfl:` plus the SHA-256 of the `Idempotency-Key`. Before the broadcast, the worker stores the signed transaction, its signature, and `last_valid_block_height` on the withdrawal row. A retry resends those same bytes. It asks `getSignatureStatuses` with `searchTransactionHistory` set, so a transfer that already landed is still visible after the recent status cache has dropped it. A new transaction is built only after the block height has passed `last_valid_block_height` and that search still returns nothing. The memo stays as a second check: if it is already confirmed, the worker does not send another transfer and stores the signature in `settlement_ref`.

If `SOLANA_KEYPAIR_PATH` or `SOLANA_MINT` is unset, or if the mint does not load at startup, the worker uses the stub rail. In that case `settlement_ref` is `stub:{id}` and the journal says so. An RPC URL that contains `mainnet` is rejected.

## Idempotency

The client generates the `Idempotency-Key` (one UUID per request) and repeats it on retry.

| Case | Result |
| --- | --- |
| First time, valid body | `201` and the resource as `accepted` |
| Same key and same body | `200` with the same `id` and the current status. No second row and no second transaction |
| Same key and a different body | `422` |
| No key, or an invalid body | `400` |
| `GET` of an unknown id | `404` |

The key is global: there is no user. Two keys are two withdrawals, even when the amount, the mint, and the destination match. The detail is in `doc/en/use-cases.md`.

## Service

The binary and the unit follow the same pattern as the other user services on this host: `EnvironmentFile` with the local `.env`, `ExecStart` pointing at the release binary, logs in the journal.

```bash
cargo build --release
cp deploy/solana-funding-lab.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now solana-funding-lab.service
systemctl --user status solana-funding-lab.service
journalctl --user -u solana-funding-lab.service -f
```

`.env` is not versioned. The names are in `.env.example`. Postgres and Redis have to be up before the service: they are system units, not part of this lab.

## Curl demo

Against `http://127.0.0.1:18080`. The `201` carries `accepted`. The following `GET` shows `processing` and, when devnet confirms, `settled` with the signature in `settlement_ref`. If the rail stayed on the stub, the same `GET` ends as `settled` with `stub:{id}`.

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

# Replay: same id, no second settlement.
curl -sS -D - -o /dev/null -X POST "$BASE/withdrawals" \
  -H "content-type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d "{\"amount\":\"1000000\",\"mint\":\"$MINT\",\"destination\":\"$DEST\"}"

# Same key, different amount.
curl -sS -D - -o /dev/null -X POST "$BASE/withdrawals" \
  -H "content-type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d "{\"amount\":\"2000000\",\"mint\":\"$MINT\",\"destination\":\"$DEST\"}"

ID=$(jq -r .id /tmp/sfl-retiro.json)
curl -sS "$BASE/withdrawals/$ID"
```

The `422` responds `{"error":"idempotency key already used with a different body"}`.
