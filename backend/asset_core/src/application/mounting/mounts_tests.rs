use super::*;
use crate::backend::application::AppError;

#[path = "mounts_test_support.rs"]
pub(super) mod test_support;

#[path = "mounts_e2e_tests.rs"]
mod e2e;

#[path = "skill_batch_tests.rs"]
mod skill_batch;

fn run_batch_items<T, BeforeItem, ApplyItem>(
    asset_ids: &[String],
    before_item: &mut BeforeItem,
    mut apply_item: ApplyItem,
) -> AppResult<(Vec<T>, Vec<BatchMountItemError>)>
where
    BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    ApplyItem: FnMut(&str) -> AppResult<T>,
{
    let total = asset_ids.len();
    let mut results = Vec::new();
    let mut errors = Vec::new();
    for (index, asset_id) in asset_ids.iter().enumerate() {
        before_item(index, total, asset_id)?;
        match apply_item(asset_id) {
            Ok(result) => results.push(result),
            Err(error) => errors.push(BatchMountItemError {
                asset_id: asset_id.clone(),
                message: error.to_string(),
            }),
        }
    }
    Ok((results, errors))
}

#[test]
fn batch_cancel_is_checked_before_the_next_item() {
    let asset_ids = vec![
        "asset-a".to_string(),
        "asset-b".to_string(),
        "asset-c".to_string(),
    ];
    let mut started = Vec::new();
    let result = run_batch_items(
        &asset_ids,
        &mut |index, _, _| {
            if index == 1 {
                return Err(AppError::Cancelled("batch cancelled".to_string()));
            }
            Ok(())
        },
        |asset_id| {
            started.push(asset_id.to_string());
            Ok::<_, AppError>(asset_id.to_string())
        },
    );

    match result {
        Err(AppError::Cancelled(message)) => {
            assert_eq!(message, "batch cancelled");
        }
        other => panic!("expected cancelled error, got {other:?}"),
    }
    assert_eq!(started, vec!["asset-a".to_string()]);
}
