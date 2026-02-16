//! Budget management for LLM calls
//!
//! Tracks and constrains LLM usage across a pipeline run:
//! - total calls and tokens
//! - per-agent limits
//! - model tier switching (cheap for sweep, strong for verify)

use std::sync::atomic::{AtomicUsize, Ordering};

/// Global budget configuration for a pipeline run
#[derive(Debug, Clone)]
pub struct BudgetConfig {
    /// Maximum total LLM calls across the run
    pub max_calls: usize,
    /// Maximum total input+output tokens (estimated)
    pub max_tokens: usize,
    /// Default per-agent call limit (can be overridden in AgentSpec)
    pub max_per_agent_calls: usize,
    /// Model to use for cheap/sweep operations (triage overview)
    pub sweep_model: Option<String>,
    /// Model to use for expensive/deep operations (verification, PoC)
    pub deep_model: Option<String>,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self {
            max_calls: 50,
            max_tokens: 500_000,
            max_per_agent_calls: 10,
            sweep_model: None, // use provider default
            deep_model: None,  // use provider default
        }
    }
}

impl BudgetConfig {
    /// A conservative budget for testing or --mode fast
    pub fn minimal() -> Self {
        Self {
            max_calls: 5,
            max_tokens: 50_000,
            max_per_agent_calls: 3,
            ..Default::default()
        }
    }

    /// A generous budget for --mode deep
    pub fn deep() -> Self {
        Self {
            max_calls: 100,
            max_tokens: 1_000_000,
            max_per_agent_calls: 20,
            ..Default::default()
        }
    }
}

/// Tracks resource usage across a pipeline run.
///
/// Thread-safe via atomics so multiple agents can share one budget.
pub struct BudgetManager {
    config: BudgetConfig,
    calls_used: AtomicUsize,
    tokens_used: AtomicUsize,
}

impl BudgetManager {
    pub fn new(config: BudgetConfig) -> Self {
        Self {
            config,
            calls_used: AtomicUsize::new(0),
            tokens_used: AtomicUsize::new(0),
        }
    }

    /// Get the budget configuration
    pub fn config(&self) -> &BudgetConfig {
        &self.config
    }

    /// Record a single LLM call with an estimated token count.
    /// Returns `Err` if the call would exceed the budget.
    pub fn record_call(&self, estimated_tokens: usize) -> Result<(), BudgetExhausted> {
        let prev_calls = self.calls_used.fetch_add(1, Ordering::SeqCst);
        if prev_calls + 1 > self.config.max_calls {
            self.calls_used.fetch_sub(1, Ordering::SeqCst);
            return Err(BudgetExhausted::Calls {
                used: prev_calls,
                max: self.config.max_calls,
            });
        }

        let prev_tokens = self
            .tokens_used
            .fetch_add(estimated_tokens, Ordering::SeqCst);
        if prev_tokens + estimated_tokens > self.config.max_tokens {
            // roll back
            self.calls_used.fetch_sub(1, Ordering::SeqCst);
            self.tokens_used
                .fetch_sub(estimated_tokens, Ordering::SeqCst);
            return Err(BudgetExhausted::Tokens {
                used: prev_tokens,
                max: self.config.max_tokens,
            });
        }

        Ok(())
    }

    /// Check whether a call is still possible without recording it.
    pub fn has_budget(&self) -> bool {
        self.calls_used.load(Ordering::SeqCst) < self.config.max_calls
            && self.tokens_used.load(Ordering::SeqCst) < self.config.max_tokens
    }

    pub fn calls_used(&self) -> usize {
        self.calls_used.load(Ordering::SeqCst)
    }

    pub fn tokens_used(&self) -> usize {
        self.tokens_used.load(Ordering::SeqCst)
    }

    pub fn calls_remaining(&self) -> usize {
        self.config.max_calls.saturating_sub(self.calls_used())
    }

    /// The model to use for sweep/cheap operations
    pub fn sweep_model(&self) -> Option<&str> {
        self.config.sweep_model.as_deref()
    }

    /// The model to use for deep/expensive operations
    pub fn deep_model(&self) -> Option<&str> {
        self.config.deep_model.as_deref()
    }
}

/// Error returned when budget is exhausted
#[derive(Debug, Clone)]
pub enum BudgetExhausted {
    Calls { used: usize, max: usize },
    Tokens { used: usize, max: usize },
}

impl std::fmt::Display for BudgetExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Calls { used, max } => write!(f, "LLM call budget exhausted ({}/{})", used, max),
            Self::Tokens { used, max } => write!(f, "Token budget exhausted ({}/{})", used, max),
        }
    }
}

impl std::error::Error for BudgetExhausted {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_budget_tracking() {
        let budget = BudgetManager::new(BudgetConfig {
            max_calls: 3,
            max_tokens: 1000,
            max_per_agent_calls: 10,
            ..Default::default()
        });

        assert!(budget.has_budget());
        assert!(budget.record_call(200).is_ok());
        assert!(budget.record_call(300).is_ok());
        assert_eq!(budget.calls_used(), 2);
        assert_eq!(budget.tokens_used(), 500);
        assert_eq!(budget.calls_remaining(), 1);

        assert!(budget.record_call(200).is_ok());
        // 4th call should fail (max 3)
        assert!(budget.record_call(100).is_err());
        assert_eq!(budget.calls_used(), 3);
    }

    #[test]
    fn test_token_budget() {
        let budget = BudgetManager::new(BudgetConfig {
            max_calls: 100,
            max_tokens: 500,
            max_per_agent_calls: 10,
            ..Default::default()
        });

        assert!(budget.record_call(400).is_ok());
        // This would exceed 500 tokens
        assert!(budget.record_call(200).is_err());
        // But a smaller one fits
        assert!(budget.record_call(100).is_ok());
    }
}
