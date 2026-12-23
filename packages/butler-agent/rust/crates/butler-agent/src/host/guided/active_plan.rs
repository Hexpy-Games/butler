//! Concrete native Project Ledger reader to BTCC active-Plan projection.

use butler_ledger::project_ledger::{PlanRecordRead, ProjectLedger, ProjectLedgerReadError};
use butler_turn::btcc::{ProjectLedgerPlan, ProjectLedgerPlanInput, accepted_project_plan};

#[derive(Clone)]
pub(crate) struct AcceptedPlanProducer {
    ledger: ProjectLedger,
}

impl AcceptedPlanProducer {
    pub(crate) fn from_ledger(ledger: ProjectLedger) -> Self {
        Self { ledger }
    }

    pub(crate) async fn read_accepted(
        &self,
        workspace_path: String,
        app_project_id: String,
        original_plan_id: String,
    ) -> Result<Option<ProjectLedgerPlan>, ProjectLedgerReadError> {
        let expected = original_plan_id.clone();
        let show = match self
            .ledger
            .show_plan_record(PlanRecordRead {
                workspace_path,
                app_project_id,
                plan_id: original_plan_id,
            })
            .await
        {
            Ok(show) => show,
            Err(ProjectLedgerReadError::RecordShow { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(accepted_project_plan(
            &ProjectLedgerPlanInput {
                id: show.id,
                title: show.title,
                status: show.status,
                body: show.body,
                path: show.path,
            },
            &expected,
        ))
    }

    pub(crate) async fn close(&self) {
        self.ledger.close().await;
    }
}
