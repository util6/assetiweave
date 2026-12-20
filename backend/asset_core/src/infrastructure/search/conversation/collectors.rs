//! Zero-`.store` Tantivy FAST-field collectors for facet counts and session IDs (#490).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use tantivy::{
    collector::{Collector, SegmentCollector},
    columnar::StrColumn,
    DocId, Score, SegmentOrdinal, SegmentReader,
};

#[derive(Default)]
pub(super) struct CardFacetCounts {
    pub(super) content_type_counts: BTreeMap<String, usize>,
    pub(super) semantic_role_counts: BTreeMap<String, usize>,
}

pub(super) struct CardFacetCollector;

impl Collector for CardFacetCollector {
    type Fruit = CardFacetCounts;
    type Child = CardFacetSegmentCollector;

    fn for_segment(
        &self,
        _segment_local_id: SegmentOrdinal,
        segment: &SegmentReader,
    ) -> tantivy::Result<Self::Child> {
        let card_kind_col = segment.fast_fields().str("card_kind")?;
        let semantic_role_col = segment.fast_fields().str("semantic_role")?;
        Ok(CardFacetSegmentCollector {
            card_kind_col,
            semantic_role_col,
            card_kind_ords: HashMap::new(),
            semantic_role_ords: HashMap::new(),
        })
    }

    fn requires_scoring(&self) -> bool {
        false
    }

    fn merge_fruits(&self, segment_fruits: Vec<Self::Fruit>) -> tantivy::Result<Self::Fruit> {
        let mut merged = CardFacetCounts::default();
        for fruit in segment_fruits {
            for (k, v) in fruit.content_type_counts {
                *merged.content_type_counts.entry(k).or_default() += v;
            }
            for (k, v) in fruit.semantic_role_counts {
                *merged.semantic_role_counts.entry(k).or_default() += v;
            }
        }
        Ok(merged)
    }
}

pub(super) struct CardFacetSegmentCollector {
    card_kind_col: Option<StrColumn>,
    semantic_role_col: Option<StrColumn>,
    card_kind_ords: HashMap<u64, usize>,
    semantic_role_ords: HashMap<u64, usize>,
}

impl SegmentCollector for CardFacetSegmentCollector {
    type Fruit = CardFacetCounts;

    fn collect(&mut self, doc: DocId, _score: Score) {
        if let Some(ref col) = self.card_kind_col {
            for ord in col.term_ords(doc) {
                *self.card_kind_ords.entry(ord).or_default() += 1;
            }
        }
        if let Some(ref col) = self.semantic_role_col {
            for ord in col.term_ords(doc) {
                *self.semantic_role_ords.entry(ord).or_default() += 1;
            }
        }
    }

    fn harvest(self) -> Self::Fruit {
        let mut out = CardFacetCounts::default();
        let mut buf = String::new();
        if let Some(col) = self.card_kind_col {
            for (ord, count) in self.card_kind_ords {
                buf.clear();
                if col.ord_to_str(ord, &mut buf).unwrap_or(false) {
                    *out.content_type_counts.entry(buf.clone()).or_default() += count;
                }
            }
        }
        if let Some(col) = self.semantic_role_col {
            for (ord, count) in self.semantic_role_ords {
                buf.clear();
                if col.ord_to_str(ord, &mut buf).unwrap_or(false) && !buf.is_empty() {
                    *out.semantic_role_counts.entry(buf.clone()).or_default() += count;
                }
            }
        }
        out
    }
}

pub(super) struct SessionIdCollector {
    pub(super) aggregate_to_parent: bool,
}

impl Collector for SessionIdCollector {
    type Fruit = BTreeSet<String>;
    type Child = SessionIdSegmentCollector;

    fn for_segment(
        &self,
        _segment_local_id: SegmentOrdinal,
        segment: &SegmentReader,
    ) -> tantivy::Result<Self::Child> {
        let session_id_col = segment.fast_fields().str("session_id")?;
        let (parent_session_id_col, parent_empty_ord) = if self.aggregate_to_parent {
            let col = segment.fast_fields().str("parent_session_id")?;
            // Dictionary ordinals are sorted lexicographically, so "" (if present) is ord 0.
            let empty_ord = if let Some(c) = col.as_ref() {
                if c.num_terms() > 0 {
                    let mut probe = String::new();
                    if c.ord_to_str(0, &mut probe)? && probe.is_empty() {
                        Some(0)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            (col, empty_ord)
        } else {
            (None, None)
        };
        Ok(SessionIdSegmentCollector {
            aggregate_to_parent: self.aggregate_to_parent,
            session_id_col,
            parent_session_id_col,
            parent_empty_ord,
            session_ords: HashSet::new(),
            parent_ords: HashSet::new(),
        })
    }

    fn requires_scoring(&self) -> bool {
        false
    }

    fn merge_fruits(&self, segment_fruits: Vec<Self::Fruit>) -> tantivy::Result<Self::Fruit> {
        let mut merged = BTreeSet::new();
        for fruit in segment_fruits {
            merged.extend(fruit);
        }
        Ok(merged)
    }
}

pub(super) struct SessionIdSegmentCollector {
    aggregate_to_parent: bool,
    session_id_col: Option<StrColumn>,
    parent_session_id_col: Option<StrColumn>,
    parent_empty_ord: Option<u64>,
    session_ords: HashSet<u64>,
    parent_ords: HashSet<u64>,
}

impl SegmentCollector for SessionIdSegmentCollector {
    type Fruit = BTreeSet<String>;

    fn collect(&mut self, doc: DocId, _score: Score) {
        if self.aggregate_to_parent {
            if let Some(ref pcol) = self.parent_session_id_col {
                if let Some(p_ord) = pcol.term_ords(doc).next() {
                    if Some(p_ord) != self.parent_empty_ord {
                        self.parent_ords.insert(p_ord);
                        return;
                    }
                }
            }
        }
        if let Some(ref scol) = self.session_id_col {
            if let Some(s_ord) = scol.term_ords(doc).next() {
                self.session_ords.insert(s_ord);
            }
        }
    }

    fn harvest(self) -> Self::Fruit {
        let mut out = BTreeSet::new();
        let mut buf = String::new();
        if let Some(scol) = self.session_id_col {
            for ord in self.session_ords {
                buf.clear();
                if scol.ord_to_str(ord, &mut buf).unwrap_or(false) && !buf.is_empty() {
                    out.insert(buf.clone());
                }
            }
        }
        if let Some(pcol) = self.parent_session_id_col {
            for ord in self.parent_ords {
                buf.clear();
                if pcol.ord_to_str(ord, &mut buf).unwrap_or(false) && !buf.is_empty() {
                    out.insert(buf.clone());
                }
            }
        }
        out
    }
}
