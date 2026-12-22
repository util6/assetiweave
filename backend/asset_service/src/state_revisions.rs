use crate::AppService;
use asset_core::application::AppResult;
use asset_core::application::StateRevisionsView;

impl AppService {
    /// Read all five domain revisions (#345 / T13, #438 / T05).
    ///
    /// One primary-key range read; missing domains read as `0`, never an error.
    /// This is the doorbell payload other processes poll — never a business
    /// table scan.
    pub async fn state_revisions(&self) -> AppResult<StateRevisionsView> {
        let snapshot = asset_core::store::load_state_revisions_sqlx(self.db.pool()).await?;
        Ok(StateRevisionsView {
            revisions: snapshot
                .entries()
                .map(|(domain, revision)| (domain.as_str().to_string(), revision))
                .collect(),
        })
    }
}

#[cfg(test)]
#[path = "state_revisions_tests.rs"]
mod tests;
