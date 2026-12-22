use super::*;
use crate::backend::application::conversations::service::ConversationsService;
use crate::backend::application::prelude::*;
impl ConversationsService {
    pub async fn list_conversation_turns(
        &self,
        params: ConversationTurnListParams,
    ) -> AppResult<Vec<crate::backend::domain::conversations::ConversationTurnDetail>> {
        let pool = self.kernel.read_pool();
        let session_id = crate::backend::store::resolve_conversation_session_id_prefix_sqlx(
            pool,
            &params.session_id,
        )
        .await?;
        crate::backend::store::list_conversation_turn_details_sqlx(
            pool,
            &session_id,
            params.query.as_deref(),
            params.limit.unwrap_or(100).clamp(1, 500),
            params.offset.unwrap_or(0),
        )
        .await
        .map_err(AppError::external)
    }

    pub async fn get_conversation_turn(
        &self,
        params: ConversationTurnGetParams,
    ) -> AppResult<crate::backend::domain::conversations::ConversationTurnDetail> {
        let pool = self.kernel.read_pool();
        let turn_id =
            crate::backend::store::resolve_conversation_turn_id_prefix_sqlx(pool, &params.turn_id)
                .await?;
        crate::backend::store::load_conversation_turn_detail_sqlx(pool, &turn_id)
            .await
            .map_err(AppError::external)
    }

    pub async fn list_conversation_blocks(
        &self,
        params: ConversationBlockListParams,
    ) -> AppResult<Vec<crate::backend::domain::conversations::ConversationBlockLocator>> {
        let record_kind = conversation_record_kind_from_locator(&params.turn_id)?;
        crate::backend::store::list_conversation_block_locators_sqlx(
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
    ) -> AppResult<crate::backend::domain::conversations::ConversationBlockDetail> {
        let record_kind = match conversation_record_kind_from_locator(&params.block_id) {
            Ok(kind) => kind,
            Err(_) => {
                let pool = self.kernel.read_pool();
                let raw_part_id =
                    crate::backend::store::conversation_part_id_for_block_id(&params.block_id);
                match crate::backend::store::resolve_any_id_to_session_id_sqlx(pool, raw_part_id)
                    .await
                {
                    Ok((kind, _)) => kind,
                    Err(e @ crate::backend::store::StoreError::AmbiguousId { .. }) => {
                        return Err(AppError::from(e));
                    }
                    Err(crate::backend::store::StoreError::Conflict(e)) => {
                        return Err(crate::backend::application::AppError::Conflict(e));
                    }
                    Err(_) => {
                        crate::backend::domain::conversations::ConversationRecordKind::Session
                    }
                }
            }
        };
        crate::backend::store::load_conversation_block_detail_sqlx(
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
            crate::backend::domain::conversations::ConversationRecordKind::Session => {
                let part_id = crate::backend::store::resolve_conversation_part_id_prefix_sqlx(
                    pool,
                    &params.part_id,
                )
                .await?;
                Ok(
                    crate::backend::store::update_conversation_part_translation_sqlx(
                        pool,
                        &part_id,
                        &params.translated_text,
                    )
                    .await?,
                )
            }
            crate::backend::domain::conversations::ConversationRecordKind::Web => {
                let part_id = crate::backend::store::resolve_web_record_part_id_prefix_sqlx(
                    pool,
                    &params.part_id,
                )
                .await?;
                Ok(
                    crate::backend::store::update_web_record_part_translation_sqlx(
                        pool,
                        &part_id,
                        &params.translated_text,
                    )
                    .await?,
                )
            }
        }
    }
}
