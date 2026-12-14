//! Resource accounting.
//!
//! Two kinds of budget exist, matching what the 0.8 reference learned:
//!
//! - [`WorkBudget`]: monotonic counters for work done in one validation run
//!   (operations, decoded bytes). Charges are never returned.
//! - [`RetainedBudget`]: a cap on bytes *held* at the same time. Each
//!   reservation is a [`RetainedCharge`] that releases its bytes when dropped.
//!
//! Exhausting either is reported as [`Exhausted`] and becomes an
//! `IncompleteReason::BudgetExhausted` at the point it happened, never a panic.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Which resource ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BudgetKind {
    /// Abstract work units (tokens scanned, objects visited, ...).
    Work,
    /// Bytes produced by stream decoding.
    DecodedBytes,
    /// Bytes retained at the same time.
    RetainedBytes,
}

/// A budget was exhausted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exhausted {
    pub kind: BudgetKind,
}

/// Limits for one validation run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    pub work: u64,
    pub decoded_bytes: u64,
    pub retained_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            work: 256 * 1024 * 1024,
            decoded_bytes: 512 * 1024 * 1024,
            retained_bytes: 512 * 1024 * 1024,
        }
    }
}

impl Limits {
    /// Effectively unlimited. For tests and trusted input only.
    pub const fn unlimited() -> Self {
        Self {
            work: u64::MAX,
            decoded_bytes: u64::MAX,
            retained_bytes: usize::MAX,
        }
    }

    pub const fn with_work(mut self, work: u64) -> Self {
        self.work = work;
        self
    }

    pub const fn with_decoded_bytes(mut self, bytes: u64) -> Self {
        self.decoded_bytes = bytes;
        self
    }

    pub const fn with_retained_bytes(mut self, bytes: usize) -> Self {
        self.retained_bytes = bytes;
        self
    }
}

/// Monotonic work counters for one validation run.
#[derive(Debug, Clone)]
pub struct WorkBudget {
    limits: Limits,
    work: u64,
    decoded_bytes: u64,
    retained: RetainedBudget,
}

impl WorkBudget {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            work: 0,
            decoded_bytes: 0,
            retained: RetainedBudget::new(limits.retained_bytes),
        }
    }

    pub fn unlimited() -> Self {
        Self::new(Limits::unlimited())
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Charges `amount` of a monotonic resource. On failure nothing is charged.
    pub fn charge(&mut self, kind: BudgetKind, amount: u64) -> Result<(), Exhausted> {
        let (used, limit) = match kind {
            BudgetKind::Work => (&mut self.work, self.limits.work),
            BudgetKind::DecodedBytes => (&mut self.decoded_bytes, self.limits.decoded_bytes),
            BudgetKind::RetainedBytes => {
                // Retained bytes are reserved, not charged; see `retain`.
                return Err(Exhausted { kind });
            }
        };
        match used.checked_add(amount) {
            Some(next) if next <= limit => {
                *used = next;
                Ok(())
            }
            _ => Err(Exhausted { kind }),
        }
    }

    /// Remaining amount of a monotonic resource.
    pub fn remaining(&self, kind: BudgetKind) -> u64 {
        match kind {
            BudgetKind::Work => self.limits.work - self.work,
            BudgetKind::DecodedBytes => self.limits.decoded_bytes - self.decoded_bytes,
            BudgetKind::RetainedBytes => {
                (self
                    .limits
                    .retained_bytes
                    .saturating_sub(self.retained.used())) as u64
            }
        }
    }

    /// Reserves retained bytes; they are released when the charge is dropped.
    pub fn retain(&self, bytes: usize) -> Result<RetainedCharge, Exhausted> {
        self.retained.reserve(bytes).ok_or(Exhausted {
            kind: BudgetKind::RetainedBytes,
        })
    }

    pub fn retained(&self) -> &RetainedBudget {
        &self.retained
    }
}

#[derive(Debug)]
struct State {
    limit: usize,
    used: AtomicUsize,
    peak: AtomicUsize,
}

/// A shared cap on simultaneously retained bytes. Cloning shares the cap.
#[derive(Debug, Clone)]
pub struct RetainedBudget {
    state: Arc<State>,
}

/// Bytes reserved from a [`RetainedBudget`]; released on drop.
#[derive(Debug)]
pub struct RetainedCharge {
    state: Arc<State>,
    bytes: usize,
}

impl RetainedBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            state: Arc::new(State {
                limit,
                used: AtomicUsize::new(0),
                peak: AtomicUsize::new(0),
            }),
        }
    }

    pub fn reserve(&self, bytes: usize) -> Option<RetainedCharge> {
        if !reserve_amount(&self.state, bytes) {
            return None;
        }
        Some(RetainedCharge {
            state: Arc::clone(&self.state),
            bytes,
        })
    }

    /// Whether `charge` was reserved from this budget.
    pub fn owns(&self, charge: &RetainedCharge) -> bool {
        Arc::ptr_eq(&self.state, &charge.state)
    }

    pub fn used(&self) -> usize {
        self.state.used.load(Ordering::Acquire)
    }

    pub fn peak(&self) -> usize {
        self.state.peak.load(Ordering::Acquire)
    }
}

fn reserve_amount(state: &State, bytes: usize) -> bool {
    let mut used = state.used.load(Ordering::Relaxed);
    loop {
        let Some(next) = used.checked_add(bytes) else {
            return false;
        };
        if next > state.limit {
            return false;
        }
        match state
            .used
            .compare_exchange_weak(used, next, Ordering::AcqRel, Ordering::Relaxed)
        {
            Ok(_) => {
                state.peak.fetch_max(next, Ordering::AcqRel);
                return true;
            }
            Err(actual) => used = actual,
        }
    }
}

impl RetainedCharge {
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Grows the charge by `bytes`. On failure the charge is unchanged.
    pub fn grow(&mut self, bytes: usize) -> bool {
        let Some(next) = self.bytes.checked_add(bytes) else {
            return false;
        };
        if !reserve_amount(&self.state, bytes) {
            return false;
        }
        self.bytes = next;
        true
    }

    /// Resizes the charge to exactly `bytes`. Shrinking always succeeds.
    pub fn resize(&mut self, bytes: usize) -> bool {
        if bytes >= self.bytes {
            return self.grow(bytes - self.bytes);
        }
        let released = self.bytes - bytes;
        self.bytes = bytes;
        self.state.used.fetch_sub(released, Ordering::AcqRel);
        true
    }
}

impl Drop for RetainedCharge {
    fn drop(&mut self) {
        self.state.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_charges_are_exact_at_the_limit_and_atomic_on_failure() {
        let mut budget = WorkBudget::new(Limits::unlimited().with_work(10));
        assert!(budget.charge(BudgetKind::Work, 10).is_ok());
        assert_eq!(budget.remaining(BudgetKind::Work), 0);
        assert_eq!(
            budget.charge(BudgetKind::Work, 1),
            Err(Exhausted {
                kind: BudgetKind::Work
            })
        );
        assert_eq!(budget.remaining(BudgetKind::Work), 0);
    }

    #[test]
    fn work_charges_reject_overflow_without_changing_state() {
        let mut budget = WorkBudget::unlimited();
        budget.charge(BudgetKind::DecodedBytes, 5).unwrap();
        assert!(budget.charge(BudgetKind::DecodedBytes, u64::MAX).is_err());
        assert_eq!(budget.remaining(BudgetKind::DecodedBytes), u64::MAX - 5);
    }

    #[test]
    fn retained_bytes_cannot_be_charged_monotonically() {
        let mut budget = WorkBudget::unlimited();
        assert!(budget.charge(BudgetKind::RetainedBytes, 1).is_err());
    }

    #[test]
    fn retained_charges_release_on_drop_and_track_peak() {
        let budget = WorkBudget::new(Limits::unlimited().with_retained_bytes(10));
        let first = budget.retain(6).unwrap();
        assert!(budget.retain(5).is_err());
        let second = budget.retain(4).unwrap();
        assert_eq!(budget.retained().used(), 10);
        drop(first);
        assert_eq!(budget.retained().used(), 4);
        assert_eq!(budget.retained().peak(), 10);
        assert!(budget.retained().owns(&second));
        assert!(!RetainedBudget::new(10).owns(&second));
    }

    #[test]
    fn retained_charges_grow_and_shrink_within_the_cap() {
        let budget = RetainedBudget::new(10);
        let mut charge = budget.reserve(3).unwrap();
        assert!(charge.grow(7));
        assert!(!charge.grow(1));
        assert_eq!(charge.bytes(), 10);
        assert!(charge.resize(2));
        assert_eq!(budget.used(), 2);
        assert!(charge.resize(10));
        assert!(!charge.resize(11));
        assert!(!charge.grow(usize::MAX));
        assert_eq!(budget.used(), 10);
        drop(charge);
        assert_eq!(budget.used(), 0);
    }
}
