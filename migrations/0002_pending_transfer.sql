-- Signed transfer kept so a retry can resend the same signature.
-- The row is written before the broadcast.

ALTER TABLE withdrawals
    ADD COLUMN pending_signature TEXT,
    ADD COLUMN signed_tx BYTEA,
    ADD COLUMN last_valid_block_height BIGINT;
