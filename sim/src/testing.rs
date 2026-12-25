//! What the tests share.

use std::sync::{Arc, LazyLock};

use antikythera_core::card::CardPool;

/// The built-in card pool, compiled once for the whole test run. Compiling
/// it costs far more than what most tests then do with it.
pub fn pool() -> Arc<CardPool> {
    static POOL: LazyLock<Arc<CardPool>> = LazyLock::new(|| Arc::new(antikythera_dsl::builtin_pool()));
    POOL.clone()
}
