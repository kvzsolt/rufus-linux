//! D-Bus service implementation for the Ruffus helper.
//!
//! Exposes the helper's functionality over D-Bus using zbus.

use ruffus_core::protocol::*;
use ruffus_core::types::*;
use zbus::object_server::SignalContext;
use crate::executor::JobExecutor;

/// D-Bus service object for the Ruffus helper.
pub struct HelperService {
    executor: std::sync::Arc<tokio::sync::Mutex<JobExecutor>>,
}

impl HelperService {
    /// Create a new D-Bus helper service.
    pub fn new(executor: JobExecutor) -> Self {
        Self {
            executor: std::sync::Arc::new(tokio::sync::Mutex::new(executor)),
        }
    }
}

/// D-Bus interface implementation.
#[zbus::interface(name = "org.ruffus.Helper")]
impl HelperService {
    /// List all removable block devices.
    async fn list_removable_devices(&self) -> zbus::fdo::Result<String> {
        let executor = self.executor.lock().await;
        let devices = executor.list_devices().await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        serde_json::to_string(&devices)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    /// Execute a job plan.
    async fn execute_job(&self, plan_json: &str) -> zbus::fdo::Result<String> {
        let plan: JobPlan = serde_json::from_str(plan_json)
            .map_err(|e| zbus::fdo::Error::Failed(format!("Invalid plan: {}", e)))?;

        let mut executor = self.executor.lock().await;
        executor.execute_job(plan).await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;

        Ok("started".to_string())
    }

    /// Cancel the currently running job.
    async fn cancel_job(&self) -> zbus::fdo::Result<()> {
        let mut executor = self.executor.lock().await;
        executor.cancel_job().await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    /// Get the status of the currently running job.
    async fn get_job_status(&self) -> zbus::fdo::Result<String> {
        let executor = self.executor.lock().await;
        let status = executor.get_job_status().await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        serde_json::to_string(&status)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    /// Ping the helper to check if it's alive.
    async fn ping(&self) -> zbus::fdo::Result<String> {
        Ok("pong".to_string())
    }

    /// Signal: Job progress update.
    #[zbus(signal)]
    async fn job_progress(signal_ctxt: &SignalContext<'_>, progress: JobProgress) -> zbus::Result<()>;

    /// Signal: Job completed.
    #[zbus(signal)]
    async fn job_complete(signal_ctxt: &SignalContext<'_>, result: JobComplete) -> zbus::Result<()>;
}
