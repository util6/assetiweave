use crate::params::{
    ConversationBlockGetParams, ConversationBlockListParams,
    ConversationPartTranslationUpdateParams, ConversationTurnGetParams, ConversationTurnListParams,
};
use asset_core::contracts::{AppError, AppResult};

use super::*;
use crate::service::ConversationsService;
impl ConversationsService {
    pub async fn list_conversation_turns(
        &self,
        params: ConversationTurnListParams,
    ) -> AppResult<Vec<crate::model::ConversationTurnDetail>> {
        let pool = self.kernel.read_pool();
        let session_id =
            crate::storage::resolve_conversation_session_id_prefix_sqlx(pool, &params.session_id)
                .await?;
        let mut turns = crate::storage::list_conversation_turn_details_sqlx(
            pool,
            &session_id,
            params.query.as_deref(),
            params.limit.unwrap_or(100).clamp(1, 500),
            params.offset.unwrap_or(0),
        )
        .await
        .map_err(AppError::external)?;
        crate::records::skill_mentions::hydrate_turn_details_skill_mentions(
            pool,
            self.tracked_skills.as_ref(),
            &session_id,
            &mut turns,
        )
        .await?;
        Ok(turns)
    }

    pub async fn get_conversation_turn(
        &self,
        params: ConversationTurnGetParams,
    ) -> AppResult<crate::model::ConversationTurnDetail> {
        let pool = self.kernel.read_pool();
        let turn_id =
            crate::storage::resolve_conversation_turn_id_prefix_sqlx(pool, &params.turn_id).await?;
        let mut detail = crate::storage::load_conversation_turn_detail_sqlx(pool, &turn_id)
            .await
            .map_err(AppError::external)?;
        let session_id = detail.turn.session_id.clone();
        crate::records::skill_mentions::hydrate_turn_details_skill_mentions(
            pool,
            self.tracked_skills.as_ref(),
            &session_id,
            std::slice::from_mut(&mut detail),
        )
        .await?;
        Ok(detail)
    }

    pub async fn list_conversation_blocks(
        &self,
        params: ConversationBlockListParams,
    ) -> AppResult<Vec<crate::model::ConversationBlockLocator>> {
        let record_kind = conversation_record_kind_from_locator(&params.turn_id)?;
        crate::storage::list_conversation_block_locators_sqlx(
            self.kernel.read_pool(),
            record_kind,
            &params.turn_id,
        )
        .await
        .map_err(AppError::external)
    }

    pub async fn get_conversation_block(
        &self,
        params: ConversationBlockGetParams,
    ) -> AppResult<crate::model::ConversationBlockDetail> {
        let record_kind = match conversation_record_kind_from_locator(&params.block_id) {
            Ok(kind) => kind,
            Err(_) => {
                let pool = self.kernel.read_pool();
                let raw_part_id =
                    crate::storage::conversation_part_id_for_block_id(&params.block_id);
                match crate::storage::resolve_any_id_to_session_id_sqlx(pool, raw_part_id).await {
                    Ok((kind, _)) => kind,
                    Err(e @ asset_core::db::StoreError::AmbiguousId { .. }) => {
                        return Err(AppError::from(e));
                    }
                    Err(asset_core::db::StoreError::Conflict(e)) => {
                        return Err(asset_core::contracts::AppError::Conflict(e));
                    }
                    Err(_) => crate::model::ConversationRecordKind::Session,
                }
            }
        };
        crate::storage::load_conversation_block_detail_sqlx(
            self.kernel.read_pool(),
            record_kind,
            &params.block_id,
        )
        .await
        .map_err(AppError::from)
    }

    pub async fn update_conversation_part_translation(
        &self,
        params: ConversationPartTranslationUpdateParams,
    ) -> AppResult<()> {
        let part_id = params.part_id.trim();
        if part_id.is_empty() {
            return Err(AppError::Validation(
                "conversation part id is required".to_string(),
            ));
        }
        if params.translated_text.len() > 200_000 {
            return Err(AppError::Validation(
                "conversation part translation is too large".to_string(),
            ));
        }

        let (_, record_kind) = normalize_conversation_record_kind(params.record_kind.as_deref())?;
        let pool = self.kernel.pool();
        match record_kind {
            crate::model::ConversationRecordKind::Session => {
                let part_id =
                    crate::storage::resolve_conversation_part_id_prefix_sqlx(pool, &params.part_id)
                        .await?;
                Ok(crate::storage::update_conversation_part_translation_sqlx(
                    pool,
                    &part_id,
                    &params.translated_text,
                )
                .await?)
            }
            crate::model::ConversationRecordKind::Web => {
                let part_id =
                    crate::storage::resolve_web_record_part_id_prefix_sqlx(pool, &params.part_id)
                        .await?;
                Ok(crate::storage::update_web_record_part_translation_sqlx(
                    pool,
                    &part_id,
                    &params.translated_text,
                )
                .await?)
            }
        }
    }
}
