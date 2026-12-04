use super::*;

impl AppMessageFileStorage for Materializer {
    fn remove_original(&self, _: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn replace_browser_still(
        &self,
        _: crate::gateway::AppMessageFileSnapshot,
        _: bytes::Bytes,
        _: String,
    ) -> ApplicationFuture<MaterializedResponderFile> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn write_upload(&self, _: AppFileWrite) -> ApplicationFuture<MaterializedResponderFile> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn prepare_uploaded(&self, _: AppMessageFileSnapshot) -> ApplicationFuture<()> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn open_original(&self, _: AppMessageFileSnapshot) -> ApplicationFuture<(std::fs::File, u64)> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
}
