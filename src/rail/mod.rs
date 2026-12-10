mod stub;

use crate::domain::Withdrawal;

pub use stub::StubRail;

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
