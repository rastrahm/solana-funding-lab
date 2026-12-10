-- Off-chain source of truth for a withdrawal request.
-- Phase 0 creates the table only. No HTTP write path yet.
-- amount is base units of the mint. NUMERIC(20, 0) holds a full u64.

CREATE TABLE withdrawals (
    id UUID PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE,
    amount NUMERIC(20, 0) NOT NULL CHECK (amount > 0),
    mint TEXT NOT NULL,
    destination TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'accepted' CHECK (
        status IN ('accepted', 'processing', 'settled', 'failed')
    ),
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    settlement_ref TEXT,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
