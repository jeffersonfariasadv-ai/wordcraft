//! The lists and styles a copied fragment refers to, brought into the document it is pasted in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{each_para, each_para_mut};
use crate::numbering::{AbstractNum, Num, Numbering};
use crate::styles::StyleSheet;
use crate::{Block, Document};

/// The lists and styles of the document a fragment was copied from. Its paragraphs refer to
/// them by id, which means something else, or nothing, in another document.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FragmentSource {
    pub numbering: Arc<Numbering>,
    pub styles: Arc<StyleSheet>,
}

impl Document {
    /// Where a copy of this document's content comes from: its lists and styles.
    pub fn fragment_source(&self) -> FragmentSource {
        FragmentSource { numbering: self.numbering.clone(), styles: self.styles.clone() }
    }

    /// Make `blocks`, copied from the document `src` describes, fit this one, as Word does when
    /// it pastes from another document: each list they use comes along under a new id unless
    /// this document has the same list by that id (a copy from this very document), and the
    /// styles they use that this document lacks come along too.
    pub(crate) fn receive_lists(&mut self, blocks: &mut [Block], src: &FragmentSource) {
        let mut styles = BTreeSet::new();
        let mut nums = BTreeSet::new();
        for b in blocks.iter() {
            each_para(b, 0, &mut |p| {
                styles.extend(p.props.style.iter().chain(p.mark.style.iter()).cloned());
                styles.extend(p.runs.iter().filter_map(|r| r.props.style.clone()));
                nums.extend(p.props.numbering.map(|n| n.num).filter(|n| *n != 0));
            });
        }
        // Styles we lack, with those they are based on; a style can carry a list.
        let mut added = Vec::new();
        let mut todo: Vec<String> = styles.into_iter().collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id.clone()) || seen.len() > src.styles.styles.len().saturating_add(1) {
                continue;
            }
            let Some(st) = src.styles.get(&id).filter(|_| self.styles.get(&id).is_none()) else { continue };
            todo.extend(st.based_on.iter().chain(st.next.iter()).chain(st.linked.iter()).cloned());
            nums.extend(st.para.numbering.map(|n| n.num).filter(|n| *n != 0));
            added.push(st.clone());
        }
        let map = self.receive_nums(&nums, &src.numbering);
        let renumber = |n: &mut Option<crate::props::NumRef>| match n.as_mut().and_then(|r| map.get(&r.num).map(|new| (r, *new))) {
            Some((r, new)) if r.num != new => {
                r.num = new;
                true
            }
            _ => false,
        };
        for mut st in added {
            st.default = false;
            renumber(&mut st.para.numbering);
            Arc::make_mut(&mut self.styles).upsert(st);
        }
        for b in blocks.iter_mut() {
            each_para_mut(b, 0, &mut |p| {
                if renumber(&mut p.props.numbering) {
                    p.touch();
                }
            });
        }
    }

    /// New ids here for the lists `ids` of `src`: the same id when this document has that very
    /// list, else a copy of it (and of its definition) added under a new one.
    fn receive_nums(&mut self, ids: &BTreeSet<u32>, src: &Numbering) -> BTreeMap<u32, u32> {
        let mut map = BTreeMap::new();
        let mut abs_map = BTreeMap::new();
        for id in ids {
            let Some(num) = src.nums.iter().find(|n| n.id == *id) else { continue };
            let Some(abs) = src.abstracts.iter().find(|a| a.id == num.abstract_id) else { continue };
            if self.has_list(num, abs) {
                map.insert(*id, *id);
                continue;
            }
            let numbering = Arc::make_mut(&mut self.numbering);
            let abstract_id = match abs_map.get(&abs.id) {
                Some(a) => *a,
                None => {
                    let a = numbering.abstracts.iter().map(|a| a.id.saturating_add(1)).max().unwrap_or(0);
                    numbering.abstracts.push(AbstractNum { id: a, ..abs.clone() });
                    abs_map.insert(abs.id, a);
                    a
                }
            };
            let new = numbering.nums.iter().map(|n| n.id.saturating_add(1)).max().unwrap_or(1).max(1);
            numbering.nums.push(Num { id: new, abstract_id, ..num.clone() });
            map.insert(*id, new);
        }
        map
    }

    /// Whether this document has list `num`, defined by `abs`, under the same id.
    fn has_list(&self, num: &Num, abs: &AbstractNum) -> bool {
        let Some(ours) = self.numbering.nums.iter().find(|n| n.id == num.id) else { return false };
        let Some(our_abs) = self.numbering.abstracts.iter().find(|a| a.id == ours.abstract_id) else { return false };
        ours.start_overrides == num.start_overrides && ours.level_overrides == num.level_overrides && our_abs.levels == abs.levels
    }
}
