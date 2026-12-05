use std::sync::Arc;

/// Called from worker threads when new results are ready (the GUI passes `ctx.request_repaint`).
pub type Waker = Arc<dyn Fn() + Send + Sync>;
