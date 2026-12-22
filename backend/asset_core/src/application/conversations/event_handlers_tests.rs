use super::*;

#[test]
fn built_in_consumers_declare_their_initial_position() {
    let search = SearchIndexAdvanceConsumer { database: None };
    assert_eq!(search.id(), "search.index_advance");
    assert_eq!(search.initial_position(), InitialPosition::GenesisZero);

}
