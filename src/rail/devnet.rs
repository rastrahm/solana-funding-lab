use sha2::{Digest, Sha256};
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_client::rpc_response::RpcConfirmedTransactionStatusWithSignature;
use solana_sdk::commitment_config::CommitmentConfig;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signer};
use solana_sdk::transaction::Transaction;
use spl_associated_token_account::get_associated_token_address;
use spl_associated_token_account::instruction::create_associated_token_account_idempotent;
use spl_token::state::{Account as TokenAccount, Mint};

use crate::domain::Withdrawal;

use super::{SettlementOutcome, SettlementRail};

const DEVNET_RPC: &str = "https://api.devnet.solana.com";

pub struct SolanaDevnetRail<C> {
    chain: C,
    mint: String,
}

pub trait DevnetChain: Send + Sync {
    fn find_signature(
        &self,
        memo: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, ChainError>> + Send;
    fn submit(
        &self,
        withdrawal: &Withdrawal,
        memo: &str,
    ) -> impl std::future::Future<Output = Result<String, ChainError>> + Send;
}

pub enum ChainError {
    Transient(String),
    Definitive(String),
}

pub struct RpcDevnet {
    rpc: RpcClient,
    payer: Keypair,
    mint: Pubkey,
    decimals: u8,
}

impl SolanaDevnetRail<RpcDevnet> {
    pub async fn from_env() -> anyhow::Result<Self> {
        let rpc_url = std::env::var("SOLANA_RPC_URL").unwrap_or_else(|_| DEVNET_RPC.to_string());
        if rpc_url.to_ascii_lowercase().contains("mainnet") {
            anyhow::bail!("SOLANA_RPC_URL points at mainnet; this lab only settles on devnet");
        }
        let keypair_path = std::env::var("SOLANA_KEYPAIR_PATH")
            .map_err(|_| anyhow::anyhow!("SOLANA_KEYPAIR_PATH is unset"))?;
        let mint =
            std::env::var("SOLANA_MINT").map_err(|_| anyhow::anyhow!("SOLANA_MINT is unset"))?;
        let payer = read_keypair_file(&keypair_path)
            .map_err(|error| anyhow::anyhow!("could not read SOLANA_KEYPAIR_PATH: {error}"))?;
        let mint_pubkey = mint
            .parse::<Pubkey>()
            .map_err(|_| anyhow::anyhow!("SOLANA_MINT is not a pubkey"))?;
        let rpc = RpcClient::new_with_commitment(rpc_url, CommitmentConfig::confirmed());
        let account = rpc
            .get_account(&mint_pubkey)
            .await
            .map_err(|error| anyhow::anyhow!("could not load the lab mint on devnet: {error}"))?;
        let mint_state = Mint::unpack(&account.data)
            .map_err(|error| anyhow::anyhow!("SOLANA_MINT is not an SPL mint: {error}"))?;
        Ok(Self {
            chain: RpcDevnet {
                rpc,
                payer,
                mint: mint_pubkey,
                decimals: mint_state.decimals,
            },
            mint,
        })
    }
}

impl<C> SolanaDevnetRail<C>
where
    C: DevnetChain,
{
    #[cfg(test)]
    fn new(chain: C, mint: String) -> Self {
        Self { chain, mint }
    }
}

impl<C> SettlementRail for SolanaDevnetRail<C>
where
    C: DevnetChain,
{
    async fn settle(&self, withdrawal: &Withdrawal) -> SettlementOutcome {
        if withdrawal.mint != self.mint {
            return SettlementOutcome::Definitive {
                reason: "mint is not the lab devnet mint".into(),
            };
        }
        if withdrawal.destination.parse::<Pubkey>().is_err() {
            return SettlementOutcome::Definitive {
                reason: "destination is not a devnet pubkey".into(),
            };
        }
        let memo = memo_for(&withdrawal.idempotency_key);
        match self.chain.find_signature(&memo).await {
            Ok(Some(signature)) => SettlementOutcome::Confirmed {
                settlement_ref: signature,
            },
            Ok(None) => match self.chain.submit(withdrawal, &memo).await {
                Ok(signature) => SettlementOutcome::Confirmed {
                    settlement_ref: signature,
                },
                Err(ChainError::Transient(reason)) => SettlementOutcome::Transient { reason },
                Err(ChainError::Definitive(reason)) => SettlementOutcome::Definitive { reason },
            },
            Err(ChainError::Transient(reason)) => SettlementOutcome::Transient { reason },
            Err(ChainError::Definitive(reason)) => SettlementOutcome::Definitive { reason },
        }
    }
}

impl DevnetChain for RpcDevnet {
    async fn find_signature(&self, memo: &str) -> Result<Option<String>, ChainError> {
        let rows = self
            .rpc
            .get_signatures_for_address(&self.payer.pubkey())
            .await
            .map_err(classify)?;
        Ok(rows
            .into_iter()
            .find_map(|row| signature_for_memo(row, memo)))
    }

    async fn submit(&self, withdrawal: &Withdrawal, memo: &str) -> Result<String, ChainError> {
        let owner = withdrawal
            .destination
            .parse::<Pubkey>()
            .map_err(|_| ChainError::Definitive("destination is not a devnet pubkey".into()))?;
        let source = get_associated_token_address(&self.payer.pubkey(), &self.mint);
        let destination = get_associated_token_address(&owner, &self.mint);
        let source_account = self.rpc.get_account(&source).await.map_err(|error| {
            let text = error.to_string();
            if text.contains("AccountNotFound") {
                ChainError::Definitive("lab treasury token account is missing".into())
            } else {
                classify(error)
            }
        })?;
        let treasury = TokenAccount::unpack(&source_account.data).map_err(|error| {
            ChainError::Definitive(format!("lab treasury token account is invalid: {error}"))
        })?;
        if treasury.amount < withdrawal.amount {
            return Err(ChainError::Definitive(
                "lab treasury balance is too low".into(),
            ));
        }

        let instructions = vec![
            create_associated_token_account_idempotent(
                &self.payer.pubkey(),
                &owner,
                &self.mint,
                &spl_token::id(),
            ),
            spl_token::instruction::transfer_checked(
                &spl_token::id(),
                &source,
                &self.mint,
                &destination,
                &self.payer.pubkey(),
                &[],
                withdrawal.amount,
                self.decimals,
            )
            .map_err(|error| {
                ChainError::Definitive(format!("could not build the transfer: {error}"))
            })?,
            spl_memo::build_memo(memo.as_bytes(), &[&self.payer.pubkey()]),
        ];
        let blockhash = self.rpc.get_latest_blockhash().await.map_err(classify)?;
        let mut transaction =
            Transaction::new_with_payer(&instructions, Some(&self.payer.pubkey()));
        transaction.sign(&[&self.payer], blockhash);
        let signature = self
            .rpc
            .send_and_confirm_transaction(&transaction)
            .await
            .map_err(classify)?;
        Ok(signature.to_string())
    }
}

pub fn memo_for(idempotency_key: &str) -> String {
    let digest = Sha256::digest(idempotency_key.as_bytes());
    format!("sfl:{}", hex::encode(digest))
}

fn signature_for_memo(
    row: RpcConfirmedTransactionStatusWithSignature,
    memo: &str,
) -> Option<String> {
    if row.err.is_some() {
        return None;
    }
    row.memo
        .filter(|stored| stored.contains(memo))
        .map(|_| row.signature)
}

fn classify(error: impl std::fmt::Display) -> ChainError {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("insufficient")
        || lower.contains("invalid")
        || lower.contains("custom program error")
        || lower.contains("owner does not match")
    {
        ChainError::Definitive(text)
    } else {
        ChainError::Transient(text)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::domain::WithdrawalStatus;
    use uuid::Uuid;

    struct FakeChain {
        submits: Arc<AtomicU32>,
        settled: Arc<Mutex<Option<(String, String)>>>,
    }

    impl FakeChain {
        fn new() -> Self {
            Self {
                submits: Arc::new(AtomicU32::new(0)),
                settled: Arc::new(Mutex::new(None)),
            }
        }

        fn submits(&self) -> u32 {
            self.submits.load(Ordering::SeqCst)
        }
    }

    impl DevnetChain for FakeChain {
        async fn find_signature(&self, memo: &str) -> Result<Option<String>, ChainError> {
            let settled = self.settled.lock().expect("fake chain lock");
            Ok(settled
                .as_ref()
                .filter(|(known, _)| known == memo)
                .map(|(_, signature)| signature.clone()))
        }

        async fn submit(&self, _withdrawal: &Withdrawal, memo: &str) -> Result<String, ChainError> {
            let count = self.submits.fetch_add(1, Ordering::SeqCst) + 1;
            let signature = format!("sig-{count}");
            *self.settled.lock().expect("fake chain lock") =
                Some((memo.to_string(), signature.clone()));
            Ok(signature)
        }
    }

    fn withdrawal(mint: &str, destination: &str, key: &str) -> Withdrawal {
        Withdrawal {
            id: Uuid::new_v4(),
            amount: 1_000,
            mint: mint.to_string(),
            destination: destination.to_string(),
            idempotency_key: key.to_string(),
            status: WithdrawalStatus::Processing,
            settlement_ref: None,
            last_error: None,
        }
    }

    #[test]
    fn memo_depends_only_on_the_idempotency_key() {
        let first = memo_for("same-key");
        assert_eq!(first, memo_for("same-key"));
        assert_ne!(first, memo_for("other-key"));
        assert!(first.starts_with("sfl:"));
    }

    #[tokio::test]
    async fn second_settle_does_not_send_another_transaction() {
        let chain = FakeChain::new();
        let mint = Pubkey::new_unique().to_string();
        let destination = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(chain, mint.clone());
        let request = withdrawal(&mint, &destination, "withdraw-1");

        let first = rail.settle(&request).await;
        let second = rail.settle(&request).await;

        assert_eq!(rail.chain.submits(), 1);
        match (first, second) {
            (
                SettlementOutcome::Confirmed {
                    settlement_ref: left,
                },
                SettlementOutcome::Confirmed {
                    settlement_ref: right,
                },
            ) => assert_eq!(left, right),
            other => panic!("expected two confirmed settlements, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn bad_destination_does_not_send() {
        let chain = FakeChain::new();
        let mint = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(chain, mint.clone());
        let outcome = rail
            .settle(&withdrawal(&mint, "not-a-pubkey", "withdraw-2"))
            .await;
        assert!(matches!(outcome, SettlementOutcome::Definitive { .. }));
        assert_eq!(rail.chain.submits(), 0);
    }
}
