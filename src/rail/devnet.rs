use sha2::{Digest, Sha256};
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_client::rpc_response::RpcConfirmedTransactionStatusWithSignature;
use solana_sdk::commitment_config::CommitmentConfig;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signature, Signer};
use solana_sdk::transaction::Transaction;
use spl_associated_token_account::get_associated_token_address;
use spl_associated_token_account::instruction::create_associated_token_account_idempotent;
use spl_token::state::{Account as TokenAccount, Mint};
use uuid::Uuid;

use crate::db::WithdrawalRepository;
use crate::domain::{PendingTransfer, Withdrawal};

use super::{SettlementOutcome, SettlementRail};

const DEVNET_RPC: &str = "https://api.devnet.solana.com";

pub struct SolanaDevnetRail<C, S> {
    chain: C,
    store: S,
    mint: String,
}

pub trait DevnetChain: Send + Sync {
    fn find_signature(
        &self,
        memo: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, ChainError>> + Send;
    fn signature_status(
        &self,
        signature: &str,
    ) -> impl std::future::Future<Output = Result<SignatureState, ChainError>> + Send;
    fn block_height(&self) -> impl std::future::Future<Output = Result<u64, ChainError>> + Send;
    fn prepare(
        &self,
        withdrawal: &Withdrawal,
        memo: &str,
    ) -> impl std::future::Future<Output = Result<PendingTransfer, ChainError>> + Send;
    fn broadcast(
        &self,
        pending: &PendingTransfer,
    ) -> impl std::future::Future<Output = Result<(), ChainError>> + Send;
}

pub trait PendingStore: Send + Sync {
    fn load(
        &self,
        id: Uuid,
    ) -> impl std::future::Future<Output = Result<Option<PendingTransfer>, String>> + Send;
    fn save(
        &self,
        id: Uuid,
        pending: &PendingTransfer,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureState {
    Unknown,
    Seen,
    Confirmed,
    Failed(String),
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

impl PendingStore for WithdrawalRepository {
    async fn load(&self, id: Uuid) -> Result<Option<PendingTransfer>, String> {
        self.load_pending(id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn save(&self, id: Uuid, pending: &PendingTransfer) -> Result<(), String> {
        self.save_pending(id, pending)
            .await
            .map_err(|error| error.to_string())
    }
}

impl SolanaDevnetRail<RpcDevnet, WithdrawalRepository> {
    pub async fn from_env(store: WithdrawalRepository) -> anyhow::Result<Self> {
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
            store,
            mint,
        })
    }
}

impl<C, S> SolanaDevnetRail<C, S>
where
    C: DevnetChain,
    S: PendingStore,
{
    #[cfg(test)]
    fn new(chain: C, store: S, mint: String) -> Self {
        Self { chain, store, mint }
    }

    async fn settle_pending(
        &self,
        withdrawal: &Withdrawal,
        memo: &str,
    ) -> Result<SettlementOutcome, ChainError> {
        if let Some(pending) = self
            .store
            .load(withdrawal.id)
            .await
            .map_err(ChainError::Transient)?
        {
            match self.decide(&pending).await? {
                Decision::Confirmed => {
                    return Ok(SettlementOutcome::Confirmed {
                        settlement_ref: pending.signature,
                    });
                }
                Decision::Resend => return self.broadcast_saved(&pending).await,
                Decision::Replace => {
                    if let Some(signature) = self.chain.find_signature(memo).await? {
                        return Ok(SettlementOutcome::Confirmed {
                            settlement_ref: signature,
                        });
                    }
                }
            }
        } else if let Some(signature) = self.chain.find_signature(memo).await? {
            return Ok(SettlementOutcome::Confirmed {
                settlement_ref: signature,
            });
        }

        let pending = self.chain.prepare(withdrawal, memo).await?;
        self.store
            .save(withdrawal.id, &pending)
            .await
            .map_err(ChainError::Transient)?;
        self.broadcast_saved(&pending).await
    }

    async fn decide(&self, pending: &PendingTransfer) -> Result<Decision, ChainError> {
        match self.chain.signature_status(&pending.signature).await? {
            SignatureState::Confirmed => Ok(Decision::Confirmed),
            SignatureState::Failed(reason) => Err(ChainError::Definitive(reason)),
            SignatureState::Seen => Ok(Decision::Resend),
            SignatureState::Unknown => {
                let height = self.chain.block_height().await?;
                if height <= pending.last_valid_block_height {
                    return Ok(Decision::Resend);
                }
                match self.chain.signature_status(&pending.signature).await? {
                    SignatureState::Confirmed => Ok(Decision::Confirmed),
                    SignatureState::Failed(reason) => Err(ChainError::Definitive(reason)),
                    SignatureState::Seen => Ok(Decision::Resend),
                    SignatureState::Unknown => Ok(Decision::Replace),
                }
            }
        }
    }

    async fn broadcast_saved(
        &self,
        pending: &PendingTransfer,
    ) -> Result<SettlementOutcome, ChainError> {
        self.chain.broadcast(pending).await?;
        Ok(SettlementOutcome::Confirmed {
            settlement_ref: pending.signature.clone(),
        })
    }
}

enum Decision {
    Confirmed,
    Resend,
    Replace,
}

impl<C, S> SettlementRail for SolanaDevnetRail<C, S>
where
    C: DevnetChain,
    S: PendingStore,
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
        match self.settle_pending(withdrawal, &memo).await {
            Ok(outcome) => outcome,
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

    async fn signature_status(&self, signature: &str) -> Result<SignatureState, ChainError> {
        let signature = signature
            .parse::<Signature>()
            .map_err(|_| ChainError::Definitive("stored signature is invalid".into()))?;
        let statuses = self
            .rpc
            .get_signature_statuses_with_history(&[signature])
            .await
            .map_err(classify)?
            .value;
        let Some(status) = statuses.into_iter().next().flatten() else {
            return Ok(SignatureState::Unknown);
        };
        if let Some(error) = status.err {
            return Ok(SignatureState::Failed(error.to_string()));
        }
        if status.satisfies_commitment(CommitmentConfig::confirmed()) {
            Ok(SignatureState::Confirmed)
        } else {
            Ok(SignatureState::Seen)
        }
    }

    async fn block_height(&self) -> Result<u64, ChainError> {
        self.rpc
            .get_block_height_with_commitment(CommitmentConfig::confirmed())
            .await
            .map_err(classify)
    }

    async fn prepare(
        &self,
        withdrawal: &Withdrawal,
        memo: &str,
    ) -> Result<PendingTransfer, ChainError> {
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
        let (blockhash, last_valid_block_height) = self
            .rpc
            .get_latest_blockhash_with_commitment(CommitmentConfig::confirmed())
            .await
            .map_err(classify)?;
        let mut transaction =
            Transaction::new_with_payer(&instructions, Some(&self.payer.pubkey()));
        transaction.sign(&[&self.payer], blockhash);
        let signature = transaction
            .signatures
            .first()
            .ok_or_else(|| ChainError::Definitive("signed transaction has no signature".into()))?
            .to_string();
        let signed_tx = bincode::serialize(&transaction).map_err(|error| {
            ChainError::Definitive(format!(
                "could not serialize the signed transaction: {error}"
            ))
        })?;
        Ok(PendingTransfer {
            signature,
            signed_tx,
            last_valid_block_height,
        })
    }

    async fn broadcast(&self, pending: &PendingTransfer) -> Result<(), ChainError> {
        let transaction: Transaction =
            bincode::deserialize(&pending.signed_tx).map_err(|error| {
                ChainError::Definitive(format!("stored transaction is invalid: {error}"))
            })?;
        match self.rpc.send_and_confirm_transaction(&transaction).await {
            Ok(_) => Ok(()),
            Err(error) => match self.signature_status(&pending.signature).await? {
                SignatureState::Confirmed => Ok(()),
                SignatureState::Failed(reason) => Err(ChainError::Definitive(reason)),
                SignatureState::Seen | SignatureState::Unknown => Err(classify(error)),
            },
        }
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
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::sync::Mutex;

    use super::*;
    use crate::domain::WithdrawalStatus;

    struct MemoryStore {
        rows: Mutex<HashMap<Uuid, PendingTransfer>>,
        fail_save: bool,
    }

    impl MemoryStore {
        fn new() -> Self {
            Self {
                rows: Mutex::new(HashMap::new()),
                fail_save: false,
            }
        }
    }

    impl PendingStore for MemoryStore {
        async fn load(&self, id: Uuid) -> Result<Option<PendingTransfer>, String> {
            Ok(self.rows.lock().expect("store lock").get(&id).cloned())
        }

        async fn save(&self, id: Uuid, pending: &PendingTransfer) -> Result<(), String> {
            if self.fail_save {
                return Err("store unavailable".into());
            }
            self.rows
                .lock()
                .expect("store lock")
                .insert(id, pending.clone());
            Ok(())
        }
    }

    struct FakeChain {
        prepares: AtomicU32,
        broadcasts: Mutex<Vec<String>>,
        height: AtomicU64,
        statuses: Mutex<HashMap<String, SignatureState>>,
        confirm_on_broadcast: bool,
    }

    impl FakeChain {
        fn new(confirm_on_broadcast: bool) -> Self {
            Self {
                prepares: AtomicU32::new(0),
                broadcasts: Mutex::new(Vec::new()),
                height: AtomicU64::new(50),
                statuses: Mutex::new(HashMap::new()),
                confirm_on_broadcast,
            }
        }

        fn prepares(&self) -> u32 {
            self.prepares.load(Ordering::SeqCst)
        }

        fn broadcasts(&self) -> Vec<String> {
            self.broadcasts.lock().expect("broadcast lock").clone()
        }
    }

    impl DevnetChain for FakeChain {
        async fn find_signature(&self, _memo: &str) -> Result<Option<String>, ChainError> {
            Ok(None)
        }

        async fn signature_status(&self, signature: &str) -> Result<SignatureState, ChainError> {
            Ok(self
                .statuses
                .lock()
                .expect("status lock")
                .get(signature)
                .cloned()
                .unwrap_or(SignatureState::Unknown))
        }

        async fn block_height(&self) -> Result<u64, ChainError> {
            Ok(self.height.load(Ordering::SeqCst))
        }

        async fn prepare(
            &self,
            _withdrawal: &Withdrawal,
            _memo: &str,
        ) -> Result<PendingTransfer, ChainError> {
            let count = self.prepares.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(PendingTransfer {
                signature: format!("sig-{count}"),
                signed_tx: format!("tx-{count}").into_bytes(),
                last_valid_block_height: 100,
            })
        }

        async fn broadcast(&self, pending: &PendingTransfer) -> Result<(), ChainError> {
            self.broadcasts
                .lock()
                .expect("broadcast lock")
                .push(pending.signature.clone());
            if self.confirm_on_broadcast {
                self.statuses
                    .lock()
                    .expect("status lock")
                    .insert(pending.signature.clone(), SignatureState::Confirmed);
                Ok(())
            } else {
                Err(ChainError::Transient(
                    "confirmation is still pending".into(),
                ))
            }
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
        let mint = Pubkey::new_unique().to_string();
        let destination = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(FakeChain::new(true), MemoryStore::new(), mint.clone());
        let request = withdrawal(&mint, &destination, "withdraw-1");

        let first = rail.settle(&request).await;
        let second = rail.settle(&request).await;

        assert_eq!(rail.chain.prepares(), 1);
        assert_eq!(rail.chain.broadcasts(), vec!["sig-1".to_string()]);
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
    async fn retry_before_expiry_resends_the_same_signature() {
        let mint = Pubkey::new_unique().to_string();
        let destination = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(FakeChain::new(false), MemoryStore::new(), mint.clone());
        let request = withdrawal(&mint, &destination, "withdraw-retry");

        let first = rail.settle(&request).await;
        let second = rail.settle(&request).await;

        assert!(matches!(first, SettlementOutcome::Transient { .. }));
        assert!(matches!(second, SettlementOutcome::Transient { .. }));
        assert_eq!(rail.chain.prepares(), 1);
        assert_eq!(
            rail.chain.broadcasts(),
            vec!["sig-1".to_string(), "sig-1".to_string()]
        );
    }

    #[tokio::test]
    async fn expired_unseen_signature_builds_a_new_transaction() {
        let mint = Pubkey::new_unique().to_string();
        let destination = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(FakeChain::new(false), MemoryStore::new(), mint.clone());
        let request = withdrawal(&mint, &destination, "withdraw-expired");

        let first = rail.settle(&request).await;
        rail.chain.height.store(101, Ordering::SeqCst);
        let second = rail.settle(&request).await;

        assert!(matches!(first, SettlementOutcome::Transient { .. }));
        assert!(matches!(second, SettlementOutcome::Transient { .. }));
        assert_eq!(rail.chain.prepares(), 2);
        assert_eq!(
            rail.chain.broadcasts(),
            vec!["sig-1".to_string(), "sig-2".to_string()]
        );
    }

    #[tokio::test]
    async fn failed_store_does_not_broadcast() {
        let mint = Pubkey::new_unique().to_string();
        let destination = Pubkey::new_unique().to_string();
        let store = MemoryStore {
            rows: Mutex::new(HashMap::new()),
            fail_save: true,
        };
        let rail = SolanaDevnetRail::new(FakeChain::new(true), store, mint.clone());
        let outcome = rail
            .settle(&withdrawal(&mint, &destination, "withdraw-store"))
            .await;

        assert!(matches!(outcome, SettlementOutcome::Transient { .. }));
        assert_eq!(rail.chain.prepares(), 1);
        assert!(rail.chain.broadcasts().is_empty());
    }

    #[tokio::test]
    async fn bad_destination_does_not_send() {
        let mint = Pubkey::new_unique().to_string();
        let rail = SolanaDevnetRail::new(FakeChain::new(true), MemoryStore::new(), mint.clone());
        let outcome = rail
            .settle(&withdrawal(&mint, "not-a-pubkey", "withdraw-2"))
            .await;
        assert!(matches!(outcome, SettlementOutcome::Definitive { .. }));
        assert_eq!(rail.chain.prepares(), 0);
        assert!(rail.chain.broadcasts().is_empty());
    }
}
