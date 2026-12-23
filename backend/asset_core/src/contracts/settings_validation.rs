use crate::contracts::AppResult;
use serde_json::Value;

/// Settings key holding the four core AI business bindings (#407).
pub const AI_BUSINESS_BINDINGS_KEY: &str = "aiBusinessBindings";

pub fn validate_ai_business_bindings(settings: &Value) -> AppResult<()> {
    let Some(bindings) = settings
        .get(AI_BUSINESS_BINDINGS_KEY)
        .and_then(Value::as_object)
    else {
        return Ok(());
    };
    for (slot_id, value) in bindings {
        let Some(slot) = agent_contracts::AiBusinessSlot::parse(slot_id) else {
            return Err(crate::contracts::AppError::Validation(format!(
                "ai_binding_slot_unknown: {slot_id}"
            )));
        };
        let Some(object) = value.as_object() else {
            return Err(crate::contracts::AppError::Validation(format!(
                "ai_binding_invalid: {slot_id} must be an object"
            )));
        };
        let Some(instance_id) = object
            .get("providerInstanceId")
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            return Err(crate::contracts::AppError::Validation(format!(
                "ai_binding_invalid: {slot_id} providerInstanceId must be a string"
            )));
        };
        if !instance_id.is_empty()
            && agent_contracts::ProviderInstanceId::parse(instance_id).is_err()
        {
            return Err(crate::contracts::AppError::Validation(format!(
                "ai_binding_invalid: {} providerInstanceId is not a valid instance slug",
                slot.as_str()
            )));
        }
        if let Some(model) = object.get("modelId") {
            if !model.is_null() && !model.is_string() {
                return Err(crate::contracts::AppError::Validation(format!(
                    "ai_binding_invalid: {} modelId must be a string or null",
                    slot.as_str()
                )));
            }
        }
    }
    Ok(())
}
