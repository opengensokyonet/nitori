//! Unders over one store of an anchor whose routes part below it.
//!
//! One walk cannot visit the members of two routes that share their first
//! edge, because it owns the store of that edge. Such a set of groups is
//! merged into a trunk and its forks. The trunk walks the route up to the
//! deepest node the routes share, and the closure of each of its members
//! splits the member's child stores and walks the rest of each route. The
//! keys of the members of a fork are the trunk member's keys followed by
//! their own.

use super::super::super::super::{Refusal, chain_to, depth};
use super::super::super::{Exclusive, Group};

impl Exclusive<'_, '_> {
    /// Replaces the groups that walk one store of an anchor to different
    /// members by a trunk group and its fork groups.
    pub(in crate::composition::advanced::route::exclusive) fn merge_forks(&mut self) {
        let model = self.c.model;
        let mut clusters: Vec<Vec<Group>> = Vec::new();
        for group in std::mem::take(&mut self.groups) {
            match clusters
                .iter_mut()
                .find(|cluster| cluster[0].level == group.level && cluster[0].first == group.first)
            {
                Some(cluster) => cluster.push(group),
                None => clusters.push(vec![group]),
            }
        }
        for cluster in clusters {
            if cluster.len() == 1 {
                self.groups.extend(cluster);
                continue;
            }
            // The deepest kind that all the routes pass.
            let chains = cluster
                .iter()
                .map(|group| chain_to(model, group.member))
                .collect::<Vec<_>>();
            let shared = (0..)
                .take_while(|&level| {
                    chains[0].get(level).is_some()
                        && chains
                            .iter()
                            .all(|chain| chain.get(level) == chains[0].get(level))
                })
                .count();
            let fork_kind = chains[0][shared - 1];
            let fork_depth = depth(model, fork_kind);
            let (level, first, anchor) = (cluster[0].level, cluster[0].first, cluster[0].anchor);
            let trunk = self.groups.len();
            let latest = cluster.iter().filter_map(|group| group.need).max();
            let mut unders = Vec::new();
            let mut forks: Vec<Group> = Vec::new();
            for group in cluster {
                if group.member == fork_kind {
                    unders = group.unders;
                    continue;
                }
                let below = chain_to(model, group.member)[fork_depth + 1];
                if forks.iter().any(|fork| fork.first == below) {
                    self.c.refuse_at(Refusal::PartingRoutes, group.need);
                }
                if group
                    .unders
                    .iter()
                    .any(|under| under.address || !under.early.is_empty())
                {
                    self.c.refuse_at(Refusal::PartedMemberAddress, group.need);
                }
                forks.push(Group {
                    level: fork_depth,
                    first: below,
                    anchor: fork_kind,
                    member: group.member,
                    unders: group.unders,
                    origin: group.origin,
                    trunk: Some(trunk),
                    need: group.need,
                });
            }
            self.groups.push(Group {
                level,
                first,
                anchor,
                member: fork_kind,
                unders,
                origin: anchor,
                trunk: None,
                need: latest,
            });
            self.groups.extend(forks);
        }
    }

    /// The groups that fork from the walk of group `index`.
    pub(in crate::composition::advanced::route::exclusive) fn fork_subs(
        &self,
        index: usize,
    ) -> Vec<usize> {
        (0..self.groups.len())
            .filter(|&other| self.groups[other].trunk == Some(index))
            .collect()
    }
}
