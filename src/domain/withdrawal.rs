use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Body of `POST /withdrawals`. `amount` is a base-unit integer in a string.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateWithdrawal {
    pub amount: String,
    pub mint: String,
    pub destination: String,
}

/// Validated withdrawal request. Amount is base units of the mint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWithdrawal {
    pub amount: u64,
    pub mint: String,
    pub destination: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub id: Uuid,
    pub amount: u64,
    pub mint: String,
    pub destination: String,
    pub idempotency_key: String,
    pub status: WithdrawalStatus,
    pub settlement_ref: Option<String>,
    pub last_error: Option<String>,
}

/// Transaction signed and stored before it is broadcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTransfer {
    pub signature: String,
    pub signed_tx: Vec<u8>,
    pub last_valid_block_height: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WithdrawalStatus {
    Accepted,
    Processing,
    Settled,
    Failed,
}

impl WithdrawalStatus {
    pub(crate) fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "accepted" => Some(Self::Accepted),
            "processing" => Some(Self::Processing),
            "settled" => Some(Self::Settled),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Settled | Self::Failed)
    }
}

impl CreateWithdrawal {
    pub fn validate(self) -> Result<NewWithdrawal, &'static str> {
        Ok(NewWithdrawal {
            amount: parse_amount(&self.amount)?,
            mint: require_address(&self.mint)?,
            destination: require_address(&self.destination)?,
        })
    }
}

impl Withdrawal {
    pub fn same_request(&self, request: &NewWithdrawal) -> bool {
        self.amount == request.amount
            && self.mint == request.mint
            && self.destination == request.destination
    }
}

fn parse_amount(raw: &str) -> Result<u64, &'static str> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("amount must be a positive integer string");
    }
    let amount: u64 = raw
        .parse()
        .map_err(|_| "amount must be a positive integer string")?;
    if amount == 0 {
        return Err("amount must be a positive integer string");
    }
    Ok(amount)
}

fn require_address(raw: &str) -> Result<String, &'static str> {
    if raw.is_empty() || raw.len() > 128 || raw.chars().any(char::is_whitespace) {
        return Err("mint and destination must be non-empty and contain no whitespace");
    }
    Ok(raw.to_string())
}
