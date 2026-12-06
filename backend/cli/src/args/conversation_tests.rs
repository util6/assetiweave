use clap::Parser;

use crate::args::{CliArgs, Commands};

use super::ConversationCommands;

#[test]
fn parses_conversation_search_semantic_roles_kinds_and_include_answers() {
    let parsed = CliArgs::try_parse_from([
        "aiwc",
        "conversation",
        "search",
        "--query",
        "migration",
        "--kinds",
        "antigravity.mcp",
        "--semantic-roles",
        "file-change",
        "--semantic-roles",
        "reasoning",
        "--include-answers",
        "false",
    ])
    .expect("parse conversation search flags");

    let Some(Commands::Conversation(conv)) = parsed.command else {
        panic!("expected conversation command");
    };
    let ConversationCommands::Search(search) = conv.command else {
        panic!("expected search subcommand");
    };

    assert_eq!(search.query.as_deref(), Some("migration"));
    assert_eq!(search.kinds, vec!["antigravity.mcp".to_string()]);
    assert_eq!(
        search.semantic_roles,
        vec!["file-change".to_string(), "reasoning".to_string()]
    );
    assert_eq!(search.include_answers, Some(false));
}
