use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use crate::domain::Withdrawal;

use super::{SettlementOutcome, SettlementRail};

#[derive(Clone)]
enum Mode {
    Confirm,
    #[cfg(test)]
    Transient,
    #[cfg(test)]
    Definitive,
}

/// In-process rail. A confirmed settlement is marked `stub:<withdrawal id>`.
#[derive(Clone)]
pub struct StubRail {
    mode: Mode,
    calls: Arc<AtomicU32>,
}

impl StubRail {
    pub fn confirm() -> Self {
        Self::new(Mode::Confirm)
    }

    #[cfg(test)]
    pub fn transient() -> Self {
        Self::new(Mode::Transient)
    }

    #[cfg(test)]
    pub fn definitive() -> Self {
        Self::new(Mode::Definitive)
    }

    #[cfg(test)]
    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }

    fn new(mode: Mode) -> Self {
        Self {
            mode,
            calls: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl SettlementRail for StubRail {
    async fn settle(&self, withdrawal: &Withdrawal) -> SettlementOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.mode {
            Mode::Confirm => SettlementOutcome::Confirmed {
                settlement_ref: format!("stub:{}", withdrawal.id),
            },
            #[cfg(test)]
            Mode::Transient => SettlementOutcome::Transient {
                reason: "stub transient failure".into(),
            },
            #[cfg(test)]
            Mode::Definitive => SettlementOutcome::Definitive {
                reason: "stub definitive failure".into(),
            },
        }
    }
}
