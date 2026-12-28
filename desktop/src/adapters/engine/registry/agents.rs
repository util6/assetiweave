//! Engine 命令注册表：Agents 领域

use super::types::*;

pub(super) const COMMANDS: &[CommandSpec] = &[
    command!(
        "prompt.optimization.run",
        "prompt.optimization.run",
        "Optimize a prompt through the configured AI Agent",
        Write,
        Friendly,
        false,
        asset_service::ai_orchestration::PromptOptimizationInput,
        ServiceAsync => |service, params| service.ai_orchestration().run_prompt_optimization(params).await,
        &[
            param!("text", "Original prompt text to optimize", ["prompt"]),
            param!("customInstructions", "Optional user instruction override", ["custom_instructions"]),
            param!("context", "Optional extra context")
        ],
        None
    ),
    command!(
        "prompt.optimization.availability",
        "prompt.optimization.availability",
        "Check the Agent assigned to prompt optimization",
        Read,
        Friendly,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.ai_orchestration().check_slot_availability(agent_contracts::AiBusinessSlot::PromptOptimization).await,
        &[],
        None
    ),
    command!(
        "list_agent_catalog",
        "agent.catalog.list",
        "List built-in Agent runtime definitions",
        Read,
        App,
        false,
        NoParams,
        Service => |service, _params| service.list_agent_catalog(),
        &[],
        None
    ),
    command!(
        "check_agent_connection",
        "agent.connection.check",
        "Check Agent installation or ACP connection",
        Read,
        App,
        false,
        asset_service::agents::AgentConnectionCheckRequest,
        ServiceAsync => |service, params| service.check_agent_connection(params).await,
        &[
            param!("agent_id", "Registered Agent identifier", ["agentId"]),
            param!("mode", "Probe mode: installation or connection")
        ],
        None
    ),
    command!(
        "list_agent_models",
        "agent.models.list",
        "Load selectable models advertised by an Agent ACP session",
        Read,
        App,
        false,
        asset_service::agents::AgentModelsRequest,
        ServiceAsync => |service, params| service.list_agent_models(params).await,
        &[
            param!("agent_id", "Registered Agent identifier", ["agentId"])
        ],
        None
    ),
    command!(
        "cancel_agent_model_probe",
        "agent.models.probe.cancel",
        "Cancel an in-flight Agent ACP model probe",
        Write,
        App,
        false,
        AgentToggleParams,
        ServiceAsync => |service, params| service.cancel_agent_model_probe(params.agent_id).await,
        &[param!("agentId", "Registered Agent identifier", ["agent_id"])],
        None
    ),
    command!(
        "optimize_prompt",
        "prompt.optimization.run",
        "Optimize a prompt through the configured AI Agent",
        Write,
        App,
        false,
        asset_service::ai_orchestration::PromptOptimizationInput,
        ServiceAsync => |service, params| service.ai_orchestration().run_prompt_optimization(params).await,
        &[
            param!("text", "Original prompt text to optimize", ["prompt"]),
            param!("customInstructions", "Optional user instruction override", ["custom_instructions"]),
            param!("context", "Optional extra context")
        ],
        None
    ),
    command!(
        "check_prompt_optimization_availability",
        "prompt.optimization.availability",
        "Check the Agent assigned to prompt optimization",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.ai_orchestration().check_slot_availability(agent_contracts::AiBusinessSlot::PromptOptimization).await,
        &[],
        None
    ),
    command!(
        "list_ai_business_bindings",
        "agent.business.bindings.list",
        "Read the four AI business binding slots with their capability gates and candidates",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.ai_business_bindings().await,
        &[],
        None
    ),
    command!(
        "ai.runs.list",
        "ai.runs.list",
        "List recorded AI orchestration runs in newest-first order",
        Read,
        Friendly,
        false,
        asset_service::ai_orchestration::RunListParams,
        ServiceAsync => |service, params| service.ai_orchestration().list_runs(params).await,
        &[
            param!("capabilityId", "Filter runs by capability identifier", ["capability_id"]),
            param!("status", "Filter runs by status (queued, running, awaiting_gate, succeeded, failed, cancelled)"),
            param!("limit", "Maximum number of runs to return"),
            param!("offset", "Pagination offset")
        ],
        None
    ),
    command!(
        "ai.runs.get",
        "ai.runs.get",
        "Read one AI orchestration run with its tasks, attempts, and gates",
        Read,
        Friendly,
        false,
        asset_service::ai_orchestration::RunIdParams,
        ServiceAsync => |service, params| service.ai_orchestration().get_run(params).await,
        &[param!("runId", "Orchestration run identifier", ["run_id"])],
        None
    ),
    command!(
        "ai.runs.cancel",
        "ai.runs.cancel",
        "Cancel an active AI orchestration run (idempotent)",
        Write,
        Friendly,
        false,
        asset_service::ai_orchestration::RunIdParams,
        ServiceAsync => |service, params| service.ai_orchestration().cancel_run(params).await,
        &[param!("runId", "Orchestration run identifier", ["run_id"])],
        None
    ),
    command!(
        "ai.gate.list",
        "ai.gate.list",
        "List AI orchestration approval gates",
        Read,
        Friendly,
        false,
        asset_service::ai_orchestration::GateListParams,
        ServiceAsync => |service, params| service.ai_orchestration().list_gates(params).await,
        &[
            param!("runId", "Filter gates by run identifier", ["run_id"]),
            param!("status", "Filter gates by status (pending, approved, rejected, expired)"),
            param!("limit", "Maximum number of gates to return")
        ],
        None
    ),
    command!(
        "ai.gate.decide",
        "ai.gate.decide",
        "Approve or reject a pending AI orchestration approval gate (idempotent)",
        Write,
        Friendly,
        false,
        asset_service::ai_orchestration::GateDecideParams,
        ServiceAsync => |service, params| service.ai_orchestration().decide_gate(params).await,
        &[
            param!("gateId", "Orchestration gate identifier", ["gate_id"]),
            param!("decision", "Gate decision: approve or reject"),
            param!("note", "Optional decision note")
        ],
        None
    ),
    command!(
        "list_orchestration_runs",
        "ai.runs.list",
        "List recorded AI orchestration runs in newest-first order",
        Read,
        App,
        false,
        asset_service::ai_orchestration::RunListParams,
        ServiceAsync => |service, params| service.ai_orchestration().list_runs(params).await,
        &[
            param!("capabilityId", "Filter runs by capability identifier", ["capability_id"]),
            param!("status", "Filter runs by status"),
            param!("limit", "Maximum number of runs to return"),
            param!("offset", "Pagination offset")
        ],
        None
    ),
    command!(
        "get_orchestration_run",
        "ai.runs.get",
        "Read one AI orchestration run with its tasks, attempts, and gates",
        Read,
        App,
        false,
        asset_service::ai_orchestration::RunIdParams,
        ServiceAsync => |service, params| service.ai_orchestration().get_run(params).await,
        &[param!("runId", "Orchestration run identifier", ["run_id"])],
        None
    ),
    command!(
        "cancel_orchestration_run",
        "ai.runs.cancel",
        "Cancel an active AI orchestration run (idempotent)",
        Write,
        App,
        false,
        asset_service::ai_orchestration::RunIdParams,
        ServiceAsync => |service, params| service.ai_orchestration().cancel_run(params).await,
        &[param!("runId", "Orchestration run identifier", ["run_id"])],
        None
    ),
    command!(
        "list_orchestration_gates",
        "ai.gate.list",
        "List AI orchestration approval gates",
        Read,
        App,
        false,
        asset_service::ai_orchestration::GateListParams,
        ServiceAsync => |service, params| service.ai_orchestration().list_gates(params).await,
        &[
            param!("runId", "Filter gates by run identifier", ["run_id"]),
            param!("status", "Filter gates by status"),
            param!("limit", "Maximum number of gates to return")
        ],
        None
    ),
    command!(
        "decide_orchestration_gate",
        "ai.gate.decide",
        "Approve or reject a pending AI orchestration approval gate (idempotent)",
        Write,
        App,
        false,
        asset_service::ai_orchestration::GateDecideParams,
        ServiceAsync => |service, params| service.ai_orchestration().decide_gate(params).await,
        &[
            param!("gateId", "Orchestration gate identifier", ["gate_id"]),
            param!("decision", "Gate decision: approve or reject"),
            param!("note", "Optional decision note")
        ],
        None
    ),
];
