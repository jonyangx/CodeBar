use clap::Parser;
use serde::Serialize;

/// Runtime configuration for the Codebar server.
#[derive(Debug, Clone, Parser, Serialize)]
#[command(
    name = "codebar",
    version,
    about = "Lightweight Rust web server for Claude CLI / Pi Agent CLI / Antigravity (AGY) hook monitoring & interaction"
)]
pub struct ServerConfig {
    /// Host address to bind (e.g., 0.0.0.0 or 127.0.0.1)
    #[arg(long, env = "CODEBAR_HOST", default_value = "0.0.0.0")]
    pub host: String,

    /// Port to listen on
    #[arg(short, long, env = "CODEBAR_PORT", default_value_t = 17527)]
    pub port: u16,

    /// Timeout in seconds when waiting for user confirmation on blocking events
    /// (AskUserQuestion, PermissionRequest, Elicitation). Default: 300s (5 minutes).
    #[arg(long, env = "CODEBAR_WAIT_TIMEOUT_SECS", default_value_t = 300)]
    pub wait_timeout_secs: u64,

    /// Seconds of inactivity before a session becomes dimmed (grayed out). Default: 300s (5 minutes).
    #[arg(long, env = "CODEBAR_DIM_AFTER_SECS", default_value_t = 300)]
    pub dim_after_secs: u64,

    /// Seconds of inactivity before a session is automatically removed. Default: 480s (8 minutes).
    #[arg(long, env = "CODEBAR_EXPIRE_AFTER_SECS", default_value_t = 480)]
    pub expire_after_secs: u64,

    /// Maximum number of events retained per session in memory.
    #[arg(long, env = "CODEBAR_MAX_EVENTS_PER_SESSION", default_value_t = 500)]
    pub max_events_per_session: usize,

    /// Background reaper tick interval in seconds.
    #[arg(long, env = "CODEBAR_REAPER_INTERVAL_SECS", default_value_t = 5)]
    pub reaper_interval_secs: u64,

    /// Maximum seconds to wait for in-flight requests to drain during graceful shutdown.
    #[arg(long, env = "CODEBAR_SHUTDOWN_TIMEOUT_SECS", default_value_t = 5)]
    pub shutdown_timeout_secs: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "0.0.0.0".to_string(),
            port: 17527,
            wait_timeout_secs: 300,
            dim_after_secs: 300,
            expire_after_secs: 480,
            max_events_per_session: 500,
            reaper_interval_secs: 5,
            shutdown_timeout_secs: 5,
        }
    }
}
