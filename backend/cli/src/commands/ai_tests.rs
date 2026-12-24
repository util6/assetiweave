use std::io::Cursor;

use clap::CommandFactory;

use super::*;
use crate::args::CliArgs;

#[test]
fn parses_only_stateless_slots() {
    assert_eq!(
        parse_stateless_slot("external.inference").expect("external.inference"),
        AiBusinessSlot::ExternalInference
    );
    assert_eq!(
        parse_stateless_slot("translation.card").expect("translation.card"),
        AiBusinessSlot::TranslationCard
    );
    assert!(parse_stateless_slot("memory.recall").is_err());
    assert!(parse_stateless_slot("unknown.slot").is_err());
}

#[test]
fn resolves_prompt_from_flag_or_stdin_and_rejects_empty() {
    let mut empty = Cursor::new(b"");
    assert_eq!(
        resolve_prompt(Some("hello".to_string()), &mut empty).expect("flag"),
        "hello"
    );

    let mut piped = Cursor::new(b"from stdin\n");
    assert_eq!(
        resolve_prompt(None, &mut piped).expect("stdin"),
        "from stdin\n"
    );

    let mut blank = Cursor::new(b"   \n\t ");
    assert!(resolve_prompt(None, &mut blank).is_err());
    let mut empty_again = Cursor::new(b"");
    assert!(resolve_prompt(Some("   ".to_string()), &mut empty_again).is_err());
}

#[test]
fn ai_run_exposes_no_provider_model_or_protocol_flags() {
    let root = CliArgs::command();
    let ai = root.find_subcommand("ai").expect("ai subcommand");
    let run = ai.find_subcommand("run").expect("ai run subcommand");
    for forbidden in ["instance", "model", "protocol", "wire-api"] {
        assert!(
            run.get_arguments()
                .all(|arg| arg.get_long() != Some(forbidden)),
            "aiwc ai run must not expose --{forbidden}"
        );
    }
}
