pub(super) const ORGANIZER_SKILL_DIR: &str = "assetiweave-conversation-organizer";
pub(super) const ORGANIZER_SKILL: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-conversation-organizer/SKILL.md"
);
pub(super) const ORGANIZER_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-conversation-organizer/assetiweave.skill.json"
);
pub(super) const RECALL_SKILL: &[u8] =
    include_bytes!("../../../../../builtin-assets/skills/assetiweave-conversation-recall/SKILL.md");
pub(super) const RECALL_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-conversation-recall/assetiweave.skill.json"
);
pub(super) const WEB_REPAIR_SKILL: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-web-conversation-repair/SKILL.md"
);
pub(super) const WEB_REPAIR_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-web-conversation-repair/assetiweave.skill.json"
);
pub(super) const MEMORY_SKILL: &[u8] =
    include_bytes!("../../../../../builtin-assets/skills/assetiweave-memory/SKILL.md");
pub(super) const MEMORY_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-memory/assetiweave.skill.json"
);
pub(super) const MEMORY_RECALL_SCRIPT: &[u8] =
    include_bytes!("../../../../../builtin-assets/skills/assetiweave-memory/scripts/recall.py");
pub(super) const MEMORY_GENERATION_SKILL: &[u8] =
    include_bytes!("../../../../../builtin-assets/skills/assetiweave-memory-generation/SKILL.md");
pub(super) const MEMORY_GENERATION_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-memory-generation/assetiweave.skill.json"
);
pub(super) const ACCOUNT_ASSETS_SKILL: &[u8] =
    include_bytes!("../../../../../builtin-assets/skills/assetiweave-account-assets/SKILL.md");
pub(super) const ACCOUNT_ASSETS_MANIFEST: &[u8] = include_bytes!(
    "../../../../../builtin-assets/skills/assetiweave-account-assets/assetiweave.skill.json"
);

pub(super) struct EmbeddedFile {
    pub(super) relative_path: &'static str,
    pub(super) contents: &'static [u8],
    pub(super) executable: bool,
}

pub(super) const EMBEDDED_FILES: &[EmbeddedFile] = &[
    EmbeddedFile {
        relative_path: "assetiweave-conversation-organizer/SKILL.md",
        contents: ORGANIZER_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-conversation-organizer/assetiweave.skill.json",
        contents: ORGANIZER_MANIFEST,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-conversation-recall/SKILL.md",
        contents: RECALL_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-conversation-recall/assetiweave.skill.json",
        contents: RECALL_MANIFEST,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-web-conversation-repair/SKILL.md",
        contents: WEB_REPAIR_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-web-conversation-repair/assetiweave.skill.json",
        contents: WEB_REPAIR_MANIFEST,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-memory/SKILL.md",
        contents: MEMORY_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-memory/assetiweave.skill.json",
        contents: MEMORY_MANIFEST,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-memory/scripts/recall.py",
        contents: MEMORY_RECALL_SCRIPT,
        executable: true,
    },
    EmbeddedFile {
        relative_path: "assetiweave-memory-generation/SKILL.md",
        contents: MEMORY_GENERATION_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-memory-generation/assetiweave.skill.json",
        contents: MEMORY_GENERATION_MANIFEST,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-account-assets/SKILL.md",
        contents: ACCOUNT_ASSETS_SKILL,
        executable: false,
    },
    EmbeddedFile {
        relative_path: "assetiweave-account-assets/assetiweave.skill.json",
        contents: ACCOUNT_ASSETS_MANIFEST,
        executable: false,
    },
];
