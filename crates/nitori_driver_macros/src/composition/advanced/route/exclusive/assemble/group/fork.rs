//! Unders over one store of an anchor whose routes part below it.
//!
//! One walk cannot visit the members of two routes that share their first
//! edge, because it owns the store of that edge. Such a set of groups is
//! merged into a trunk and its forks. The trunk walks the route up to the
//! deepest node the routes share, and the closure of each of its members
//! splits the member's child stores and walks the rest of each route. The
//! keys of the members of a fork are the trunk member's keys followed by
//! their own. On optional routes a fork can itself be a trunk.

use quote::quote_spanned;

use super::super::super::super::{Refusal, chain_to};
use super::super::super::{Exclusive, Group};
use crate::composition::{
    advanced::emit::member_route, driver_crate::DriverPath, needs::diagnostic_span,
};

impl Exclusive<'_, '_> {
    /// Replaces the groups that walk one store of an anchor to different
    /// members by a trunk group and its fork groups.
    pub(in crate::composition::advanced::route::exclusive) fn merge_forks(&mut self) {
        let groups = std::mem::take(&mut self.groups);
        self.merge_stores(groups);
    }

    // At each recursion all the walks start on the lend route or all
    // start at the same trunk member. Each store gets exactly one walk.
    fn merge_stores(&mut self, groups: Vec<Group>) {
        let model = self.c.model;
        let mut clusters: Vec<Vec<Group>> = Vec::new();
        for group in groups {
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
            let fork_depth = shared - 1;
            let head = &cluster[0];
            let (level, first, anchor) = (head.level, head.first, head.anchor);
            let (origin, parent) = (head.origin, head.trunk);
            let trunk = self.groups.len();
            let latest = cluster.iter().filter_map(|group| group.need).max();
            let mut unders = Vec::new();
            let mut forks: Vec<Group> = Vec::new();
            let mut repeated = false;
            for (group, chain) in cluster.into_iter().zip(&chains) {
                if group.member == fork_kind {
                    unders = group.unders;
                    continue;
                }
                let below = chain[shared];
                if forks.iter().any(|fork| fork.first == below) {
                    if !repeated && parent.is_none() {
                        self.require_optional(&chains, level, group.need);
                    }
                    repeated = true;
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
                origin,
                trunk: parent,
                need: latest,
            });
            if repeated {
                self.merge_stores(forks);
            } else {
                self.groups.extend(forks);
            }
        }
    }

    // A view can omit a key or name the unit key through an alias.
    // Check all the full routes together against their actual storage,
    // at the need that first requires a second fork.
    fn require_optional(&mut self, chains: &[Vec<usize>], level: usize, need: Option<usize>) {
        let model = self.c.model;
        let span = need.map_or_else(proc_macro2::Span::call_site, |index| {
            diagnostic_span(&self.declared.items[index].declared)
        });
        let driver = DriverPath::at(span);
        let paths = chains
            .iter()
            .map(|chain| member_route(model, chain[level], chain[chain.len() - 1]));
        let optional = chains
            .iter()
            .map(|_| quote_spanned!(span=> #driver::need::Optional));
        let message = Refusal::PartingRoutes.general();
        // Resolve user node types outside the scope of the local trait.
        self.early.push(quote_spanned! {span=>
            let _route_shapes = ::core::marker::PhantomData::<(
                #(<#paths as #driver::need::MemberRoute>::Shape,)*
            )>;
            {
                #[diagnostic::on_unimplemented(
                    message = #message,
                    label = "all routes sharing this child store must be optional for repeated branching"
                )]
                trait OptionalRoutes {}
                #[diagnostic::do_not_recommend]
                impl OptionalRoutes for (#(#optional,)*) {}
                fn check<T: OptionalRoutes>(_: ::core::marker::PhantomData<T>) {}
                check(_route_shapes);
            }
        });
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
