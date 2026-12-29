use super::*;
use std::collections::{BTreeMap, HashMap};

pub(crate) struct Attachment {
    pub to: Option<String>,
    pub joint: Option<String>,
    pub target: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Attachments {
    pub specs: BTreeMap<u64, Attachment>,
    pub(super) bases: HashMap<Id, Matrix>,
}

struct Anchor {
    target: usize,
    place: Option<Matrix>,
}

impl Tables {
    fn model_of(&self, i: usize) -> Option<u32> {
        self.model_slots.get(i).copied().flatten()
    }

    fn model_above(&self, i: usize) -> Option<usize> {
        let parent = |i: usize| Some(self.links[i].parent).filter(|&p| p != NONE);
        std::iter::successors(parent(i), |&i| parent(i)).find(|&i| self.model_of(i).is_some())
    }

    fn anchor(&self, i: usize, spec: &Attachment, poses: &impl ModelPoses) -> Option<Anchor> {
        let target = match &spec.to {
            Some(_) => self.resolve(*self.authored.get(&spec.target?)?)?,
            None => self.model_above(i)?,
        };
        let place = match &spec.joint {
            Some(joint) => Some(poses.joint(self.keys[target]?, self.model_of(target)?, joint)?),
            None => None,
        };
        Some(Anchor { target, place })
    }

    fn depth(&self, i: usize, anchors: &HashMap<usize, Anchor>) -> Option<usize> {
        let above = |&i: &usize| {
            let next = anchors.get(&i).map_or(self.links[i].parent, |anchor| anchor.target);
            (next != NONE).then_some(next)
        };
        let depth = std::iter::successors(Some(i), above).take(self.links.len() + 1).count();
        (depth <= self.links.len()).then_some(depth)
    }

    pub(super) fn attach(&mut self, time: f32, poses: &impl ModelPoses) {
        if self.attachments.specs.is_empty() && self.attachments.bases.is_empty() {
            return;
        }
        let anchors: HashMap<usize, Anchor> = self
            .attachments
            .specs
            .iter()
            .filter_map(|(key, spec)| {
                let i = self.resolve(*self.authored.get(key)?)?;
                Some((i, self.anchor(i, spec, poses)?))
            })
            .collect();
        let mut order: Vec<_> = anchors.keys().filter_map(|&i| Some((self.depth(i, &anchors)?, i))).collect();
        order.sort_unstable();

        let mut old = std::mem::take(&mut self.attachments.bases);
        for &(_, i) in &order {
            let id = self.id(i);
            if let Some(base) = old.remove(&id) {
                self.attachments.bases.insert(id, base);
            }
        }
        for i in old.into_keys().filter_map(|id| self.resolve(id)).collect::<Vec<_>>() {
            self.queue(i);
        }
        self.update(time);

        for (_, i) in order {
            let Anchor { target, place } = anchors[&i];
            let mut base = self.placed[target].world;
            if let Some(place) = place {
                for (column, size) in base.iter_mut().zip(self.nodes[target].size) {
                    *column = scale(*column, size);
                }
                base = multiply(base, place);
            }
            if self.attachments.bases.insert(self.id(i), base) != Some(base) {
                self.queue(i);
                self.update(time);
            }
        }
    }
}
