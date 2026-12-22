mod devnet;
mod stub;

use crate::domain::Withdrawal;

pub use devnet::SolanaDevnetRail;
pub use stub::StubRail;

pub enum ActiveRail {
    Stub(StubRail),
    Devnet(Box<SolanaDevnetRail<devnet::RpcDevnet, crate::db::WithdrawalRepository>>),
}

#[derive(Debug)]
pub enum SettlementOutcome {
    Confirmed {
        settlement_ref: String,
    },
    /// Produced by the stub in tests, and by the devnet rail in phase 3.
    #[cfg_attr(not(test), allow(dead_code))]
    Transient {
        reason: String,
    },
    /// Produced by the stub in tests, and by the devnet rail in phase 3.
    #[cfg_attr(not(test), allow(dead_code))]
    Definitive {
        reason: String,
    },
}

pub trait SettlementRail: Send + Sync {
    fn settle(
        &self,
        withdrawal: &Withdrawal,
    ) -> impl std::future::Future<Output = SettlementOutcome> + Send;
}

impl SettlementRail for ActiveRail {
    async fn settle(&self, withdrawal: &Withdrawal) -> SettlementOutcome {
        match self {
            Self::Stub(rail) => rail.settle(withdrawal).await,
            Self::Devnet(rail) => rail.settle(withdrawal).await,
        }
    }
}

/// Use the devnet adapter when its configuration loads. Otherwise keep the stub reserve.
pub async fn active_from_env(repo: crate::db::WithdrawalRepository) -> ActiveRail {
    match SolanaDevnetRail::from_env(repo).await {
        Ok(rail) => {
            tracing::info!("settlement rail: solana devnet");
            ActiveRail::Devnet(Box::new(rail))
        }
        Err(error) => {
            tracing::warn!(%error, "devnet rail unavailable; worker will use the stub reserve");
            ActiveRail::Stub(StubRail::confirm())
        }
    }
}
