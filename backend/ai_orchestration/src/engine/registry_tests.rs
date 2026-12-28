use super::*;
use crate::engine::contract::{CapabilityContract, OutputContract};
use crate::types::ExecutionShape;
use agent_contracts::AiBusinessSlot;
use async_trait::async_trait;

struct StubCapability {
    contract: CapabilityContract,
}

#[async_trait]
impl RegisteredCapability for StubCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({ "type": "object", "properties": { "text": { "type": "string" } } })
    }

    fn output_schema(&self) -> serde_json::Value {
        serde_json::json!({ "type": "object", "properties": { "result": { "type": "string" } } })
    }

    async fn run_json(
        &self,
        _ctx: &crate::engine::CapabilityExecContext,
        input: serde_json::Value,
    ) -> AppResult<serde_json::Value> {
        Ok(input)
    }
}

fn stub(id: &str) -> Arc<dyn RegisteredCapability> {
    Arc::new(StubCapability {
        contract: CapabilityContract {
            id: CapabilityId::parse(id).expect("valid id"),
            display_name: id.to_string(),
            description: format!("Stub {id}"),
            default_slot: AiBusinessSlot::PromptOptimization,
            shape: ExecutionShape::SingleShotTransform,
            tools: Vec::new(),
            guidance_version: "v1".to_string(),
            output_contract: OutputContract::json_schema(
                "stub_output",
                serde_json::json!({ "type": "object" }),
            ),
            max_repair_attempts: 1,
            requires_run_ledger: false,
        },
    })
}

#[test]
fn registry_lists_deterministically_exports_schema_and_rejects_duplicates() {
    let mut reg = CapabilityRegistry::new();
    assert!(reg.is_empty());

    reg.register(stub("session.title")).expect("register title");
    reg.register(stub("context.handoff"))
        .expect("register handoff");
    assert_eq!(reg.len(), 2);

    let dup = reg
        .register(stub("session.title"))
        .expect_err("duplicate rejected");
    assert_eq!(dup.code(), "conflict");

    let ids: Vec<String> = reg.list_summaries().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, vec!["context.handoff", "session.title"]);

    let schema = reg
        .schema_view(&CapabilityId::parse("session.title").expect("id"))
        .expect("schema");
    assert_eq!(schema.guidance_version, "v1");
    assert_eq!(schema.output_schema_name, "stub_output");
    assert_eq!(schema.input_schema["type"], "object");

    let missing = reg
        .schema_view(&CapabilityId::parse("does.not.exist").expect("id"))
        .expect_err("missing capability");
    assert_eq!(missing.code(), "not_found");
}
